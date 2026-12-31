// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Country, GameDate, GovernmentPublic, PowerChange, Province, ProvinceKind, Simulation, World,
};
use augustus_eu4::assets::{
    dlc::{RulesPreset, assemble_rules},
    mods::ModCatalog,
};

#[test]
fn conditional_ledger_uses_live_unity_and_expires_only_the_timed_entry() {
    let (mint, _dir) = layer(
        "mint",
        &[
            (
                "common/governments/press.txt",
                "monarchy = { reform_levels = { office = { reforms = { press vault } } } }",
            ),
            (
                "common/government_reforms/press.txt",
                "vault = { monarchy = yes } press = { monarchy = yes conditional = { allow = { NOT = { has_country_flag = recessed } } government_abilities = { mint } } }",
            ),
            (
                "common/government_mechanics/press.txt",
                "mint = { available = { always = yes } powers = { seals = { max = 2 } } }",
            ),
            (
                "common/religions/press.txt",
                "ink = { reed = { icon = 1 } }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy add_government_reform = press religion = reed monarch = { name = Vale adm = 3 dip = 1 mil = 2 }",
            ),
            (
                "common/static_modifiers/press.txt",
                "religious_unity = { monthly_seals = 0.010123 seals_gain_modifier = 0.25 } ruler_adm = { monthly_seals = 0.002 } reverse_average_global_autonomy = { monthly_seals = 0.02 }",
            ),
            (
                "common/event_modifiers/press.txt",
                "scaled_trade_league_leader = { monthly_seals = 0.1 }",
            ),
        ],
    );
    let content = stack(&[mint]);
    let game = opening(&content).unwrap();
    let rows = audit::report_at(
        &scan::scan(&content).unwrap(),
        Some(game.state()),
        Some(game.start_date()),
    );
    let values = &rows
        .iter()
        .find(|b| b["name"] == "religious_unity" && b["layer_id"] == "mint")
        .unwrap()["fields"];
    let monthly = &values[0]["trace"];
    let gain = &values[1]["trace"];
    assert_eq!(monthly["consumption"], "预览", "{monthly}");
    assert_eq!(monthly["aggregate"], "已见明细");
    assert_eq!(gain["consumption"], "主动正增系数", "{gain}");
    assert_eq!(gain["aggregate"], "已见明细");
    assert!(gain["sample"]["projected_delta"].is_null());
    assert_eq!(gain["settlement"], "未执行");
    let start = game.start_date();
    let read = |w: &World, date| w.power_monthly_breakdown("FRA", "mint", "seals", date, None);
    let initial = game.state();
    assert_eq!(initial.religious_unity_permille("FRA"), Some(1000));
    let mut league = initial.diplomacy().clone();
    assert!(league.add_opening_trade_league_member("FRA", "ENG"));
    let member = initial.clone().with_diplomacy(league);
    assert_eq!(read(&member, start).unwrap().monthly_micro, 36_123);
    let expires = GameDate::new(1444, 12, 15).unwrap();
    let mut world = initial.clone().with_initial_country_modifiers(
        [(
            "FRA".into(),
            vec![("scaled_trade_league_leader".into(), Some(expires))],
        )]
        .into(),
    );
    let change = |w: &mut World, op| {
        w.change_government_power("FRA", "mint", "seals", op, start, None, None)
            .unwrap()
    };
    change(&mut world, PowerChange::AddMilli(100));
    assert!(matches!(
        world.change_government_power(
            "FRA",
            "mint",
            "seals",
            PowerChange::AddMilli(-1),
            start,
            None,
            None
        ),
        Err(augustus_core::script::ScriptError::Mechanic(
            augustus_core::MechanicBlock::UncalibratedGain
        ))
    ));
    assert_eq!(read(&world, start).unwrap().balance.value_milli, 125);
    assert_eq!(read(&world, start).unwrap().monthly_micro, 136_123);
    assert_eq!(read(&world, expires).unwrap().monthly_micro, 36_123);
    let mut frozen = world.clone();
    change(&mut frozen, PowerChange::Freeze);
    assert_eq!(read(&frozen, start).unwrap().monthly_micro, 0);
    let mut capped = world.clone();
    change(&mut capped, PowerChange::SetMilli(1999));
    assert_eq!(read(&capped, start).unwrap().monthly_micro, 1000);
    let mut sim = Simulation::new(start);
    sim.advance_days(&mut world, 20, Some("FRA"));
    let save = augustus_core::SavedGame::capture(&world, &sim, "FRA");
    let mut restored = save.restore(initial).unwrap();
    let balance = |world: &World, date| {
        let b = read(world, date).unwrap().balance;
        (b.value_milli, b.remainder_micro)
    };
    assert_eq!(balance(&restored.world, sim.clock().date()), (261, 123));
    let mut inactive = restored
        .world
        .clone()
        .with_initial_country_flags([("FRA".into(), ["recessed".into()].into())].into());
    assert!(read(&inactive, sim.clock().date()).is_err());
    Simulation::new(sim.clock().date()).advance_days(&mut inactive, 31, Some("FRA"));
    restored
        .simulation
        .advance_days(&mut restored.world, 31, Some("FRA"));
    let next = restored.simulation.clock().date();
    assert_eq!(balance(&restored.world, next), (297, 246));
    assert_eq!(
        balance(
            &inactive.with_initial_country_flags(Default::default()),
            next
        ),
        (261, 123)
    );
    let mut rules = *restored.world.government_progress_rules();
    rules.change_progress_cost_milli = 0;
    let mut switched = restored.world.with_government_progress_rules(rules);
    for reform in ["vault", "press"] {
        let quote = switched.quote_government_reform("FRA", reform, next, Some(&["FRA"]));
        assert!(quote.available, "{:?}", quote.reason);
        switched
            .execute(
                augustus_core::Command::EnactGovernmentReform {
                    country: "FRA".into(),
                    reform_id: reform.into(),
                    expected_government: quote.expected_government,
                    expected_current: quote.expected_current,
                    expected_cost_milli: quote.expected_cost_milli,
                },
                next,
            )
            .unwrap();
        assert_eq!(read(&switched, next).is_ok(), reform == "press");
    }
    assert_eq!(balance(&switched, next), (297, 246));
}

#[test]
fn cultural_subject_power_requires_different_known_cultures_and_a_live_tie() {
    for (culture, expected) in [
        ("primary_culture = dune", -25_123),
        ("primary_culture = fern", 0),
        ("", 0),
    ] {
        let (extra, _dir) = layer(
            "weavers",
            &[
                (
                    "common/governments/loom.txt",
                    "monarchy = { basic_reform = loom }",
                ),
                (
                    "common/government_reforms/loom.txt",
                    "loom = { basic_reform = yes monarchy = yes government_abilities = { weaving } }",
                ),
                (
                    "common/government_mechanics/loom.txt",
                    "weaving = { available = { always = yes } powers = { cloth = { max = 5 } } }",
                ),
                (
                    "common/subject_types/loom.txt",
                    "vassal = { modifier_overlord = { modifier = culturally_influencing_countries trigger = { overlord = { NOT = { primary_culture = PREV } } } } }",
                ),
                (
                    "common/static_modifiers/loom.txt",
                    "culturally_influencing_countries = { monthly_cloth = -0.025123 }",
                ),
                (
                    "history/countries/FRA - Fen.txt",
                    "capital = 2 technology_group = belt primary_culture = fern government = monarchy",
                ),
                (
                    "history/countries/ENG - Ember.txt",
                    &format!("capital = 5 technology_group = belt {culture}"),
                ),
                (
                    "history/diplomacy/weaving.txt",
                    "vassal = { first = FRA second = ENG start_date = 1444.11.11 }",
                ),
            ],
        );
        let game = opening(&stack(&[extra])).unwrap();
        let mut w = game.state().clone();
        let date = game.start_date();
        let read = |w: &World| {
            w.power_monthly_breakdown("FRA", "weaving", "cloth", date, None)
                .unwrap()
                .monthly_micro
        };
        w.change_government_power(
            "FRA",
            "weaving",
            "cloth",
            PowerChange::SetMilli(1000),
            date,
            None,
            None,
        )
        .unwrap();
        assert_eq!(read(&w), expected, "{culture}");
        assert_eq!(read(&w.clone().with_diplomacy(Default::default())), 0);
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 20, Some("FRA"));
        let b = w
            .power_balance("FRA", "weaving", "cloth", sim.clock().date(), None)
            .unwrap();
        assert_eq!(
            b.value_milli * 1000 + i64::from(b.remainder_micro),
            1_000_000 + expected
        );
    }
}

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
        constructed_monarchy(&catalog, &base, development_scale, reform, inflation, 0)
    };
    let make = |reform: &str| nation(reform, Money::ZERO);
    // 已选改革与可供选择的改革不同。只验证已持有时的授予，逐一撤掉生成键。
    let council = make("system_of_councils_reform");
    let mid = "system_of_councils_mechanic";
    let pid = "council_consensus";
    assert!(
        make("tsardom")
            .power_balance("RIV", mid, pid, date, None)
            .is_err()
    );
    let mut ties = council.diplomacy().clone();
    ties.add_subject("RIV", "SEA", augustus_core::SubjectKind::Vassal);
    let continents = [(1, "ridge"), (2, "strand")].map(|(id, name)| {
        (
            id,
            augustus_core::script::ProvinceGeography {
                continent: Some(name.into()),
                ..Default::default()
            },
        )
    });
    let overseas = council
        .clone()
        .with_diplomacy(ties)
        .with_script_geography(continents.into());
    let foreign = "reverse_average_overseas_subject_liberty_desire";
    assert!(
        !council
            .country_power_inputs("RIV", pid, date)
            .any(|(id, _, _)| id == foreign)
    );
    let settle_council = |mut trial: World| {
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut trial, 1, Some("RIV"));
        let b = trial
            .power_balance("RIV", mid, pid, sim.clock().date(), None)
            .unwrap();
        b.value_milli * 1000 + i64::from(b.remainder_micro)
    };
    for (id, expected) in [
        ("ruler_adm", 200_000),
        ("ruler_dip", 300_000),
        ("ruler_mil", 400_000),
        ("reverse_average_global_autonomy", 200_000),
        (
            foreign,
            2_000 * (100 - i64::from(overseas.liberty_desire("SEA").unwrap())),
        ),
    ] {
        let trial = if id == foreign { &overseas } else { &council };
        let mut other = (*catalog).clone();
        other
            .modifiers
            .get_mut(id)
            .unwrap()
            .power_values
            .retain(|value| value.power_id != pid);
        let control = trial.clone().with_script_catalog(other);
        let delta = settle_council(trial.clone()) - settle_council(control);
        eprintln!("{id} {pid} monthly_delta_micro={delta}");
        assert_eq!(delta, expected, "{id}");
        assert_ne!(delta, 0);
    }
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
    // 七包实装的护教规则与限时段。借款仅用于取得称号，调用模拟已核实的拒绝答复。
    let mut defender = w.clone();
    let cost = defender
        .script_catalog()
        .faith_rules
        .defender_of_faith
        .as_ref()
        .unwrap()
        .cost;
    while defender.country("FRA").unwrap().finances.treasury() < cost {
        defender.take_loan("FRA", date).unwrap();
    }
    defender.claim_defender_of_faith("FRA", date).unwrap();
    defender.refuse_defender_call("FRA", date).unwrap();
    assert_eq!(defender.is_defender_of_faith("FRA"), Ok(false));
    let id = augustus_core::FaithResourceRules::DEFENDER_REFUSAL;
    let penalty = defender.script_state().country_modifiers["FRA"]
        .iter()
        .find(|m| m.id == id)
        .unwrap();
    assert_eq!(penalty.expires_on, date.checked_add_days(1800));
    let rep = defender
        .country_modifier_breakdown("FRA", ModifierKey::DiplomaticReputation)
        .unwrap();
    assert!(rep.entries.iter().any(
        |e| matches!(&e.source, ModifierSource::TimedModifier{id:source} if source==id)
            && e.value == ModifierValue::Flat(-Money::ONE)
    ));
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
    assert!(trace("defender_of_faith")["blocker"].is_string());
    assert!(trace("defender_of_faith")["sample"].is_null());
    // 威尼斯仍为共和国。奉献度来源已可用，但不能由共和传统替代。
    assert!(!preview.sources.iter().any(|row| matches!(&row.source, ModifierSource::FaithResource { section, .. } if section == "devotion")));
    assert!(trace("devotion")["blocker"].is_null());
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

#[test]
fn defender_refusal_ends_only_the_current_term_and_refreshes_one_timed_penalty() {
    use augustus_core::{DefenderOfFaithError as Error, FaithResourceRules, SavedGame};
    let (charter,_dir) = layer("refuge", &[
        ("common/defines/refuge.lua", "NDefines.NDiplomacy.DEFENDER_OF_FAITH_COST = 0\nNDefines.NDiplomacy.DEFENDER_OF_FAITH_MONTHS = 4\nNDefines.NDiplomacy.DEFENDER_OF_FAITH_PENALTY_DAYS = 51"),
        ("common/religions/oath.txt", "sky = { defender_of_faith = yes dawn = { icon = 1 } }"),
        ("common/defender_of_faith/circles.txt", "one = { level = 1 range_to = 5 modifier = { diplomatic_reputation = 2 } same_faith_modifier = { diplomatic_reputation = 0.5 } }
        two = { level = 2 range_from = 5 range_to = 10 modifier = {} }
        three = { level = 3 range_from = 10 range_to = 20 modifier = {} }
        four = { level = 4 range_from = 20 range_to = 50 modifier = {} }
        five = { level = 5 range_from = 50 modifier = {} }"),
        ("common/governments/oath.txt","monarchy = { basic_reform = crown }"),
        ("common/government_reforms/oath.txt","crown = { basic_reform = yes monarchy = yes government_abilities = { hearth } }"),
        ("common/government_mechanics/oath.txt","hearth = { available = { always = yes } powers = { asha_vahishta = { max = 100 } } }"),
        ("history/countries/FRA - Fen.txt","capital = 2 technology_group = belt government = monarchy religion = dawn"),
        ("history/countries/ENG - Ember.txt","capital = 5 technology_group = belt government = monarchy religion = dawn"),
        ("common/static_modifiers/oath.txt","defender_of_faith = { monthly_asha_vahishta = 0.25 } defender_of_faith_refused_cta = { diplomatic_reputation = -1 monthly_asha_vahishta = -2 }"),
    ]);
    let (high, _high) = layer(
        "edict",
        &[(
            "common/static_modifiers/edict.txt",
            "defender_of_faith_refused_cta = { diplomatic_reputation = -1 monthly_asha_vahishta = -0.125123 }",
        )],
    );
    let (empty, _empty) = layer(
        "withdraw",
        &[(
            "common/static_modifiers/remove.txt",
            "defender_of_faith_refused_cta = {}",
        )],
    );
    let (zero, _zero) = layer(
        "no_term",
        &[(
            "common/defines/zero.lua",
            "NDefines.NDiplomacy.DEFENDER_OF_FAITH_PENALTY_DAYS = 0",
        )],
    );
    let (event, _event) = layer(
        "event",
        &[(
            "common/event_modifiers/event.txt",
            "defender_of_faith_refused_cta = { diplomatic_reputation = -9 }",
        )],
    );
    let id = FaithResourceRules::DEFENDER_REFUSAL;
    let rep = |w: &World, tag: &str| {
        w.country_modifier_breakdown(tag, ModifierKey::DiplomaticReputation)
            .unwrap()
            .flat_total
    };
    for (layers, penalty) in [
        (vec![], -2_000_000),
        (vec![high.clone()], -125_123),
        (vec![high, empty], 0),
        (vec![zero], 0),
    ] {
        let mut all = vec![charter.clone()];
        all.extend(layers);
        let game = opening(&stack(&all)).unwrap();
        let date = game.start_date();
        let mut w = game.state().clone();
        let query = |w: &World, d| {
            w.power_monthly_breakdown("FRA", "hearth", "asha_vahishta", d, None)
                .unwrap()
        };
        w.change_government_power(
            "FRA",
            "hearth",
            "asha_vahishta",
            PowerChange::SetMilli(10_000),
            date,
            None,
            None,
        )
        .unwrap();
        w.claim_defender_of_faith("FRA", date).unwrap();
        assert_eq!(query(&w, date).monthly_micro, 250_000);
        assert_eq!(rep(&w, "FRA"), Money::new(25, 1));
        assert_eq!(rep(&w, "ENG"), Money::new(5, 1));
        assert_eq!(w.refuse_defender_call("ENG", date), Err(Error::NotHolder));
        assert_eq!(
            w.refuse_defender_call("FRA", GameDate::new(1444, 11, 10).unwrap()),
            Err(Error::InvalidDate)
        );
        assert_eq!(w.is_defender_of_faith("FRA"), Ok(true));
        w.refuse_defender_call("FRA", date).unwrap();
        assert_eq!(w.refuse_defender_call("FRA", date), Err(Error::NotHolder));
        assert_eq!(w.capture_defender_of_faith().terms[0].lost_on, Some(date));
        assert_eq!(w.defender_of_faith_tier("FRA"), Ok(None));
        assert_eq!(rep(&w, "ENG"), Money::ZERO);
        let expected = if penalty == 0 {
            Money::ZERO
        } else {
            -Money::ONE
        };
        assert_eq!(rep(&w, "FRA"), expected);
        assert_eq!(query(&w, date).monthly_micro, penalty);
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 20, Some("FRA"));
        let save = SavedGame::capture(&w, &sim, "FRA");
        let mut resumed = save.restore(game.state()).unwrap();
        let first = query(&resumed.world, sim.clock().date()).balance;
        assert_eq!(
            first.value_milli * 1000 + i64::from(first.remainder_micro),
            10_000_000 + penalty
        );
        assert_eq!(rep(&resumed.world, "FRA"), expected);
        resumed
            .simulation
            .advance_days(&mut resumed.world, 31, Some("FRA"));
        let next = resumed.simulation.clock().date();
        assert_eq!(query(&resumed.world, next).balance, first);
        assert_eq!(rep(&resumed.world, "FRA"), Money::ZERO);
        assert_eq!(resumed.world.is_defender_of_faith("FRA"), Ok(false));
        if penalty != 0 {
            w.claim_defender_of_faith("FRA", sim.clock().date())
                .unwrap();
            assert_eq!(rep(&w, "FRA"), Money::new(15, 1));
            w.refuse_defender_call("FRA", sim.clock().date()).unwrap();
            assert_eq!(query(&w, next).monthly_micro, penalty);
            let list = &w.script_state().country_modifiers["FRA"];
            assert_eq!(list.iter().filter(|m| m.id == id).count(), 1);
            assert_eq!(
                query(&w, date.checked_add_days(71).unwrap()).monthly_micro,
                0
            );
        }
    }
    let game = opening(&stack(&[charter, event])).unwrap();
    let mut w = game.state().clone();
    w.claim_defender_of_faith("FRA", game.start_date()).unwrap();
    w.refuse_defender_call("FRA", game.start_date()).unwrap();
    assert_eq!(rep(&w, "FRA"), Money::ZERO);
    assert!(
        !w.script_catalog()
            .power_support("hearth", "asha_vahishta")
            .supported
    );
}

#[test]
fn knowledge_sharing_pays_for_one_capital_area_and_one_government_account() {
    use augustus_core::{
        Command, DiplomaticAction, InstitutionDef,
        script::{ProvinceGeography, TriggerExpr},
    };
    let (mut dlc, _dlc) = layer("Rule Britannia", &[]);
    dlc.kind = LayerKind::Dlc;
    let (lower, _lower) = layer(
        "exchange",
        &[
            (
                "common/defines/exchange.lua",
                "NDefines.NDiplomacy.KNOWLEDGE_SHARING_DURATION_YEARS = 10\nNDefines.NDiplomacy.KNOWLEDGE_SHARING_COST_PERCENT_MONTHLY = 10.0\nNDefines.NDiplomacy.KNOWLEDGE_SHARING_INSTITUTION_GROWTH_MONTHLY = 1.0",
            ),
            (
                "common/governments/press.txt",
                "monarchy = { reform_levels = { office = { reforms = { press } } } }",
            ),
            (
                "common/government_reforms/press.txt",
                "press = { monarchy = yes government_abilities = { exchange } }",
            ),
            (
                "common/government_mechanics/press.txt",
                "exchange = { available = { always = yes } powers = { russian_modernization = { max = 2 } } }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy add_government_reform = press monarch = { name = Vale adm = 3 dip = 1 mil = 2 }",
            ),
            (
                "common/static_modifiers/z.txt",
                "knowledge_sharing = { institution_growth = 12 monthly_russian_modernization = 0.06 }",
            ),
        ],
    );
    for (block, growth, power) in [
        (None, 1000, 60000),
        (
            Some("institution_growth = 6 monthly_russian_modernization = 0.06"),
            500,
            60000,
        ),
        (
            Some("institution_growth = 12 monthly_russian_modernization = 0.025123"),
            1000,
            25123,
        ),
        (
            Some("institution_growth = 0 monthly_russian_modernization = 0"),
            0,
            0,
        ),
        (Some("institution_growth = 12"), 1000, 0),
        (Some("monthly_russian_modernization = 0.06"), 0, 60000),
        (Some(""), 0, 0),
    ] {
        let (higher, _higher) = layer(
            "replace",
            &[(
                "common/static_modifiers/a.txt",
                &format!("knowledge_sharing = {{ {} }}", block.unwrap_or_default()),
            )],
        );
        let mut layers = vec![dlc.clone(), lower.clone()];
        if block.is_some() {
            layers.push(higher);
        }
        let content = stack(&layers);
        let game = opening(&content).unwrap();
        let date = game.start_date();
        let mut w = game.into_world();
        let mut rules = w.institution_rules().clone();
        rules.definitions = vec![InstitutionDef {
            id: "printing".into(),
            historical_start_year: 1444,
            historical_start_province: Some(4),
            history_trigger: TriggerExpr::ProvinceId(4),
            trade_company_efficiency: None,
            bonus: vec![],
            can_start: TriggerExpr::Always(false),
            can_embrace: TriggerExpr::Always(true),
            spread_rules: vec![],
        }];
        w = w
            .with_script_geography(
                [1, 2, 3]
                    .map(|p| {
                        (
                            p,
                            ProvinceGeography {
                                area: Some(if p == 3 { "outback" } else { "bay" }.into()),
                                ..Default::default()
                            },
                        )
                    })
                    .into(),
            )
            .with_visibility_map([], [("ENG".into(), vec![1, 2, 3, 4, 5, 6])].into())
            .with_institution_rules(rules, date);
        let read = |w: &World, date| {
            w.power_monthly_breakdown("FRA", "exchange", "russian_modernization", date, None)
                .unwrap()
        };
        let action = Command::DiplomaticMission {
            actor: "ENG".into(),
            target: "FRA".into(),
            action: DiplomaticAction::OfferKnowledgeSharing,
        };
        if block == Some("") {
            assert!(w.execute(action, date).is_err());
            continue;
        }
        let before = read(&w, date).monthly_micro;
        w.execute(action, date).unwrap();
        assert_eq!(read(&w, date).monthly_micro - before, power);
        if block.is_none() {
            let rows = audit::report_at(&scan::scan(&content).unwrap(), Some(&w), Some(date));
            let fields = rows
                .iter()
                .find(|b| b["name"] == "knowledge_sharing" && b["last_layer_block"] == true)
                .unwrap()["fields"]
                .as_array()
                .unwrap();
            let trace = |key: &str| &fields.iter().find(|f| f["raw_key"] == key).unwrap()["trace"];
            let growth_trace = trace("institution_growth");
            assert_eq!(growth_trace["sample"]["recipient"], "FRA", "{growth_trace}");
            assert_eq!(growth_trace["sample"]["sender"], "ENG");
            assert_eq!(growth_trace["sample"]["monthly_growth"], growth);
            let account = trace("monthly_russian_modernization");
            assert_eq!(account["sample"]["country"], "FRA", "{account}");
            assert_eq!(account["settlement"], "未执行");
        }
        assert_eq!(w.institution_monthly_growth(1, "printing", date), growth);
        assert_eq!(w.institution_monthly_growth(3, "printing", date), 0);
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 20, Some("FRA"));
        assert_eq!(w.institutions().progress(2, "printing"), growth);
        let b = read(&w, sim.clock().date()).balance;
        assert_eq!(
            b.value_milli * 1000 + i64::from(b.remainder_micro),
            before + power
        );
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR with Emperor and the 1.37.5 expansion set"]
fn real_revolution_target_reduces_the_recipient_cost_of_unclaimed_land() {
    use augustus_eu4::assets::dlc::rule_packs;
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::PureFiles.selection();
    selection.dlcs = rule_packs(&root)
        .unwrap()
        .into_iter()
        .map(|pack| pack.id)
        .collect();
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let game = rules.opening(Some("1804.5.18"), None, None).unwrap();
    let date = game.start_date();
    let mut w = game.into_world().with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date,
            casus_belli: CasusBelli::NoCb,
            attackers: vec![("FRA".into(), date)],
            defenders: vec![("QNG".into(), date)],
        }],
        vec![],
    );
    let key = ModifierKey::UnjustifiedDemands;
    assert!(w.is_revolution_target("FRA"));
    assert!(
        w.revolution_target_modifiers()
            .contains(&(key, ModifierValue::Permille(-500)))
    );
    let peace = &w.diplomacy_rules().peace;
    assert_eq!(
        (
            peace.non_goal_power_permille,
            peace.primitive_power_permille,
            peace.rival_power_reduction_permille,
            peace.max_option_dip
        ),
        (2500, 0, -330, 200)
    );
    let sharing = w.institution_rules().knowledge_sharing.unwrap();
    assert_eq!(
        (
            sharing.duration_months,
            sharing.income_fraction,
            sharing.growth_milli_per_year
        ),
        (120, Money::new(1, 1), 12000)
    );
    assert_eq!(
        w.script_catalog()
            .faith_rules
            .defender_of_faith
            .as_ref()
            .unwrap()
            .refusal_trust_milli,
        -15000
    );
    let province = w.country("QNG").unwrap().capital.unwrap();
    let quote = |world: &World| world.quote_peace("FRA", "QNG", &[province], date).unwrap();
    let discounted = quote(&w);
    let mut state = w.capture_revolution();
    state.target = Default::default();
    w.restore_revolution(state);
    let ordinary = quote(&w);
    println!(
        "FRA/QNG {province} development {} DIP {} vs {}",
        ordinary.demands[0].development, discounted.diplomatic_power, ordinary.diplomatic_power
    );
    assert_eq!(discounted.cost_milli, ordinary.cost_milli);
    assert!(discounted.diplomatic_power < ordinary.diplomatic_power);
}

#[test]
fn doom_balance_drives_gain_only_on_positive_actions_and_survives_checkpoint() {
    use augustus_core::{
        FaithChangeOrigin, SavedGame,
        lockstep::{Host, Seat},
    };
    let (mod_layer, _dir) = layer(
        "harvest",
        &[
            (
                "common/governments/press.txt",
                "monarchy = { reform_levels = { office = { reforms = { press vault } } } }",
            ),
            (
                "common/government_reforms/press.txt",
                "vault = { monarchy = yes } press = { monarchy = yes government_abilities = { mint } }",
            ),
            (
                "common/government_mechanics/press.txt",
                "mint = { available = { always = yes } powers = { blood = { max = 100 } } }",
            ),
            (
                "common/religions/press.txt",
                "ink = { reed = { icon = 1 doom = yes religious_reforms = yes } chalk = { icon = 2 } }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy add_government_reform = press religion = reed",
            ),
            (
                "decisions/press.txt",
                "country_decisions = { flood = { allow = { uses_doom = yes } effect = { add_doom = 105 } ai_will_do = { factor = 0 } } drain = { allow = { doom = 100 } effect = { add_doom = -105 } ai_will_do = { factor = 0 } } }",
            ),
            (
                "common/defines/press.lua",
                "NDefines.NReligion.YEARLY_DOOM_INCREASE = 12.000001",
            ),
            (
                "common/static_modifiers/press.txt",
                "doom = { technology_cost = 0.5 idea_cost = 0.2 ae_impact = -1 blood_gain_modifier = 1 } peace = { monthly_blood = 0.101234 } war = { monthly_blood = 0.3 }",
            ),
        ],
    );
    let (mut dlc, _dlc) = layer("El Dorado", &[]);
    dlc.kind = LayerKind::Dlc;
    assert_eq!(
        opening(&stack(std::slice::from_ref(&mod_layer)))
            .unwrap()
            .state()
            .doom_micro("FRA"),
        None
    );
    let game = opening(&stack(&[dlc, mod_layer])).unwrap();
    let initial = game.state();
    let mut w = initial.clone();
    let count = w.owned_land_provinces("FRA").count() as i64;
    assert_eq!(w.doom_micro("FRA"), Some(0));
    let mut sim = Simulation::new(game.start_date());
    sim.advance_days(&mut w, 20, Some("FRA"));
    let date = sim.clock().date();
    assert_eq!(
        w.faith_resources("FRA").unwrap().doom_twelfths(),
        Some(count * 12_000_001)
    );
    let doom = count * 12_000_001 / 12;
    assert_eq!(w.doom_micro("FRA"), Some(doom));
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    // 从无末日的教派改入，首月结算和改宗在下次投影前一起完成。
    let mut converted = initial.clone();
    let start = game.start_date();
    let convert = |world: &mut World, religion| {
        world
            .change_state_religion("FRA", religion, start, FaithChangeOrigin::Script, None)
            .unwrap();
    };
    convert(&mut converted, "chalk");
    let sight = &[0, 2, 2, 2, 2, 2, 2];
    let frame = |date| SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let owner = SeatSyncTarget::Country("FRA".into());
    let (before, mut cursor) = converted.extract_seat_baseline(owner.clone(), sight, frame(start));
    let mut shadow = initial.clone();
    shadow
        .apply_authoritative_baseline(initial, &before)
        .unwrap();
    let previous = converted.faith_resources("FRA").unwrap().clone();
    let opening = converted.clone();
    converted.take_change_log();
    convert(&mut converted, "reed");
    assert_eq!(converted.doom_micro("FRA"), Some(0));
    assert_eq!(
        converted.faith_resources("FRA").unwrap().doom_twelfths(),
        None
    );
    Simulation::new(start).advance_days(&mut converted, 20, Some("FRA"));
    let log = converted.take_change_log();
    let delta = converted.extract_seat_delta(&mut cursor, frame(date), &log, None);
    let mut stale = delta.clone();
    stale.own.as_mut().unwrap().faith_resources = Some(previous);
    assert!(shadow.apply_authoritative_patch(initial, &stale).is_err());
    shadow.apply_authoritative_patch(initial, &delta).unwrap();
    assert_eq!(
        shadow.faith_resources("FRA").unwrap().doom_twelfths(),
        Some(count * 12_000_001)
    );
    for (target, expected) in [
        (SeatSyncTarget::Country("ENG".into()), None),
        (SeatSyncTarget::Observer { focus: None }, None),
        (owner, Some(count * 12_000_001)),
    ] {
        let (reconnect, _) = converted.extract_seat_baseline(target, sight, frame(date));
        shadow
            .apply_authoritative_baseline(&opening, &reconnect)
            .unwrap();
        assert_eq!(
            shadow.faith_resources("FRA").unwrap().doom_twelfths(),
            expected
        );
    }
    for seat in ["FRA", "ENG"] {
        let (baseline, _) = w.extract_seat_baseline(
            SeatSyncTarget::Country(seat.into()),
            &[0, 2, 2, 2, 2, 2, 2],
            SeatFrame {
                date,
                humans: &["FRA", "ENG"],
                events: &[],
            },
        );
        let mut shadow = initial.clone();
        shadow
            .apply_authoritative_baseline(initial, &baseline)
            .unwrap();
        assert_eq!(
            shadow.faith_resources("FRA").unwrap().doom_twelfths(),
            (seat == "FRA").then_some(count * 12_000_001)
        );
    }
    let mut ai = initial.clone();
    Simulation::new(game.start_date()).advance_days(&mut ai, 20, Some("ENG"));
    assert_eq!(ai.doom_micro("FRA"), Some(doom));
    assert_eq!(
        ai.power_balance("FRA", "mint", "blood", date, None)
            .unwrap()
            .value_milli,
        101
    );
    let mut capped = w.clone();
    let run = |id: &str| augustus_core::Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    };
    assert!(capped.execute(run("drain"), date).is_err());
    capped.execute(run("flood"), date).unwrap();
    assert_eq!(capped.doom_micro("FRA"), Some(100_000_000));
    assert_eq!(capped.idea_cost("FRA"), initial.idea_cost("FRA") * 12 / 10);
    capped.execute(run("drain"), date).unwrap();
    assert_eq!(capped.doom_micro("FRA"), Some(0));
    let read = |world: &World, day| {
        world
            .power_monthly_breakdown("FRA", "mint", "blood", day, None)
            .unwrap()
    };
    let b = read(&w, date);
    assert_eq!(
        (b.balance.value_milli, b.balance.remainder_micro),
        (101, 234)
    );
    assert_eq!((b.gain_micro, b.monthly_micro), (count * 10_000, 101_234));
    for (key, amount) in [
        (ModifierKey::TechnologyCost, 5 * count),
        (ModifierKey::IdeaCost, 2 * count),
        (ModifierKey::AeImpact, -10 * count),
    ] {
        let row = w.country_modifier_breakdown("FRA", key).unwrap();
        assert!(
            row.entries.iter().any(
                |e| matches!(&e.source,ModifierSource::GovernmentBasis{id} if id=="doom")
                    && e.value == ModifierValue::Permille(amount)
            ),
            "{row:?}"
        );
    }
    let add = |world: &mut World, change| {
        world.change_government_power("FRA", "mint", "blood", change, date, None, None)
    };
    add(&mut w, PowerChange::AddMilli(15000)).unwrap();
    assert_eq!(read(&w, date).balance.value_milli, 15101 + count * 150);
    let mut frozen = w.clone();
    add(&mut frozen, PowerChange::Freeze).unwrap();
    assert!(add(&mut frozen, PowerChange::AddMilli(15000)).is_err());
    Simulation::new(date).advance_days(&mut frozen, 31, Some("FRA"));
    assert_eq!(
        read(&frozen, date).balance.value_milli,
        read(&w, date).balance.value_milli
    );
    let mut full = w.clone();
    add(&mut full, PowerChange::AddMilli(100000)).unwrap();
    let top = read(&full, date);
    assert_eq!(
        (
            top.balance.value_milli,
            top.balance.remainder_micro,
            top.monthly_micro
        ),
        (100000, 0, 0)
    );
    let host = Host::new(
        &mut w,
        1,
        [(
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(1),
            },
        )]
        .into(),
        false,
        8,
    )
    .unwrap();
    let (replica, _, _) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(initial, 8)
        .unwrap();
    assert_eq!(replica.faith_resources("FRA"), w.faith_resources("FRA"));
    let save = SavedGame::capture(&w, &sim, "FRA");
    let bytes = serde_json::to_string(&save).unwrap();
    let malformed = bytes.replace(
        &format!("\"doom_twelfths\":{}", count * 12_000_001),
        "\"doom_twelfths\":1200000001",
    );
    assert_ne!(bytes, malformed);
    assert!(
        serde_json::from_str::<SavedGame>(&malformed)
            .unwrap()
            .restore(initial)
            .is_err()
    );
    let mut resumed = save.restore(initial).unwrap();
    resumed
        .simulation
        .advance_days(&mut resumed.world, 31, Some("FRA"));
    sim.advance_days(&mut w, 31, Some("FRA"));
    let next = sim.clock().date();
    assert_eq!(read(&w, next), read(&resumed.world, next));
    assert_eq!(
        w.faith_resources("FRA").unwrap().doom_twelfths(),
        Some(2 * count * 12_000_001)
    );
    assert_eq!(read(&w, next).balance.remainder_micro, 468);
    // 从次年一月初再经过十个结算日，累计满十二期，含每期不足一微点的余量。
    resumed
        .simulation
        .advance_days(&mut resumed.world, 304, None);
    assert_eq!(resumed.world.doom_micro("FRA"), Some(count * 12_000_001));
    w.change_state_religion("FRA", "chalk", next, FaithChangeOrigin::Script, None)
        .unwrap();
    assert_eq!(w.doom_micro("FRA"), None);
    assert_eq!(read(&w, next).gain_micro, 0);
    w.change_state_religion("FRA", "reed", next, FaithChangeOrigin::Script, None)
        .unwrap();
    assert_eq!(w.doom_micro("FRA"), Some(0));
}

#[test]
#[ignore = "requires EU4_GAME_DIR with El Dorado and Winds of Change"]
fn real_doom_and_blood_letting() {
    use augustus_core::{Command, MonarchPowerKind};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection.dlcs.extend([
        "dlc/dlc033_el_dorado/dlc033.zip".to_owned(),
        "dlc/dlc136_winds_of_change/dlc136.zip".to_owned(),
    ]);
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let game = rules.opening(Some("1444.11.11"), None, None).unwrap();
    let mut w = game.state().clone();
    let mut sim = Simulation::new(game.start_date());
    let mid = "blood_gathering_mechanic";
    let read = |world: &World, date| {
        world
            .power_monthly_breakdown("AZT", mid, "blood", date, None)
            .unwrap()
    };
    let count = w.owned_land_provinces("AZT").count() as i64;
    println!(
        "AZT owned {count} gov {:?} doom {:?} blood {:?}",
        w.government("AZT"),
        w.doom_micro("AZT"),
        read(&w, game.start_date())
    );
    assert_eq!(w.doom_micro("AZT"), Some(0));
    sim.advance_days(&mut w, 20, Some("AZT"));
    let date = sim.clock().date();
    let b = read(&w, date);
    println!(
        "AZT {date:?} doom {:?}, {b:?}, tech {:?}, idea {}",
        w.doom_micro("AZT"),
        w.quote_technology("AZT", MonarchPowerKind::Adm, date),
        w.idea_cost("AZT")
    );
    assert_eq!(w.doom_micro("AZT"), Some(count * 1_000_000 / 12));
    let q = w
        .quote_government_interaction("AZT", mid, "blood_letting", date, None)
        .unwrap();
    assert!(q.available, "{q:?}");
    let cmd = Command::UseGovernmentInteraction {
        country: "AZT".into(),
        mechanic_id: mid.into(),
        interaction_id: "blood_letting".into(),
        expected: q.expected.unwrap(),
    };
    w.execute(cmd.clone(), date).unwrap();
    assert!(w.execute(cmd, date).is_err());
    let after = read(&w, date);
    println!("AZT after {after:?}");
    assert_eq!(
        after.balance.value_milli * 1000 + i64::from(after.balance.remainder_micro),
        b.balance.value_milli * 1000
            + i64::from(b.balance.remainder_micro)
            + 15 * (1_000_000 + b.gain_micro)
    );
    assert_eq!(after.raw_monthly_micro, b.raw_monthly_micro + 100_000);
    sim.advance_days(&mut w, 31, Some("AZT"));
    let actual = read(&w, sim.clock().date());
    assert_eq!(actual.balance.value_milli, after.projected_value_milli);
    assert_eq!(
        actual.balance.remainder_micro,
        after.projected_remainder_micro
    );
}

#[test]
fn political_balances_follow_the_current_government_and_owned_development() {
    let (gov, _dir) = layer(
        "river",
        &[
            (
                "common/governments/seats.txt",
                "republic = { reform_levels = { seat = { reforms = { city } } } } tribal = { reform_levels = { seat = { reforms = { steppe_horde } } } } theocracy = { reform_levels = { seat = { reforms = { temple } } } }",
            ),
            (
                "common/government_reforms/seats.txt",
                "city = { republic = yes modifiers = { republican_tradition = -12 } } steppe_horde = { tribal = yes } temple = { theocracy = yes }",
            ),
            (
                "common/religions/press.txt",
                "ink = { reed = { icon = 1 doom = yes religious_reforms = yes } }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = republic add_government_reform = city",
            ),
            (
                "history/countries/ENG - Ember.txt",
                "capital = 5 technology_group = belt government = tribal add_government_reform = steppe_horde",
            ),
            (
                "common/defines/seats.lua",
                "NDefines.NCountry.COUNTRY_DEVELOPMENT_SCALE = 600
NDefines.NReligion.YEARLY_DOOM_INCREASE = 1",
            ),
            (
                "common/static_modifiers/seats.txt",
                "republican_tradition = { global_unrest = -2 reform_progress_growth = 1 burghers_loyalty_modifier = 0.05 vaisyas_loyalty_modifier = 0.05 } inverse_republican_tradition = { stability_cost_modifier = 2 } horde_unity = { global_unrest = -4 discipline = 0.1 } country_development = { horde_unity = -3 } devotion = { yearly_doom_reduction = 0.5 }",
            ),
        ],
    );
    let (mut dlc, _dlc) = layer("El Dorado", &[]);
    dlc.kind = LayerKind::Dlc;
    let game = opening(&stack(&[dlc.clone(), gov.clone()])).unwrap();
    let mut w = game.state().clone();
    let value = |world: &World, tag: &str, key, source: &str| {
        world
            .country_modifier_breakdown(tag, key)
            .unwrap()
            .entries
            .into_iter()
            .find(|e| matches!(&e.source,ModifierSource::GovernmentBasis{id} if id==source))
            .map(|e| e.value)
    };
    use ModifierKey::*;
    for (key, v) in [
        (GlobalUnrest, ModifierValue::Flat(Money::from(-2))),
        (ReformProgressGrowth, ModifierValue::Permille(1000)),
        (BurghersLoyaltyModifier, ModifierValue::Permille(50)),
        (VaisyasLoyaltyModifier, ModifierValue::Permille(50)),
    ] {
        assert_eq!(value(&w, "FRA", key, "republican_tradition"), Some(v));
        assert_eq!(value(&w, "ENG", key, "republican_tradition"), None);
    }
    assert_eq!(
        value(&w, "ENG", Discipline, "horde_unity"),
        Some(ModifierValue::Permille(50))
    );
    assert_eq!(
        value(&w, "ENG", GlobalUnrest, "horde_unity"),
        Some(ModifierValue::Flat(Money::from(-2)))
    );
    let dev = w
        .owned_land_provinces("ENG")
        .map(|id| w.province(id).unwrap().development.total().unwrap() as i64)
        .sum::<i64>();
    let rate = w
        .country_modifier_breakdown("ENG", YearlyHordeUnity)
        .unwrap()
        .flat_total;
    assert_eq!((rate * Money::from(1000)).round(), Money::from(-5 * dev));
    let mut sim = Simulation::new(game.start_date());
    sim.advance_days(&mut w, 20, Some("ENG"));
    assert_eq!(
        w.active_government_balance("ENG"),
        Some((YearlyHordeUnity, 100000 - (5 * dev / 12) as u32))
    );
    assert_eq!(
        w.active_government_balance("FRA"),
        Some((YearlyRepublicanTradition, 99000))
    );
    assert_eq!(
        value(
            &w,
            "FRA",
            StabilityCostModifier,
            "inverse_republican_tradition"
        ),
        Some(ModifierValue::Permille(20))
    );
    assert_eq!(
        value(&w, "FRA", ReformProgressGrowth, "republican_tradition"),
        Some(ModifierValue::Permille(990))
    );
    println!(
        "development {dev}, horde {:?}, republic {:?}",
        w.active_government_balance("ENG"),
        w.active_government_balance("FRA")
    );
    let (temple, _dir2) = layer(
        "temple",
        &[(
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt government = theocracy add_government_reform = temple religion = reed",
        )],
    );
    let game = opening(&stack(&[dlc, gov, temple])).unwrap();
    let mut w = game.state().clone();
    let count = w.owned_land_provinces("FRA").count() as i64;
    assert_eq!(
        value(&w, "FRA", YearlyDoomReduction, "devotion"),
        Some(ModifierValue::Flat(Money::new(25, 2)))
    );
    Simulation::new(game.start_date()).advance_days(&mut w, 20, Some("FRA"));
    assert_eq!(
        w.faith_resources("FRA").unwrap().doom_twelfths(),
        Some(count * 1_000_000 - 250_000)
    );
}
#[test]
fn doom_variants_change_actual_spending_and_war_income() {
    use augustus_core::{Command, MonarchPowerKind};
    let (base, _base) = layer(
        "calendar",
        &[
            (
                "common/governments/ink.txt",
                "monarchy = { reform_levels = { office = { reforms = { mint } } } }",
            ),
            (
                "common/government_reforms/ink.txt",
                "mint = { monarchy = yes government_abilities = { ledger } }",
            ),
            (
                "common/government_mechanics/ink.txt",
                "ledger = { available = { always = yes } powers = { blood = { max = 100 } } }",
            ),
            (
                "common/religions/ink.txt",
                "ink = { reed = { icon = 1 doom = yes religious_reforms = yes } }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy add_government_reform = mint religion = reed",
            ),
            (
                "common/defines/ink.lua",
                "NDefines.NReligion.YEARLY_DOOM_INCREASE = 1",
            ),
            (
                "common/technologies/adm.txt",
                "technology = { year = 1444 allowed_idea_groups = 1 } technology = { year = 1444 }",
            ),
            (
                "common/ideas/ink.txt",
                "ink_ideas = { category = ADM quill = { prestige = 1 } bonus = { global_unrest = -1 } }",
            ),
            (
                "decisions/ink.txt",
                "country_decisions = { pledge = { effect = { add_doom = 50 add_adm_power = 800 add_dip_power = 300 } ai_will_do = { factor = 0 } } }",
            ),
            (
                "common/static_modifiers/ink.txt",
                "doom = { technology_cost = 0.5 idea_cost = 0.2 ae_impact = -1 blood_gain_modifier = 1 } war = { monthly_blood = 0.3 }",
            ),
            (
                "history/provinces/4 - Rose.txt",
                "owner = ENG controller = FRA add_core = ENG base_tax = 2 base_production = 2 base_manpower = 1 trade_goods = reed",
            ),
            (
                "history/provinces/5 - Ash.txt",
                "owner = ENG controller = FRA add_core = ENG base_tax = 2 base_production = 2 base_manpower = 1 trade_goods = reed",
            ),
            (
                "history/provinces/6 - Moss.txt",
                "owner = ENG controller = FRA add_core = ENG base_tax = 2 base_production = 2 base_manpower = 1 trade_goods = reed",
            ),
        ],
    );
    let (mut dlc, _d) = layer("El Dorado", &[]);
    dlc.kind = LayerKind::Dlc;
    let mut receipts = vec![];
    for (label, text) in [
        ("standard", ""),
        (
            "double",
            "doom = { technology_cost = 0.5 idea_cost = 0.2 ae_impact = -1 blood_gain_modifier = 2 }",
        ),
        ("clear", "doom = {}"),
    ] {
        let (overlay, _dir) = layer(label, &[("common/static_modifiers/revision.txt", text)]);
        let game = opening(&stack(&[dlc.clone(), base.clone(), overlay])).unwrap();
        let date = game.start_date();
        let mut w = game.into_world().with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date,
                casus_belli: CasusBelli::NoCb,
                attackers: vec![("FRA".into(), date)],
                defenders: vec![("ENG".into(), date)],
            }],
            vec![],
        );
        let country = String::from("FRA");
        w.execute(
            Command::EnactDecision {
                country: country.clone(),
                decision_id: "pledge".into(),
            },
            date,
        )
        .unwrap();
        assert_eq!(w.doom_micro("FRA"), Some(50_000_000));
        let adm = |w: &World| w.country("FRA").unwrap().monarch_power.adm;
        let before = adm(&w);
        let tech = w
            .quote_technology("FRA", MonarchPowerKind::Adm, date)
            .unwrap();
        w.execute(
            Command::AdvanceTechnology {
                country: country.clone(),
                branch: MonarchPowerKind::Adm,
                level: tech.next_level,
                quoted_cost: tech.cost,
            },
            date,
        )
        .unwrap();
        let paid = before - adm(&w);
        let group = String::from("ink_ideas");
        w.execute(
            Command::SelectIdeaGroup {
                country: country.clone(),
                group: group.clone(),
            },
            date,
        )
        .unwrap();
        let before = adm(&w);
        w.execute(
            Command::BuyIdea {
                country,
                group,
                idea: "quill".into(),
                quoted_cost: w.idea_cost("FRA"),
            },
            date,
        )
        .unwrap();
        let idea = before - adm(&w);
        w.change_government_power(
            "FRA",
            "ledger",
            "blood",
            PowerChange::AddMilli(15000),
            date,
            None,
            None,
        )
        .unwrap();
        let read = |w: &World, d| {
            w.power_balance("FRA", "ledger", "blood", d, None)
                .unwrap()
                .value_milli
        };
        let blood = read(&w, date);
        let mut trial = w.clone();
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut trial, 20, Some("FRA"));
        let war = read(&trial, sim.clock().date()) - blood;
        println!("{label} tech={paid} idea={idea} blood={blood} war={war}");
        assert_eq!(war, 300);
        w.make_peace("FRA", "ENG", &[4], date).unwrap();
        let ae = w.diplomacy().aggressive_expansion_milli("ENG", "FRA");
        println!("{label} ae={ae}");
        receipts.push((paid, idea, blood, ae));
    }
    assert_eq!(receipts[0].2, 22500);
    assert_eq!(receipts[1].2, 30000);
    assert_eq!(receipts[2].2, 15000);
    assert!(receipts[0].0 > receipts[2].0 && receipts[0].1 > receipts[2].1);
    assert!(receipts[0].3 > 0 && receipts[0].3 < receipts[2].3);
}

#[test]
#[ignore = "requires EU4_GAME_DIR with King of Kings"]
fn real_rules_egypt_and_persia_use_current_ruler_and_prestige_in_constructed_countries() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc128_king_of_kings/dlc128.zip".into());
    let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let (catalog, _) = augustus_eu4::compile_script_catalog(&mounted.stack);
    let catalog = std::sync::Arc::new(catalog);
    let date = GameDate::new(1444, 11, 30).unwrap();
    let base = opening(&stack(&[])).unwrap();
    let scale = augustus_eu4::Defines::load(&mounted.stack)
        .unwrap()
        .i64("NCountry", "COUNTRY_DEVELOPMENT_SCALE")
        .unwrap()
        .unwrap();
    let nation =
        |reform: &str| constructed_monarchy(&catalog, &base, scale, reform, Money::ZERO, 50000);
    for (reform, mid, pid, expected) in [
        (
            "egyptian_government_reform",
            "egyptian_westernization",
            "egyptian_westernization",
            400_000,
        ),
        (
            "court_of_art_and_culture_reform",
            "persian_influence_mechanic",
            "persian_influence",
            125_000,
        ),
    ] {
        let initial = nation(reform);
        assert!(
            nation("tsardom")
                .power_balance("RIV", mid, pid, date, None)
                .is_err()
        );
        for human in [Some("RIV"), Some("SEA")] {
            let mut w = initial.clone();
            let mut sim = Simulation::new(date);
            let quote = w
                .power_monthly_breakdown("RIV", mid, pid, date, None)
                .unwrap();
            println!("constructed {pid} {human:?} {quote:?}");
            sim.advance_days(&mut w, 1, human);
            let b = w
                .power_balance("RIV", mid, pid, sim.clock().date(), None)
                .unwrap();
            println!("actual {pid} {} {}", b.value_milli, b.remainder_micro);
            assert_eq!(quote.monthly_micro, expected);
            // 政治结算先更新威望，机制只取更新后的数值。
            let actual = b.value_milli * 1000 + i64::from(b.remainder_micro);
            if pid == "persian_influence" {
                assert_eq!(w.country("RIV").unwrap().prestige_milli, 49812);
                assert_eq!(actual, 124530);
            } else {
                assert_eq!(actual, expected);
            }
            for (id, amount) in if pid == "persian_influence" {
                &[("prestige", 124530)][..]
            } else {
                &[
                    ("ruler_adm", 100000),
                    ("ruler_dip", 150000),
                    ("ruler_mil", 200000),
                ][..]
            } {
                let mut removed = (*catalog).clone();
                assert!(removed.country_power_modifiers.remove(*id));
                let mut other = initial.clone().with_script_catalog(removed);
                let mut clock = Simulation::new(date);
                clock.advance_days(&mut other, 1, human);
                let balance = other
                    .power_balance("RIV", mid, pid, clock.clock().date(), None)
                    .unwrap();
                assert_eq!(
                    actual - balance.value_milli * 1000 - i64::from(balance.remainder_micro),
                    *amount
                );
            }
        }
    }
}

fn constructed_monarchy(
    catalog: &std::sync::Arc<augustus_core::script::ScriptCatalog>,
    base: &OpeningWorld,
    development_scale: i64,
    reform: &str,
    inflation: Money,
    prestige_milli: i32,
) -> World {
    let gov = catalog.government_rules.government("monarchy").unwrap();
    let mut slots = vec![None; gov.tiers.len()];
    slots[gov.reform_tiers[reform]] = Some(reform.into());
    let mut c = Country::new("RIV");
    c.capital = Some(1);
    c.prestige_milli = prestige_milli;
    if matches!(
        reform,
        "system_of_councils_reform" | "egyptian_government_reform"
    ) {
        c.monarch = Some(augustus_core::CourtPerson {
            name: "Elm".into(),
            adm: 2,
            dip: 3,
            mil: 4,
            dynasty: None,
            birth_date: None,
            female: false,
            culture: None,
            religion: None,
        });
    }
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
}

#[test]
fn persian_monthly_sources_require_distinct_cultures_and_live_subjects() {
    let (content, _dir) = layer(
        "poets",
        &[
            (
                "common/governments/poets.txt",
                "monarchy = { basic_reform = loom }",
            ),
            (
                "common/government_reforms/poets.txt",
                "loom = { basic_reform = yes monarchy = yes government_abilities = { persian_influence_mechanic } }",
            ),
            (
                "common/government_mechanics/poets.txt",
                "persian_influence_mechanic = { available = { always = yes } powers = { persian_influence = { max = 5 base_monthly_growth = 1 } } }",
            ),
            (
                "common/subject_types/poets.txt",
                "vassal = { modifier_overlord = { modifier = culturally_influencing_countries trigger = { overlord = { NOT = { primary_culture = PREV } } } } }",
            ),
            (
                "common/static_modifiers/poets.txt",
                "culturally_influencing_countries = { monthly_persian_influence = -0.2 } non_accepted_culture = { monthly_persian_influence = -0.01 }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt primary_culture = fern government = monarchy",
            ),
            (
                "history/countries/ENG - Ember.txt",
                "capital = 5 technology_group = belt primary_culture = dune",
            ),
            (
                "history/provinces/1 - Dawn.txt",
                "owner = FRA controller = FRA culture = dune base_tax = 1 base_production = 1 base_manpower = 1",
            ),
        ],
    );
    let game = opening(&stack(std::slice::from_ref(&content))).unwrap();
    for (group, subject, expected) in [
        ("west", false, 1000),
        ("east", false, 990),
        ("west", true, 800),
        ("east", true, 790),
    ] {
        let mut w = game.state().clone().with_culture_groups(
            [
                ("fern".into(), "west".into()),
                ("dune".into(), group.into()),
            ]
            .into(),
        );
        if subject {
            let mut ties = w.diplomacy().clone();
            ties.add_subject("FRA", "ENG", augustus_core::SubjectKind::Vassal);
            w = w.with_diplomacy(ties);
        }
        let mut sim = Simulation::new(game.start_date());
        sim.advance_days(&mut w, 20, Some("FRA"));
        let balance = w
            .power_balance(
                "FRA",
                "persian_influence_mechanic",
                "persian_influence",
                sim.clock().date(),
                None,
            )
            .unwrap();
        assert_eq!(balance.value_milli, expected, "{group} subject={subject}");
    }
    let (unknown, _dir) = layer(
        "unknown",
        &[(
            "common/advisortypes/poets.txt",
            "bard = { monarch_power = ADM skill_scaled_modifier = { trigger = { owner = { has_government_mechanic = persian_influence_mechanic another_condition = yes } } modifier = { monthly_persian_influence = 0.1 } } }",
        )],
    );
    let game = opening(&stack(&[content, unknown])).unwrap();
    assert!(
        !game
            .state()
            .script_catalog()
            .power_support("persian_influence_mechanic", "persian_influence")
            .supported
    );
}
