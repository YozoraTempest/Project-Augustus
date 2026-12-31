// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Country, GameDate, GovernmentPublic, PowerChange, Province, ProvinceKind, Simulation, World,
};
use augustus_eu4::assets::{
    dlc::{RulesPreset, assemble_rules},
    mods::ModCatalog,
};

// 实际目录与独立国家。只撤下一个自动来源，保留同名脚本、其他修正及国家状态。
#[test]
#[ignore = "requires EU4_GAME_DIR with Domination"]
fn real_country_power_rows_change_next_month_balance() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc119_domination/dlc119.zip".into());
    let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let (catalog, _) = augustus_eu4::compile_script_catalog(&mounted.stack);
    let catalog = std::sync::Arc::new(catalog);
    let date = GameDate::new(1444, 11, 30).unwrap();
    let base = opening(&stack(&[])).unwrap();
    let mut blocks = scan::scan(&mounted.stack).unwrap();
    blocks.retain(|b| catalog.country_power_modifiers.contains(&b.name));
    let development_scale = augustus_eu4::Defines::load(&mounted.stack)
        .unwrap()
        .i64("NCountry", "COUNTRY_DEVELOPMENT_SCALE")
        .unwrap()
        .unwrap();
    let nation = |reform: &str, inflation: Money| {
        let gov = catalog.government_rules.government("monarchy").unwrap();
        let mut slots = vec![None; gov.tiers.len()];
        slots[gov.reform_tiers[reform]] = Some(reform.into());
        let mut c = Country::new("RIV");
        c.capital = Some(1);
        c.finances.inflation = inflation;
        c.legitimacy_milli = 80_000;
        c.war_exhaustion_milli = 2500;
        c.government = Some(GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: 1,
            slots,
            legacy: None,
        });
        let history = augustus_core::default_government_history(
            &catalog.government_rules,
            c.government.as_ref().unwrap(),
        );
        let mut neighbor = Country::new("SEA");
        neighbor.capital = Some(2);
        let lands = [(1, "RIV"), (2, "SEA")].map(|(p, tag)| {
            let mut land = Province::new(ProvinceKind::Land);
            land.owner = Some(tag.into());
            land.controller = land.owner.clone();
            land.development.tax = Some(20);
            land.development.production = Some(3);
            land.development.manpower = Some(2);
            (p, land)
        });
        World::new(
            [c, neighbor],
            lands.into(),
            [1, 2],
            [],
            base.state().military_rules().clone(),
            [],
        )
        .unwrap()
        .with_script_catalog(catalog.clone())
        .with_government_history([("RIV".into(), history)].into())
        .with_government_progress_rules(augustus_core::GovernmentProgressRules {
            development_scale,
            ..Default::default()
        })
    };
    let make = |reform: &str| nation(reform, Money::ZERO);
    let inflation = blocks.iter().find(|b| b.name == "inflation").unwrap();
    for amount in [Money::ZERO, Money::new(125, 2)] {
        let mut w =
            nation("tsardom", amount).with_age_rules(base.state().age_rules().clone(), date);
        let mid = "russian_modernization_mechanic";
        let pid = "russian_modernization";
        w.change_government_power(
            "RIV",
            mid,
            pid,
            PowerChange::SetMilli(50_000),
            date,
            None,
            None,
        )
        .unwrap();
        let report = audit::report_at(std::slice::from_ref(inflation), Some(&w), Some(date));
        let field = report[0]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["power_id"] == pid)
            .unwrap();
        let trace = &field["trace"];
        assert_eq!(field["power_supported"], true, "{field}");
        assert_eq!(trace["assembly"], "一致");
        assert_eq!(trace["settlement"], "未执行");
        if amount.is_zero() {
            assert!(trace["sample"].is_null(), "{trace}");
        } else {
            assert_eq!(trace["sample"]["source"]["amount_micro"], -12500, "{trace}");
            assert_eq!(trace["consumption"], "预览");
        }
    }
    for level in 0..=3 {
        let (mid, pid, mut w) = if level == 0 {
            (
                "militarization_mechanic".to_string(),
                "militarized_society".to_string(),
                make("prussian_monarchy_base"),
            )
        } else {
            let mut w = make("prussian_monarchy");
            if level > 1 {
                w = w.with_initial_country_flags(
                    [(
                        "RIV".into(),
                        [if level == 2 {
                            "enable_second_mil_level_flag".into()
                        } else {
                            "enable_third_mil_level_flag".into()
                        }]
                        .into(),
                    )]
                    .into(),
                );
            }
            (
                format!("prussian_militarization_mechanic_{level}"),
                format!("prussian_militarized_society_{level}"),
                w,
            )
        };
        w.change_government_power(
            "RIV",
            &mid,
            &pid,
            PowerChange::SetMilli(50_000),
            date,
            None,
            None,
        )
        .unwrap();
        let settle = |mut trial: World| {
            let mut sim = Simulation::new(date);
            sim.advance_days(&mut trial, 1, Some("RIV"));
            let balance = trial
                .power_balance("RIV", &mid, &pid, sim.clock().date(), None)
                .unwrap();
            balance.value_milli * 1000 + i64::from(balance.remainder_micro)
        };
        let sources: &[&str] = if level == 0 {
            &["war", "peace", "war_exhaustion", "legitimacy", "bankruptcy"]
        } else {
            &["bankruptcy"]
        };
        for &id in sources {
            let mut trial = w.clone();
            if id == "war" {
                trial.declare_war("RIV", "SEA", date).unwrap();
            }
            if id == "bankruptcy" {
                trial.take_loan("RIV", date).unwrap();
                trial.declare_bankruptcy("RIV", date).unwrap();
            }
            let block = blocks.iter().find(|b| b.name == id).unwrap();
            let report = audit::report_at(std::slice::from_ref(block), Some(&trial), Some(date));
            let field = report[0]["fields"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["power_id"] == pid)
                .unwrap();
            let trace = &field["trace"];
            assert_eq!(trace["country_power"], true);
            assert_eq!(trace["sample"]["country"], "RIV", "{id} {trace}");
            let mut other = (*catalog).clone();
            assert!(other.country_power_modifiers.remove(id));
            let control = trial.clone().with_script_catalog(other);
            let observed = settle(trial) - settle(control);
            eprintln!(
                "{id} {pid} preview={} monthly_delta_micro={observed}",
                trace["sample"]["source"]["amount_micro"]
            );
            assert_ne!(observed, 0, "{id} {pid}");
            if id == "war_exhaustion" {
                // 月度政治先将 2.50 点降到 2.48，不能将即时报价当成实账。
                assert_eq!(trace["sample"]["source"]["amount_micro"], -125000);
                assert_eq!(observed, -124000);
            } else {
                assert_eq!(trace["sample"]["source"]["amount_micro"], observed);
            }
        }
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC"]
fn real_fervor_separates_peace_income_from_deferred_sources() {
    use augustus_core::{FaithChangeOrigin, FaithResourceKind::Fervor};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let game = rules.opening(Some("1444.11.11"), None, None).unwrap();
    let date = game.start_date();
    let mut w = game.into_world();
    w.change_state_religion("VEN", "reformed", date, FaithChangeOrigin::Script, None)
        .unwrap();
    // 1444 年只改国教不会启用尚未出现的宗教。按开局路径让有地国家的国教
    // 参与初始化，再对同一开局分别保留和撤销和平收入。
    assert!(matches!(
        w.faith_monthly_breakdown("VEN", date, None),
        Err(augustus_core::FaithBlock::Inactive)
    ));
    let ages = w.age_rules().clone();
    w = w.with_age_rules(ages, date);
    let mut blocks = scan::scan(&rules.stack).unwrap();
    blocks.retain(|b| b.fields.iter().any(|f| f.raw_key == Fervor.income_key()));
    let report = audit::report_at(&blocks, Some(&w), Some(date));
    let trace = |id: &str| {
        let b = report.iter().find(|b| b["name"] == id).unwrap();
        &b["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["raw_key"] == Fervor.income_key())
            .unwrap()["trace"]
    };
    let preview = w.faith_monthly_breakdown("VEN", date, None).unwrap();
    assert_eq!(preview.kind, Fervor);
    assert_eq!(preview.external_micro, 0);
    assert_eq!(trace("peace")["observation"], "信仰月度预览");
    for id in ["devotion", "defender_of_faith"] {
        assert!(trace(id)["blocker"].is_string());
        assert!(trace(id)["sample"].is_null());
    }
    let settle = |mut world: World| {
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut world, 20, Some("VEN"));
        assert_eq!(sim.clock().date(), GameDate::new(1444, 12, 1).unwrap());
        world.faith_resource("VEN", Fervor).unwrap().value_micro
    };
    let mut catalog = w.script_catalog().clone();
    let peace = catalog.faith_rules.static_income.remove("peace").unwrap();
    let control = w.clone().with_script_catalog(catalog);
    let actual = settle(w);
    let without = settle(control);
    eprintln!("VEN fervor with peace {actual}, without {without}");
    assert_eq!(actual - without, peace.values[&Fervor]);
    assert!(actual > without);
}
