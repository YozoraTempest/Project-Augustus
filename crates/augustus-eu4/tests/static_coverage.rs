// SPDX-License-Identifier: GPL-3.0-only
#[path = "common/linked_policy.rs"]
mod linked_policy;

#[path = "common/devotion.rs"]
mod devotion;

use augustus_core::{
    CasusBelli, ModifierKey, ModifierScope, ModifierSource, ModifierValue, Money, OpeningWarSpec,
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

#[path = "../examples/static_coverage/audit.rs"]
mod audit;
#[path = "../examples/static_coverage/scan.rs"]
mod scan;

#[path = "static_coverage/joint_campaign.rs"]
mod joint_campaign;
#[path = "static_coverage/state_actions.rs"]
mod state_actions;

const DIR: &str = "common/static_modifiers";

fn layer(id: &str, files: &[(&str, &str)]) -> (ContentLayer, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = root.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    (
        ContentLayer {
            id: id.into(),
            kind: LayerKind::Mod,
            source: MountSource::Directory(root.path().into()),
            replace_paths: vec![],
        },
        root,
    )
}

fn stack(extra: &[ContentLayer]) -> ContentStack {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    ContentStack::from_layers([base.layers(), extra].concat())
}

fn opening(stack: &ContentStack) -> Result<OpeningWorld, augustus_eu4::Error> {
    OpeningWorld::load_requested(stack, Some("1444.11.11"), None, None).map(|pair| pair.0)
}

#[test]
fn unmodeled_power_sources_follow_the_last_visible_section() {
    use augustus_core::{PowerChange, SupportGapCode};
    let (base, _files) = layer(
        "mint",
        &[
            (
                "common/governments/mint.txt",
                "monarchy = { basic_reform = seal }",
            ),
            (
                "common/government_reforms/mint.txt",
                "seal = { basic_reform = yes monarchy = yes government_abilities = { assay } }",
            ),
            (
                "common/government_mechanics/mint.txt",
                "assay = { available = { always = yes } powers = { ore = { max = 10 } } }",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy",
            ),
            (
                "common/static_modifiers/z.txt",
                "kiln = { monthly_ore = 0.34 }",
            ),
        ],
    );
    for (path, patch, reverse, replace, blocked) in [
        ("a", "kiln = {}", false, false, false),
        ("a", "kiln = {}", true, false, true),
        ("z", "kiln = {}", false, false, false),
        ("a", "kiln = { global_unrest = 1 }", false, false, false),
        ("a", "kiln = { monthly_ore = 0 }", false, false, false),
        ("a", "kiln = { monthly_ore = broken }", false, false, true),
        (
            "a",
            "kiln = { ore_gain_modifier = 0.1 } kiln = {}",
            false,
            false,
            false,
        ),
        (
            "a",
            "kiln = {} kiln = { ore_gain_modifier = 0.1 }",
            false,
            false,
            true,
        ),
        ("a", "forge = {}", false, false, true),
        ("a", "forge = {}", false, true, false),
        (
            "a",
            "kiln = {} forge = { monthly_ore = 0.34 }",
            false,
            false,
            true,
        ),
    ] {
        let (mut top, _top) = layer(
            "coal",
            &[
                (&format!("{DIR}/{path}.txt"), patch),
                (
                    "common/static_modifiers/fees.txt",
                    "base_values = { global_manpower = 8 } all_nations = { land_forcelimit = 4 } development = { land_forcelimit = 0.2 }",
                ),
            ],
        );
        if replace {
            top.replace_paths.push(DIR.into());
        }
        let mut layers = [base.clone(), top];
        if reverse {
            layers.reverse();
        }
        let game = opening(&stack(&layers)).unwrap();
        let date = game.start_date();
        let mut world = game.into_world();
        let support = world.script_catalog().power_support("assay", "ore");
        assert_eq!(
            support.first_block,
            blocked.then_some(SupportGapCode::UnverifiedSource),
            "{patch} reverse={reverse}"
        );
        let result = world.change_government_power(
            "FRA",
            "assay",
            "ore",
            PowerChange::SetMilli(714),
            date,
            None,
            None,
        );
        assert_eq!(result.is_err(), blocked, "{result:?} {patch}");
    }
}

#[test]
fn tradition_powers_follow_the_active_reform_and_current_country() {
    use augustus_core::{
        PowerChange, Simulation,
        tradition::{Branch, TraditionSource},
    };
    let (low, _low) = layer(
        "charter",
        &[
            (
                "common/governments/orders.txt",
                "monarchy = { basic_reform = crown }",
            ),
            (
                "common/government_reforms/orders.txt",
                "crown = { basic_reform = yes monarchy = yes government_abilities = { guild } }",
            ),
            (
                "common/government_mechanics/orders.txt",
                "guild = { available = { NOT = { has_country_flag = suspended } } powers = { credit = { max = 1 } reserve = { max = 1 increases_with_global = no } } }",
            ),
            (
                "common/country_tags/reform.txt",
                r#"RIV = "countries/Shoal.txt""#,
            ),
            ("common/countries/Shoal.txt", "color = { 88 111 44 }"),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt government = monarchy",
            ),
            (
                "history/countries/RIV - Shoal.txt",
                "capital = 1 technology_group = belt government = monarchy",
            ),
            (
                "decisions/credit.txt",
                "country_decisions = { issue_notes = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 1.25 } } }",
            ),
            (
                "common/static_modifiers/z.txt",
                "army_tradition = { monthly_credit = 0.14 monthly_reserve = 0.1 }",
            ),
        ],
    );
    let (mut high, _high) = layer(
        "charter_patch",
        &[(
            "common/static_modifiers/a.txt",
            "base_values = { global_manpower = 12 } all_nations = { land_forcelimit = 6 } development = { land_forcelimit = 0.1 } army_tradition = { monthly_credit = 0.3 monthly_reserve = 0.1 } navy_tradition = { monthly_credit = -0.1 } war_exhaustion = { monthly_credit = -0.005 monthly_reserve = 0.01 } war = { monthly_credit = 0.1 } inflation = { monthly_credit = -0.01 credit_gain_modifier = 0.2 }",
        )],
    );
    for replace in [false, true] {
        if replace {
            high.replace_paths.push(DIR.into());
        }
        let stack = if replace {
            stack(&[low.clone(), high.clone()])
        } else {
            stack(&[high.clone(), low.clone()])
        };
        let game = opening(&stack).unwrap();
        let mut w = game.state().clone();
        let date = game.start_date();
        let rows = audit::report(&scan::scan(&stack).unwrap(), Some(&w));
        let active = rows
            .iter()
            .find(|row| row["name"] == "army_tradition" && row["fields"][0]["effective"] == true)
            .unwrap();
        assert_eq!(active["fields"][0]["power_id"], "credit");
        assert_eq!(
            active["fields"][0]["amount_micro"],
            if replace { 300000 } else { 140000 }
        );
        assert_eq!(active["fields"][0]["scope"], "Country");
        assert_eq!(active["fields"][1]["suppressed"], true);
        let preview = |w: &augustus_core::World, tag: &str| {
            w.power_monthly_breakdown(tag, "guild", "credit", date, None)
        };
        assert!(preview(&w, "ENG").is_err());
        if replace {
            let mut notes = w.clone();
            notes
                .change_government_power(
                    "FRA",
                    "guild",
                    "credit",
                    PowerChange::SetMilli(500),
                    date,
                    None,
                    None,
                )
                .unwrap();
            assert_eq!(preview(&notes, "FRA").unwrap().monthly_micro, 0);
            notes
                .execute(
                    augustus_core::Command::EnactDecision {
                        country: "FRA".into(),
                        decision_id: "issue_notes".into(),
                    },
                    date,
                )
                .unwrap();
            assert_eq!(preview(&notes, "FRA").unwrap().monthly_micro, -12_500);
            let blocks = scan::scan(&stack).unwrap();
            let inflation = |world: &augustus_core::World| {
                let rows = audit::report_at(&blocks, Some(world), Some(date));
                rows.iter().find(|r| r["name"] == "inflation").unwrap()["fields"].clone()
            };
            let fields = inflation(&notes);
            assert_eq!(
                fields[0]["trace"]["sample"]["source"]["amount_micro"],
                -12500
            );
            assert_eq!(fields[1]["trace"]["sample"]["gain_total"], 250000);
            assert!(
                fields[1]["trace"]["sample"]
                    .get("projected_delta")
                    .is_none()
            );
            let mut active = notes.clone();
            let add = |w: &mut augustus_core::World, op| {
                w.change_government_power("FRA", "guild", "credit", op, date, None, None)
                    .unwrap()
            };
            add(&mut active, PowerChange::AddMilli(100));
            assert_eq!(preview(&active, "FRA").unwrap().balance.value_milli, 625);
            add(&mut active, PowerChange::Freeze);
            let frozen = inflation(&active);
            assert_eq!(frozen[0]["trace"]["sample"]["frozen"], true);
            assert_eq!(frozen[0]["trace"]["sample"]["projected_delta"], 0);
            let mut sim = Simulation::new(date);
            sim.advance_days(&mut notes, 20, Some("FRA"));
            let restored = augustus_core::SavedGame::capture(&notes, &sim, "FRA")
                .restore(game.state())
                .unwrap();
            let mut sim = restored.simulation;
            let mut notes = restored.world;
            let current = |w: &augustus_core::World, d| {
                w.power_balance("FRA", "guild", "credit", d, None).unwrap()
            };
            let first = current(&notes, sim.clock().date());
            assert_eq!((first.value_milli, first.remainder_micro), (487, 500));
            let mut paused = notes
                .clone()
                .with_initial_country_flags([("FRA".into(), ["suspended".into()].into())].into());
            Simulation::new(sim.clock().date()).advance_days(&mut paused, 31, Some("FRA"));
            sim.advance_days(&mut notes, 31, Some("FRA"));
            let second = current(&notes, sim.clock().date());
            assert_eq!((second.value_milli, second.remainder_micro), (475, 0));
            let resumed = paused.with_initial_country_flags(Default::default());
            assert_eq!(current(&resumed, sim.clock().date()), first);
        }
        for b in [Branch::Army, Branch::Navy] {
            w.change_tradition("FRA", b, 50_000_000, TraditionSource::Script, date)
                .unwrap();
        }
        let delta = if replace { 100_000 } else { 20_000 };
        let records = audit::report_at(&scan::scan(&stack).unwrap(), Some(&w), Some(date));
        let fields = &records
            .iter()
            .find(|row| row["name"] == "army_tradition" && row["fields"][0]["effective"] == true)
            .unwrap()["fields"];
        assert_eq!(fields[0]["trace"]["sample"]["country"], "FRA");
        assert_eq!(fields[0]["trace"]["sample"]["projected_delta"], delta);
        assert_eq!(fields[1]["trace"]["blocker"], "全局月增受抑制");
        let before = preview(&w, "FRA").unwrap();
        assert_eq!((before.monthly_micro, before.sources.len()), (delta, 2));
        let mut conflict = w.clone();
        conflict
            .execute(
                augustus_core::Command::DeclareWarWithOptions {
                    attacker: "FRA".into(),
                    defender: "ENG".into(),
                    cb: Some(CasusBelli::NoCb),
                    call_allies: vec![],
                },
                date,
            )
            .unwrap();
        let strain = i64::from(conflict.country("FRA").unwrap().war_exhaustion_milli);
        assert!(strain > 0);
        let projected = preview(&conflict, "FRA").unwrap();
        assert_eq!(projected.monthly_micro, delta + 100_000 - 5 * strain);
        assert_eq!(projected.sources.len(), 4);
        conflict.change_tag_atomic("FRA", "RIV", date).unwrap();
        assert_eq!(
            preview(&conflict, "RIV").unwrap().sources,
            projected.sources
        );
        let held = conflict
            .power_monthly_breakdown("RIV", "guild", "reserve", date, None)
            .unwrap();
        assert_eq!(
            (held.monthly_micro, held.suppressed_monthly_sources_micro),
            (0, 50_000 + 10 * strain)
        );
        let reserve = w
            .power_monthly_breakdown("FRA", "guild", "reserve", date, None)
            .unwrap();
        assert_eq!(
            (
                reserve.monthly_micro,
                reserve.suppressed_monthly_sources_micro
            ),
            (0, 50_000)
        );
        assert!(w.change_tag_atomic("FRA", "ENG", date).is_err());
        assert_eq!(preview(&w, "FRA").unwrap(), before);
        w.change_tag_atomic("FRA", "RIV", date).unwrap();
        assert_eq!(preview(&w, "RIV").unwrap().monthly_micro, delta);
        let change = |w: &mut augustus_core::World, op| {
            w.change_government_power("RIV", "guild", "credit", op, date, None, None)
        };
        change(&mut w, PowerChange::SetMilli(999)).unwrap();
        assert_eq!(preview(&w, "RIV").unwrap().monthly_micro, 1000);
        change(&mut w, PowerChange::Freeze).unwrap();
        assert_eq!(preview(&w, "RIV").unwrap().monthly_micro, 0);
        assert!(change(&mut w, PowerChange::SetMilli(0)).is_err());
        change(&mut w, PowerChange::Unfreeze).unwrap();
        let suspended = w
            .clone()
            .with_initial_country_flags([("RIV".into(), ["suspended".into()].into())].into());
        assert!(preview(&suspended, "RIV").is_err());
        let mut held = suspended;
        for trial in [&mut held, &mut w] {
            Simulation::new(date).advance_days(trial, 20, Some("RIV"));
        }
        let resumed = held.with_initial_country_flags(Default::default());
        let next = augustus_core::GameDate::new(1444, 12, 1).unwrap();
        let current = |world: &augustus_core::World| {
            world
                .power_monthly_breakdown("RIV", "guild", "credit", next, None)
                .unwrap()
        };
        assert_eq!(current(&resumed).balance.value_milli, 999);
        assert_eq!(current(&w).balance.value_milli, 1000);
        w.change_tradition(
            "RIV",
            Branch::Army,
            -100_000_000,
            TraditionSource::Script,
            next,
        )
        .unwrap();
        w.change_government_power(
            "RIV",
            "guild",
            "credit",
            PowerChange::SetMilli(1),
            next,
            None,
            None,
        )
        .unwrap();
        assert_eq!(current(&w).monthly_micro, -1000);
    }
}

#[test]
fn capacity_bases_leave_independent_faith_and_peace_bonuses_intact() {
    let mut capacities = Vec::new();
    let mut targets = Vec::new();
    for (base, faith, peace, war, expected) in [
        (3, 2, 4, false, 9),
        (6, 2, 4, false, 12),
        (3, 5, 4, false, 12),
        (3, 2, 1, false, 6),
        (3, 2, 4, true, 5),
        (3, 2, -2, false, 3),
    ] {
        let (scenario, _root) = layer(
            "dawn",
            &[
                (
                    "common/country_tags/river.txt",
                    "RIV = \"countries/Fen.txt\"",
                ),
                (
                    "history/countries/RIV - River.txt",
                    "capital = 1 technology_group = belt religion = dawn",
                ),
                (
                    "history/provinces/1 - Dawn.txt",
                    "owner = RIV controller = RIV add_core = RIV base_tax = 8 base_production = 6 base_manpower = 5 religion = dawn",
                ),
                (
                    "common/religions/day.txt",
                    &format!(
                        "day = {{ dawn = {{ icon = 1 country = {{ missionaries = {faith} }} }} }}"
                    ),
                ),
                (
                    "common/parliament_issues/river.txt",
                    "river = { allow = { always = yes } }",
                ),
                (
                    "common/static_modifiers/z.txt",
                    &format!(
                        "base_values = {{ missionaries = {base} num_of_parliament_issues = 7 }} peace = {{ missionaries = {peace} num_of_parliament_issues = 5 }}"
                    ),
                ),
            ],
        );
        let game = opening(&stack(&[scenario])).unwrap();
        let date = game.start_date();
        let mut world = game.state().clone();
        if war {
            world = world.with_opening_wars(
                vec![OpeningWarSpec {
                    started_on: date,
                    casus_belli: CasusBelli::NoCb,
                    attackers: vec![("RIV".into(), date)],
                    defenders: vec![("ENG".into(), date)],
                }],
                vec![],
            );
        }
        assert_eq!(world.religion_rules().base_missionaries, base);
        assert_eq!(
            world.script_catalog().parliament_rules.params.issue_base,
            Some(7)
        );
        capacities.push(world.missionaries("RIV").unwrap().0);
        targets.push(expected);
        for (key, bonus) in [
            (ModifierKey::Missionaries, peace),
            (ModifierKey::NumOfParliamentIssues, 5),
        ] {
            assert!(!world.economy_rules().base_modifiers.contains_key(&key));
            let detail = world.country_modifier_breakdown("RIV", key).unwrap();
            let mut sources = vec![];
            if key == ModifierKey::Missionaries {
                sources.push((
                    ModifierSource::Religion { id: "dawn".into() },
                    ModifierValue::Flat(Money::from(faith)),
                ));
                assert_eq!(detail.flat_total, Money::from(expected) - Money::from(base));
            }
            if !war {
                sources.push((
                    ModifierSource::PeaceStatus,
                    ModifierValue::Flat(Money::from(bonus)),
                ));
            }
            let mut actual: Vec<_> = detail
                .entries
                .into_iter()
                .map(|e| (e.source, e.value))
                .collect();
            actual.sort();
            sources.sort();
            assert_eq!(actual, sources);
        }
    }
    assert_eq!(capacities, targets);
}

#[test]
fn layered_tax_tracks_one_winner_and_the_independent_global_source() {
    let (low, _one) = layer(
        "low",
        &[
            (
                "common/static_modifiers/z.txt",
                "all_nations = { land_forcelimit = 5 global_tax_income = 18 }",
            ),
            ("common/static_modifiers/shared.txt", "hidden = { x = 2 }"),
        ],
    );
    let (mut high, _two) = layer(
        "high",
        &[
            (
                "common/static_modifiers/a.txt",
                "all_nations = { global_tax_income = 13 } all_nations = { land_forcelimit = 6 global_tax_income = -3.75 }",
            ),
            (
                "common/static_modifiers/shared.txt",
                "base_values = { global_manpower = 12 global_tax_income = 6 river_unknown = yes interest = 0.1 interest_rate = 0.25 } development = { land_forcelimit = 0.1 }",
            ),
        ],
    );
    for (layers, tax, base) in [
        (vec![low.clone(), high.clone()], Money::new(-375, 2), 6),
        (vec![high.clone(), low.clone()], Money::from(18), 0),
        (
            {
                high.replace_paths.push(DIR.into());
                vec![low, high]
            },
            Money::new(-375, 2),
            6,
        ),
    ] {
        let content = stack(&layers);
        let game = opening(&content).unwrap();
        let w = game.state();
        let blocks = scan::scan(&content).unwrap();
        let rows = audit::report(&blocks, Some(w));
        assert_eq!(blocks.iter().any(|b| b.name == "hidden"), base == 0);
        assert_eq!(
            blocks.iter().any(|b| b.layer_id == "low"),
            layers.last().unwrap().replace_paths.is_empty()
        );
        let winners: Vec<_> = rows
            .iter()
            .filter(|b| b["name"] == "all_nations")
            .flat_map(|b| b["fields"].as_array().unwrap())
            .filter(|f| f["effective"] == true)
            .collect();
        assert_eq!(winners.len(), 1);
        assert_eq!(winners[0]["raw"], tax.to_string());
        assert_eq!(winners[0]["status"], "已装配");
        assert_eq!(w.economy_rules().all_nations_tax, Some(tax));
        let detail = w
            .country_modifier_breakdown("FRA", ModifierKey::GlobalTaxIncome)
            .unwrap();
        assert_eq!(detail.flat_total, tax + Money::from(base));
        assert_eq!(
            detail
                .entries
                .iter()
                .filter(
                    |e| e.source == ModifierSource::BaseRule && e.scope == ModifierScope::Country
                )
                .count(),
            1
        );
        assert_eq!(
            w.country_monthly_budget("FRA").unwrap().tax,
            (Money::from(24 + base) + tax) / Money::from(12)
        );
        if base != 0 {
            let row = rows
                .iter()
                .find(|b| b["name"] == "base_values" && b["layer_id"] == "high")
                .unwrap();
            let fields = row["fields"].as_array().unwrap();
            assert_eq!(fields[2]["binding"], "未登记");
            assert_eq!(fields[2]["status"], "定义可见");
            assert_eq!(fields[3]["status"], "已覆盖");
            assert_eq!(fields[4]["status"], "已装配");
            let rate = w
                .country_modifier_breakdown("FRA", ModifierKey::InterestRate)
                .unwrap();
            assert_eq!(
                rate.permille_total,
                250 + i64::from(w.economy_rules().base_interest_permille)
            );
            assert_eq!(
                w.economy_rules()
                    .base_modifiers
                    .get(&ModifierKey::InterestRate),
                Some(&ModifierValue::Permille(250))
            );
        }
    }
}

#[test]
fn coverage_distinguishes_zero_removal_and_invalid_capacity_from_double_counting() {
    let (mut lower, _dlc) = layer(
        "river_dlc",
        &[
            (
                "common/static_modifiers/z.txt",
                "base_values = { missionaries = 8 num_of_parliament_issues = 6 }",
            ),
            (
                "common/parliament_issues/river.txt",
                "river = { category = 2 allow = {} backing_percentage = 0 }",
            ),
        ],
    );
    lower.kind = LayerKind::Dlc;
    for (input, base, issues) in [
        ("missionaries = 0 num_of_parliament_issues = 0", 0, Some(0)),
        ("local_missionary_strength = 0.1", 8, None),
        ("missionaries = 3 num_of_parliament_issues = 1.5", 3, None),
    ] {
        let (upper, _mod_root) = layer(
            "river_mod",
            &[(
                "common/static_modifiers/a.txt",
                &format!("# river\nbase_values = {{ {input} }}"),
            )],
        );
        let content = stack(&[lower.clone(), upper]);
        let blocks = scan::scan(&content).unwrap();
        let game = opening(&content).unwrap();
        let w = game.state();
        assert_eq!(w.religion_rules().base_missionaries, base);
        assert_eq!(
            w.script_catalog().parliament_rules.params.issue_base,
            issues
        );
        let rows = audit::report(&blocks, Some(w));
        let fields = |layer: &str| {
            rows.iter().find(|r| r["layer_id"] == layer).unwrap()["fields"]
                .as_array()
                .unwrap()
        };
        assert_eq!(fields("river_dlc")[1]["status"], "已覆盖");
        let first = &fields("river_mod")[0];
        assert_eq!(first["line"], 2);
        if base == 8 {
            assert_eq!(first["status"], "明确未支持");
            assert_eq!(fields("river_dlc")[0]["status"], "已装配");
            continue;
        }
        assert_eq!(first["status"], "已装配");
        assert_eq!(
            fields("river_mod")[1]["status"],
            if issues.is_some() {
                "已装配"
            } else {
                "专用值待核"
            }
        );
        // 用公开规则替换分别重现漏装配与双计，让同一份导出对照相同声明。
        let mut missing = w.religion_rules().clone();
        missing.base_missionaries = 1;
        let broken = w.clone().with_religion_rules(missing);
        let mut duplicate = w.economy_rules().clone();
        duplicate.base_modifiers.insert(
            ModifierKey::Missionaries,
            ModifierValue::Flat(Money::from(base)),
        );
        let doubled = w.clone().with_economy_rules(duplicate);
        for (changed, reason) in [(&broken, "专用值待核"), (&doubled, "普通基础重复")] {
            let changed_rows = audit::report(&blocks, Some(changed));
            let row = changed_rows
                .iter()
                .find(|r| r["layer_id"] == "river_mod")
                .unwrap();
            assert_eq!(row["fields"][0]["status"], reason);
        }
    }
    let (invalid, _root) = layer(
        "invalid",
        &[(
            "common/static_modifiers/a.txt",
            "base_values = { missionaries = broken }",
        )],
    );
    let content = stack(&[invalid]);
    assert!(opening(&content).is_err());
    let rows = audit::report(&scan::scan(&content).unwrap(), None);
    let row = rows.iter().find(|r| r["layer_id"] == "invalid").unwrap();
    assert_eq!(row["fields"][0]["raw"], "broken");
    assert_eq!(row["fields"][0]["status"], "定义可见");
}

#[test]
fn exhaustion_tracks_current_owner_points_and_winning_block() {
    let (low, _one) = layer("low", &[
        ("common/static_modifiers/z.txt", "war_exhaustion = { global_unrest = 1 }"),
        ("decisions/strain.txt", "country_decisions = {
            strain = { potential = { always = yes } allow = { always = yes } effect = { add_war_exhaustion = 0.5 } }
            press = { potential = { always = yes } allow = { always = yes } effect = { add_war_exhaustion = 4.5 } }
            exhaust = { potential = { always = yes } allow = { always = yes } effect = { add_war_exhaustion = 20 } }
            rest = { potential = { always = yes } allow = { always = yes } effect = { add_war_exhaustion = -20 } }
        }"),
    ]);
    for (name, field, replace, reverse, rate) in [
        ("a", "global_unrest = -0.125", false, false, Some(-125)),
        ("a", "global_unrest = -0.125", false, true, Some(1000)),
        ("z", "global_unrest = 0.333", false, false, Some(333)),
        ("z", "global_unrest = bad", false, false, None),
        ("a", "global_unrest = 0", false, false, Some(0)),
        ("a", "local_unrest = 7", false, false, None),
        ("a", "global_unrest = 4", true, false, Some(4000)),
        ("a", "", true, false, None),
    ] {
        let mut text = String::from(
            "friendly_regiments = { local_unrest = -1 }
             all_nations = { land_forcelimit = 6 }
             development = { land_forcelimit = 0.1 }
             base_values = { global_manpower = 12 global_unrest = 2 }",
        );
        if !field.is_empty() {
            text.push_str(&format!(
                " war_exhaustion = {{ global_unrest = 9 }}
                  war_exhaustion = {{ {field} manpower_recovery_speed = -1 }}"
            ));
        }
        let (mut high, _two) = layer("high", &[(&format!("{DIR}/{name}.txt"), &text)]);
        if replace {
            high.replace_paths.push(DIR.into());
        }
        let mut layers = [low.clone(), high];
        if reverse {
            layers.reverse();
        }
        let content = stack(&layers);
        let mut game = opening(&content).unwrap();
        let date = game.start_date();
        let w = game.state_mut();
        let national = |w: &augustus_core::World| {
            w.country_modifier_breakdown("FRA", ModifierKey::GlobalUnrest)
                .unwrap()
                .flat_total
        };
        let provinces =
            |w: &augustus_core::World| [1, 2, 3, 4].map(|id| w.province_unrest(id, date).unwrap());
        let base = national(w);
        assert_eq!(base, Money::from(2));
        let [a, b, c, foreign] = provinces(w);
        assert!([1, 2, 3].iter().any(|id| {
            w.province_unrest_breakdown(*id, date)
                .unwrap()
                .entries
                .iter()
                .any(|e| e.source == ModifierSource::RebelSuppression)
        }));
        let blocks = scan::scan(&content).unwrap();
        assert_eq!(
            blocks.iter().any(|b| b.layer_id == "low"),
            !replace && name != "z"
        );
        for (id, milli) in [
            ("strain", 500),
            ("press", 5000),
            ("exhaust", 20000),
            ("rest", 0),
        ] {
            w.execute(
                augustus_core::Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: id.into(),
                },
                date,
            )
            .unwrap();
            assert_eq!(w.country("FRA").unwrap().war_exhaustion_milli, milli);
            let delta = Money::new(i64::from(milli) * rate.unwrap_or_default(), 6);
            assert_eq!(national(w), base + delta, "{field} {id}");
            assert_eq!(provinces(w), [a + delta, b + delta, c + delta, foreign]);
            if milli == 5000 {
                let rows = audit::report(&blocks, Some(w));
                let winners: Vec<_> = rows
                    .iter()
                    .filter(|b| b["name"] == "war_exhaustion")
                    .flat_map(|b| b["fields"].as_array().unwrap())
                    .filter(|f| f["effective"] == true)
                    .collect();
                assert_eq!(
                    winners.len(),
                    usize::from(rate.is_some()) + usize::from(!reverse && !field.is_empty())
                );
                for row in &winners {
                    assert_eq!(row["status"], "已装配");
                }
                if let Some(row) = winners.iter().find(|r| r["raw_key"] == "global_unrest") {
                    assert_eq!(
                        row["sample"]["matching_entries"],
                        usize::from(!delta.is_zero())
                    );
                }
            }
        }
    }
}

#[test]
fn exhaustion_is_live_for_commands_but_only_monthly_for_rebel_progress() {
    use augustus_core::{Command, SavedGame, Simulation, World};
    let (rules, _dir) = layer("strain", &[
        ("common/static_modifiers/strain.txt", "nationalism = { local_unrest = 0.5 } friendly_regiments = { local_unrest = -1 } base_values = { global_unrest = -10 war_exhaustion = -0.5 } war_exhaustion = { global_unrest = 4 }"),
        ("common/ideas/strain.txt","civic = { free = yes trigger = { tag = FRA } start = { global_unrest = -1 } }"),
        ("common/event_modifiers/strain.txt","vigil = { global_unrest = 0.75 }"),
        ("common/rebel_types/strain.txt", "particularist_rebels = { infantry = 1 }"),
        ("decisions/strain.txt", "country_decisions = {
            strain = { potential = { always = yes } allow = { always = yes } effect = { add_war_exhaustion = 5 } }
            failed_union = { potential = { always = yes } allow = { always = yes } effect = { add_war_exhaustion = 7 change_tag = ENG } }
            prepare = { potential = { always = yes } allow = { always = yes } effect = {
                add_country_modifier = { name = vigil duration = 90 }
                1 = { add_nationalism = 4 }
            } }
            concede = { potential = { always = yes } allow = { any_owned_province = { unrest = 5 } } effect = { 3 = { cede_province = ENG } } }
        }"),
    ]);
    let game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let mut rebels = game.state().rebel_rules().clone();
    rebels.chance_per_point_bp = 10000;
    let initial = game.state().clone().with_rebel_rules(rebels);
    let mut w = initial.clone();
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: id.into(),
            },
            date,
        )
    };
    let mut sim = Simulation::new(date);
    enact(&mut w, "prepare").unwrap();
    let before = w.province_unrest(1, date).unwrap();
    assert!(enact(&mut w, "failed_union").is_err());
    assert_eq!(w.country("FRA").unwrap().war_exhaustion_milli, 0);
    assert_eq!(w.province_unrest(1, date), Some(before));
    assert!(enact(&mut w, "concede").is_err());
    assert_eq!(w.province(3).unwrap().owner.as_deref(), Some("FRA"));
    enact(&mut w, "strain").unwrap();
    let mut untouched = w.clone();
    let entries = w.province_unrest_breakdown(1, date).unwrap().entries;
    assert!(
        entries
            .iter()
            .any(|e| matches!(e.source, ModifierSource::NationalTraditions { .. }))
    );
    assert!(
        entries
            .iter()
            .any(|e| matches!(&e.source, ModifierSource::TimedModifier { id } if id == "vigil"))
    );
    assert!(
        entries
            .iter()
            .any(|e| e.source == ModifierSource::Separatism)
    );
    for _ in 0..2 {
        assert_eq!(w.province_unrest(1, date), Some(before + Money::from(20)));
        assert!(w.rebels().factions.is_empty());
    }
    assert_eq!(w.rebels().rng.state(), untouched.rebels().rng.state());
    assert_eq!(
        w.script_state().rng.state(),
        untouched.script_state().rng.state()
    );
    enact(&mut w, "concede").unwrap();
    assert_eq!(w.province(3).unwrap().owner.as_deref(), Some("ENG"));
    assert!(
        w.province_unrest_breakdown(3, date)
            .unwrap()
            .entries
            .iter()
            .all(|e| e.source != ModifierSource::WarExhaustion)
    );
    enact(&mut untouched, "concede").unwrap();
    let mut resumed = SavedGame::capture(&w, &sim, "FRA")
        .restore(&initial)
        .unwrap();
    let mut direct = sim.clone();
    direct.advance_days(&mut untouched, 20, Some("FRA"));
    sim.advance_days(&mut w, 20, Some("FRA"));
    resumed
        .simulation
        .advance_days(&mut resumed.world, 20, Some("FRA"));
    for world in [&w, &untouched, &resumed.world] {
        assert_eq!(world.country("FRA").unwrap().war_exhaustion_milli, 4500);
        let f = world
            .rebels()
            .factions
            .values()
            .find(|f| f.owner_country == "FRA")
            .unwrap();
        assert_eq!(f.provinces, [1, 2].into());
        assert_eq!(f.progress, 10000);
        let total: Money = [1, 2]
            .into_iter()
            .map(|p| world.province_unrest(p, sim.clock().date()).unwrap())
            .sum();
        // 3.917 年 × 0.5 保留到省级合计，派系账按省舍入至毫点（中点取偶）。
        assert_eq!(total, Money::new(182085, 4));
        assert_eq!(f.total_unrest_milli, 18208);
        assert_eq!(world.rebels().rng.state(), w.rebels().rng.state());
    }
}

#[test]
fn war_exhaustion_survives_seat_updates_and_identity_changes() {
    use augustus_core::{
        Command, DirtyDomains as D,
        sync::{SeatFrame, SeatSyncTarget},
    };
    let (rules, _dir) = layer(
        "strain",
        &[
            (
                "common/static_modifiers/strain.txt",
                "war_exhaustion = { global_unrest = 1.5 global_trade_goods_size_modifier = -0.02 }",
            ),
            (
                "common/country_tags/reform.txt",
                r#"RIV = "countries/Shoal.txt""#,
            ),
            ("common/countries/Shoal.txt", "color = { 88 111 44 }"),
            (
                "history/countries/RIV - Shoal.txt",
                "capital = 1 technology_group = belt government = monarchy",
            ),
        ],
    );
    let game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    let sight = w.visibility_for(Some("FRA"));
    let frame = || SeatFrame {
        date,
        humans: &["FRA"],
        events: &[],
    };
    let (base, mut cursor) =
        w.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &sight, frame());
    let mut mirror = w.clone();
    mirror
        .apply_authoritative_baseline(game.state(), &base)
        .unwrap();
    w.take_change_log();
    w.execute(
        Command::DeclareWarWithOptions {
            attacker: "FRA".into(),
            defender: "ENG".into(),
            cb: Some(CasusBelli::NoCb),
            call_allies: vec![],
        },
        date,
    )
    .unwrap();
    let milli = w.country("FRA").unwrap().war_exhaustion_milli;
    assert!(milli > 0);
    let delta = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
    mirror
        .apply_authoritative_patch(game.state(), &delta)
        .unwrap();
    assert_eq!(
        mirror.goods_output(1).unwrap().quantity,
        w.goods_output(1).unwrap().quantity
    );
    assert!(w.goods_output(1).unwrap().quantity < game.state().goods_output(1).unwrap().quantity);
    let amount = Money::new(i64::from(milli) * 15, 4);
    let check = |world: &augustus_core::World| {
        let detail = world.province_unrest_breakdown(1, date).unwrap();
        assert_eq!(
            detail
                .entries
                .iter()
                .filter(|e| e.source == ModifierSource::WarExhaustion
                    && e.scope == ModifierScope::Country
                    && e.value == ModifierValue::Flat(amount))
                .count(),
            1
        );
    };
    check(&w);
    check(&mirror);
    assert!(
        w.change_log().domains.contains(
            D::MODIFIERS | D::SCRIPT | D::REBELS | D::PROVINCE_ECO | D::TREASURY | D::TRADE
        )
    );
    assert!(w.change_tag_atomic("FRA", "ENG", date).is_err());
    check(&w);
    w.change_tag_atomic("FRA", "RIV", date).unwrap();
    assert_eq!(w.province(1).unwrap().owner.as_deref(), Some("RIV"));
    check(&w);
}

#[test]
fn occupied_tax_uses_only_the_winning_province_block_during_war() {
    let (province, _p) = layer(
        "border",
        &[(
            "history/provinces/3 - Gale.txt",
            "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
        )],
    );
    let (low, _l) = layer(
        "low",
        &[
            (
                "common/static_modifiers/z.txt",
                "occupied = { local_tax_modifier = -0.25 }
                 under_siege = { trade_goods_size_modifier = 0.031 }
                 prosperity = { trade_goods_size_modifier = -0.247 }
                 devastation = { trade_goods_size_modifier = 0.512 }",
            ),
            (
                "common/static_modifiers/shared.txt",
                "occupied = { local_tax_modifier = -0.75 }
                 prosperity = { trade_goods_size_modifier = 0.75 }",
            ),
        ],
    );
    for (field, expected) in [
        ("local_tax_modifier = -0.625", Some(-625)),
        ("local_tax_modifier = 0.125", Some(125)),
        ("local_tax_modifier = -2", Some(-2000)),
        ("local_tax_modifier = 0", Some(0)),
        ("local_tax_modifier = invalid", None),
        ("", None),
    ] {
        let (mut high, _h) = layer(
            "high",
            &[
                (
                    "common/static_modifiers/a.txt",
                    &format!(
                        "occupied = {{ local_tax_modifier = 0.5 }} occupied = {{ {field} trade_goods_size_modifier = -1 }}
                         under_siege = {{ trade_goods_size_modifier = 1 }}
                         under_siege = {{ trade_goods_size_modifier = 0 trade_goods_size_modifier = invalid }}
                         prosperity = {{ global_trade_goods_size_modifier = 1 local_goods_produced_modifier = 0.4 goods_produced_modifier = 0.3 }}
                         devastation = {{ trade_goods_size_modifier = invalid }}"
                    ),
                ),
                (
                    "common/static_modifiers/shared.txt",
                    "base_values = { global_manpower = 12 global_tax_modifier = 0.25 global_trade_goods_size_modifier = 0.125 } all_nations = { land_forcelimit = 6 global_tax_income = 12 } development = { land_forcelimit = 0.1 }",
                ),
            ],
        );
        for (layers, rate, base) in [
            (
                vec![province.clone(), low.clone(), high.clone()],
                expected,
                10,
            ),
            (
                vec![province.clone(), high.clone(), low.clone()],
                Some(-250),
                8,
            ),
            (
                {
                    high.replace_paths.push(DIR.into());
                    vec![province.clone(), low.clone(), high]
                },
                expected,
                10,
            ),
        ] {
            let content = stack(&layers);
            let game = opening(&content).unwrap();
            let mut w = game.state().clone();
            let date = game.start_date();
            assert_eq!(w.province(3).unwrap().controller.as_deref(), Some("ENG"));
            assert_eq!(w.province_annual_tax(3), Some(Money::from(base)));
            let rules = w.economy_rules();
            let high_wins = base == 10;
            assert_eq!(
                rules.siege_goods_permille,
                Some(if high_wins { 0 } else { 31 })
            );
            assert_eq!(
                rules.prosperity_goods_permille,
                (!high_wins).then_some(-247)
            );
            assert_eq!(
                rules.devastation_goods_permille,
                (!high_wins).then_some(512)
            );
            let production = w.province_monthly_production(3);
            assert_eq!(
                production,
                Some(if high_wins {
                    Money::new(225, 3)
                } else {
                    Money::new(2, 1)
                })
            );
            w.declare_war("ENG", "FRA", date).unwrap();
            let tax =
                (Money::from(base) + Money::new(rate.unwrap_or_default() * 8, 3)).max(Money::ZERO);
            assert_eq!(w.province_annual_tax(3), Some(tax));
            assert_eq!(
                w.province_monthly_production(3),
                if high_wins {
                    Some(Money::new(25, 3))
                } else {
                    production
                }
            );
            let detail = w
                .province_modifier_breakdown(3, ModifierKey::LocalTaxModifier)
                .unwrap();
            assert_eq!(
                detail
                    .entries
                    .iter()
                    .filter(|e| e.source == ModifierSource::Occupied)
                    .map(|e| e.value)
                    .collect::<Vec<_>>(),
                rate.map(ModifierValue::Permille)
                    .into_iter()
                    .collect::<Vec<_>>()
            );
            let rows = audit::report(&scan::scan(&content).unwrap(), Some(&w));
            let winners: Vec<_> = rows
                .iter()
                .filter(|b| b["name"] == "occupied")
                .flat_map(|b| b["fields"].as_array().unwrap())
                .filter(|f| f["effective"] == true)
                .collect();
            assert_eq!(
                winners.len(),
                usize::from(rate.is_some()) + usize::from(high_wins)
            );
            for row in winners {
                assert_eq!(row["scope"], "Province");
                assert_eq!(row["status"], "已装配");
                assert_eq!(row["sample"]["matching_entries"], 1);
            }
        }
    }
}

#[test]
fn inflation_reprices_infantry_on_the_same_day_and_after_settlement() {
    use augustus_core::{Command, SavedGame, Simulation, UnitKind::*, World};
    let (rules, _dir) = layer("prices", &[
        ("common/buildings/yard.txt", "yard = { cost = 5 time = 1 modifier = { local_regiment_cost = -0.8127 } }"),
        ("history/provinces/2 - Lark.txt", "owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed yard = yes"),
        ("common/static_modifiers/prices.txt", "base_values = { inflation_reduction = 1.2 } inflation = { infantry_cost = 0.01 advisor_cost = 0.02 cavalry_cost = 0.09 }"),
        ("decisions/prices.txt", "country_decisions = {
            raise = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 10 } }
            undo = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = -10 } }
            failed = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 2 change_tag = ENG } }
        }"),
    ]);
    let game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: id.into(),
            },
            date,
        )
    };
    let quote = |w: &World| w.quote_recruitment("FRA", 1, Infantry, date).unwrap();
    let cash = |w: &World| w.country("FRA").unwrap().finances.treasury();
    let other = |w: &World| [Cavalry, Artillery].map(|kind| w.recruitment_terms(1, kind));
    let old = quote(&w);
    let advisor = |w: &World| {
        w.country_modifier_breakdown("FRA", ModifierKey::AdvisorCost)
            .unwrap()
            .permille_total
    };
    let old_advisor = advisor(&w);
    let yard = |w: &World| w.recruitment_terms(2, Infantry).0;
    assert_eq!(yard(&w), Money::ONE);
    let controls = other(&w);
    let before = cash(&w);
    assert!(enact(&mut w, "failed").is_err());
    assert_eq!(quote(&w), old);
    enact(&mut w, "raise").unwrap();
    let sim = Simulation::new(date);
    let query = |player, key: &str| {
        let read = augustus_core::debug::protocol::SessionRead {
            world: &w,
            simulation: &sim,
            player,
            events: None,
            status: serde_json::Value::Null,
            country_name: &str::to_owned,
            province_name: &|id| id.to_string(),
        };
        read.query(
            "modifiers",
            serde_json::json!({"tag":"FRA","key":key})
                .as_object()
                .unwrap(),
        )
        .unwrap()
    };
    for (key, rate) in [("infantry_cost", 100), ("cavalry_cost", 900)] {
        assert_eq!(query(Some("FRA"), key)["permille_total"], rate);
        for player in [Some("ENG"), None] {
            let foreign = query(player, key);
            assert_eq!(foreign["permille_total"], 0);
            assert!(foreign["entries"].as_array().unwrap().is_empty());
        }
    }
    let rng = w.script_state().rng.state();
    let fresh = quote(&w);
    assert_eq!(advisor(&w), old_advisor + 200);
    assert_eq!(yard(&w), Money::new(1436, 3));
    assert_eq!(
        w.quote_recruitment("FRA", 2, Infantry, date).unwrap().cost,
        yard(&w)
    );
    assert_eq!(w.script_state().rng.state(), rng);
    assert_eq!(fresh.cost, old.cost + Money::new(5, 1));
    assert_eq!(old.completes_on, fresh.completes_on);
    let [horse, cannon] = other(&w);
    assert_eq!(horse, (controls[0].0 * Money::new(19, 1), controls[0].1));
    assert_eq!(cannon, controls[1]);
    assert_eq!(w.recruitment_terms(1, Infantry).0, fresh.cost);
    assert_eq!(
        w.start_quoted_regiment("FRA", &old, date),
        Err(augustus_core::RecruitmentError::StaleQuote)
    );
    assert_eq!(cash(&w), before);
    assert!(w.recruitment_queue(1).is_empty());
    enact(&mut w, "undo").unwrap();
    assert_eq!(quote(&w), old);
    enact(&mut w, "raise").unwrap();
    w.execute(
        Command::StartRecruitment {
            country: "FRA".into(),
            province: 1,
            kind: Infantry,
            class: fresh.class,
            expected: Some(Box::new(fresh.clone())),
        },
        date,
    )
    .unwrap();
    assert_eq!(cash(&w), before - fresh.cost);
    let mut sim = Simulation::new(date);
    let mut resumed = SavedGame::capture(&w, &sim, "FRA")
        .restore(game.state())
        .unwrap();
    sim.advance_days(&mut w, 20, Some("FRA"));
    resumed
        .simulation
        .advance_days(&mut resumed.world, 20, Some("FRA"));
    assert_eq!(cash(&w), cash(&resumed.world));
    assert_eq!(
        w.script_state().rng.state(),
        resumed.world.script_state().rng.state()
    );
    for w in [&w, &resumed.world] {
        assert_eq!(
            w.country("FRA").unwrap().finances.inflation,
            Money::new(99, 1)
        );
        assert_eq!(
            w.recruitment_terms(1, Infantry).0,
            old.cost + Money::new(495, 3)
        );
    }
}

#[test]
fn inflation_uses_last_layer_block_without_replacing_other_infantry_discounts() {
    let (low, _one) = layer("low", &[
        ("common/static_modifiers/z.txt", "inflation = { infantry_cost = 0.04 colony_cost_modifier = -0.015 }"),
        ("decisions/prices.txt", "country_decisions = {
            fractional = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 2.56 } }
        }"),
    ]);
    for (name, field, replace, reverse, expected, colony) in [
        ("a", "infantry_cost = -0.012", false, false, Some(-30), None),
        (
            "a",
            "infantry_cost = -0.012",
            false,
            true,
            Some(102),
            Some(-38),
        ),
        (
            "z",
            "infantry_cost = 0.02 infantry_cost = 0.01",
            false,
            false,
            Some(25),
            None,
        ),
        ("z", "infantry_cost = invalid", false, false, None, None),
        ("a", "infantry_cost = 0", false, false, Some(0), None),
        ("a", "cavalry_cost = 0.1", false, false, None, None),
        ("a", "infantry_cost = 0.01", true, false, Some(25), None),
        ("a", "", true, false, None, None),
        (
            "a",
            "infantry_cost = 0 colony_cost_modifier = 0.01",
            false,
            false,
            Some(0),
            Some(25),
        ),
        (
            "a",
            "infantry_cost = 0.01 colony_cost_modifier = 0",
            false,
            false,
            Some(25),
            Some(0),
        ),
        (
            "a",
            "colony_cost_modifier = 0.02",
            true,
            false,
            None,
            Some(51),
        ),
    ] {
        let text = format!("all_nations = {{ land_forcelimit = 6 }}
            development = {{ land_forcelimit = 0.1 }}
            base_values = {{ global_manpower = 12 infantry_cost = -0.1 global_regiment_cost = -0.05 }}
            inflation = {{ infantry_cost = 1 colony_cost_modifier = 1 }} inflation = {{ {field} }}");
        let (mut high, _two) = layer("high", &[(&format!("{DIR}/{name}.txt"), &text)]);
        if replace {
            high.replace_paths.push(DIR.into());
        }
        let mut layers = [low.clone(), high];
        if reverse {
            layers.reverse();
        }
        let content = stack(&layers);
        let mut game = opening(&content).unwrap();
        let date = game.start_date();
        let w = game.state_mut();
        let detail = |w: &augustus_core::World| {
            w.country_modifier_breakdown("FRA", ModifierKey::InfantryCost)
                .unwrap()
        };
        assert_eq!(detail(w).permille_total, -100);
        w.execute(
            augustus_core::Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "fractional".into(),
            },
            date,
        )
        .unwrap();
        let delta = expected.unwrap_or_default();
        assert_eq!(detail(w).permille_total, -100 + delta, "{field}");
        assert_eq!(
            w.recruitment_terms(1, augustus_core::UnitKind::Infantry).0,
            Money::new(4250 + 5 * delta, 3)
        );
        let rows = audit::report(&scan::scan(&content).unwrap(), Some(w));
        let winners: Vec<_> = rows
            .iter()
            .filter(|b| b["name"] == "inflation")
            .flat_map(|b| b["fields"].as_array().unwrap())
            .filter(|f| f["effective"] == true)
            .collect();
        let maintenance = w
            .country_modifier_breakdown("FRA", ModifierKey::ColonyCostModifier)
            .unwrap();
        assert_eq!(maintenance.permille_total, colony.unwrap_or_default());
        for (key, rate) in [
            ("infantry_cost", expected),
            ("colony_cost_modifier", colony),
        ] {
            let active: Vec<_> = winners.iter().filter(|f| f["raw_key"] == key).collect();
            assert_eq!(active.len(), usize::from(rate.is_some()), "{field}");
            if let Some(rate) = rate {
                let row = active[0];
                assert_eq!(row["status"], "已装配");
                assert_eq!(row["sample"]["expected"], rate);
                assert_eq!(row["sample"]["matching_entries"], usize::from(rate != 0));
            }
        }
    }
}

fn check_port_months(
    game: &OpeningWorld,
    scenario: &augustus_core::World,
    trial: &augustus_core::RestoredGame,
) {
    use augustus_core::{SavedGame, Simulation, World};
    let date = game.start_date();
    // 同日开局、首次月结后存读，各自跨到下一月。政府月增只写一次，
    // 生产按当月恢复量入账，而节点贸易沿用期初产量。
    let mandate = scenario.next_mandate_month().unwrap();
    assert_eq!(mandate.change, Money::new(-95, 3));
    assert_eq!(trial.world.mandate(), Some(mandate.closing));
    let next_mandate = trial.world.next_mandate_month().unwrap();
    assert_eq!(next_mandate.change, Money::new(-76, 3));
    let mut continuous = scenario.clone();
    let mut clock = Simulation::new(date);
    clock.advance_days(&mut continuous, 19, None);
    let balance = |world: &World, clock: &Simulation| {
        let power = world
            .power_balance("FRA", "guild", "credit", clock.clock().date(), None)
            .unwrap();
        (power.value_milli, power.remainder_micro)
    };
    assert_eq!(balance(&continuous, &clock), (0, 0));
    clock.advance_days(&mut continuous, 1, None);
    assert_eq!(balance(&continuous, &clock), (50, 400));
    assert_eq!(balance(&trial.world, &trial.simulation), (50, 400));
    assert_eq!(
        continuous.country("FRA").unwrap().finances,
        trial.world.country("FRA").unwrap().finances
    );
    let saved =
        serde_json::to_vec(&SavedGame::capture(&trial.world, &trial.simulation, "FRA")).unwrap();
    let mut resumed = serde_json::from_slice::<SavedGame>(&saved)
        .unwrap()
        .restore(game.state())
        .unwrap();
    clock.advance_days(&mut continuous, 31, None);
    resumed
        .simulation
        .advance_days(&mut resumed.world, 31, None);
    assert_eq!(balance(&continuous, &clock), (99, 800));
    assert_eq!(balance(&resumed.world, &resumed.simulation), (99, 800));
    assert_eq!(continuous.mandate(), Some(next_mandate.closing));

    let finances = &continuous.country("FRA").unwrap().finances;

    let second = finances.last_settlement().unwrap();
    assert_eq!(second.colony_maintenance, Money::new(2048, 3));
    assert_eq!(second.production, Money::new(17, 2));
    assert_eq!(second.trade, Money::new(16, 2));
    let mut inactive = scenario
        .clone()
        .with_initial_country_flags([("FRA".into(), ["suspended".into()].into())].into());
    assert!(
        inactive
            .power_balance("FRA", "guild", "credit", date, None)
            .is_err()
    );
    Simulation::new(date).advance_days(&mut inactive, 51, None);

    for other in [&resumed.world, &inactive] {
        assert_eq!(other.mandate(), continuous.mandate());
        assert_eq!(&other.country("FRA").unwrap().finances, finances);
        assert_eq!(
            other.colonies().rng.state(),
            continuous.colonies().rng.state()
        );
        assert_eq!(
            other.script_state().rng.state(),
            continuous.script_state().rng.state()
        );
    }
}

#[test]
fn inflation_prices_active_colonies_once_and_survives_monthly_settlement() {
    use augustus_core::{
        Command, RecruitmentError, SavedGame, Simulation, UnitKind::Infantry, World,
    };
    let land = "base_tax = 1 base_production = 1 base_manpower = 1 trade_goods = reed";
    let (scenario, _dir) = layer("harbour", &[
        ("history/countries/FRA - Fen.txt","capital = 1 technology_group = belt government = monarchy"),
        ("common/governments/port.txt","monarchy = { basic_reform = charter_crown }"),
        ("common/government_reforms/port.txt","charter_crown = { basic_reform = yes monarchy = yes government_abilities = { guild } }"),
        ("common/government_mechanics/port.txt","guild = { available = { NOT = { has_country_flag = suspended } } powers = { credit = { max = 100 base_monthly_growth = 0.0004 } } }"),
        ("common/static_modifiers/credit.txt","base_values = { army_tradition_decay = 0.05 } army_tradition = { monthly_credit = 0.1 }"),
        ("history/countries/ENG - Ember.txt","capital = 4 technology_group = belt"),
        ("history/provinces/2 - Lark.txt", land),
        ("history/provinces/3 - Gale.txt", land),
        ("history/provinces/5 - Ash.txt", land),
        ("common/defines/port.lua", "NDefines.NMilitary.CONTROL_DEVASTATION_IMPACT = -60"),
        ("common/tradenodes/port.txt", "port = { location = 1 members = { 1 } }"),
        ("common/static_modifiers/port.txt", "base_values = { colonists = 1 inflation_reduction = 1.2 } inflation = { colony_cost_modifier = 0.01 infantry_cost = 0.01 advisor_cost = 0.01 } devastation = { trade_goods_size_modifier = -1 }"),
        ("common/event_modifiers/port.txt", "fleet = { colonists = 1 colony_cost_modifier = -0.25 } charter = { colony_cost_modifier = -0.1 }"),
        ("decisions/port.txt", "country_decisions = {
            fraction = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 2.560 add_army_tradition = 50 1 = { add_devastation = 25 } } }
            levy = { effect = { add_years_of_income = 1 } }
            offset = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 10 add_country_modifier = { name = charter duration = 90 } } }
            price = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 10 } }
            undo = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = -10 } }
            fail = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 7 change_tag = ENG } }
            first = { potential = { always = yes } allow = { always = yes } effect = { 2 = { create_colony = 100 } } }
            second = { potential = { always = yes } allow = { always = yes } effect = { 3 = { create_colony = 100 } } }
            third = { potential = { always = yes } allow = { always = yes } effect = { 5 = { create_colony = 100 } } }
            fleet = { potential = { always = yes } allow = { always = yes } effect = { add_country_modifier = { name = fleet duration = 90 } } }
            finish = { potential = { always = yes } allow = { always = yes } effect = { 2 = { add_colonysize = 900 } } }
        }"),
    ]);
    let (mut court, _court) = layer(
        "Mandate of Heaven",
        &[
            ("map/area.txt", "delta = { 1 2 3 } coast = { 4 5 6 }"),
            (
                "history/diplomacy/celestial_empire.txt",
                "1444.1.1 = { celestial_emperor = FRA }",
            ),
            (
                "common/defines/court.lua",
                "NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = 70
          NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_DEVASTATION = -24",
            ),
        ],
    );
    court.kind = LayerKind::Dlc;
    let game = opening(&stack(&[court, scenario])).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: id.into(),
            },
            date,
        )
    };
    let bill = |w: &World| w.country_monthly_budget("FRA").unwrap().colony_maintenance;
    let ledger = |w: &World, date| {
        use augustus_core::{
            LedgerPageKind, LedgerPolicy, QueryRequest, QueryResponse, query, sync::SeatSyncTarget,
        };
        let QueryResponse::LedgerPage(query::LedgerPage::Economy(rows)) = w.execute_query(
            &SeatSyncTarget::Country("FRA".into()),
            &[],
            LedgerPolicy::Limited,
            date,
            &QueryRequest::LedgerPage {
                page: LedgerPageKind::Economy,
            },
        ) else {
            panic!("missing ledger")
        };
        assert!(
            rows.iter()
                .filter(|r| r.tag == "ENG")
                .all(|r| r.stats.is_none())
        );
        rows.into_iter()
            .find(|r| r.tag == "FRA")
            .unwrap()
            .stats
            .unwrap()
    };
    assert_eq!(w.colonist_capacity("FRA"), 1);
    // 同一名额下，逐项核对实付。2.560 点通胀在费用倍率上只贡献 25‰。
    for (policy, amounts) in [
        ("fraction", [2050, 6150, 16400]),
        ("offset", [2000, 6000, 16000]),
        ("price", [2200, 6600, 17600]),
    ] {
        let mut scenario = game.state().clone();
        let quote = |w: &World| w.quote_recruitment("FRA", 1, Infantry, date).unwrap();
        let cash = |w: &World| w.country("FRA").unwrap().finances.treasury();
        let old = quote(&scenario);
        let start = cash(&scenario);
        enact(&mut scenario, policy).unwrap();
        if policy == "fraction" {
            for (key, expected) in [
                (ModifierKey::InfantryCost, 25),
                (ModifierKey::ColonyCostModifier, 25),
                (ModifierKey::AdvisorCost, 26),
            ] {
                let detail = scenario.country_modifier_breakdown("FRA", key).unwrap();
                let rates: Vec<_> = detail
                    .entries
                    .iter()
                    .filter(|e| e.source == ModifierSource::Inflation)
                    .map(|e| e.value)
                    .collect();
                assert_eq!(rates, [ModifierValue::Permille(expected)]);
            }
            assert_eq!(
                scenario.start_quoted_regiment("FRA", &old, date),
                Err(RecruitmentError::StaleQuote)
            );
            assert_eq!(cash(&scenario), start);
            assert!(scenario.recruitment_queue(1).is_empty());
            let fresh = quote(&scenario);
            assert_eq!(fresh.cost, old.cost + Money::new(125, 3));
            scenario.start_quoted_regiment("FRA", &fresh, date).unwrap();
            assert_eq!(cash(&scenario), start - fresh.cost);
        }
        for (id, amount) in ["first", "second", "third"].into_iter().zip(amounts) {
            enact(&mut scenario, id).unwrap();
            let mut trial = SavedGame::capture(&scenario, &Simulation::new(date), "FRA")
                .restore(game.state())
                .unwrap();
            let expected = Money::new(amount, 3);
            assert_eq!(bill(&scenario), expected, "{policy} {id}");
            assert_eq!(bill(&trial.world), expected);
            let before = cash(&trial.world);
            let forecast = trial
                .world
                .forecast_country_monthly_budget("FRA", date)
                .unwrap();
            assert_eq!(forecast.colony_maintenance, expected);
            if policy == "fraction" && id == "first" {
                // 当前贸易与脚本读取 25 点荒废，月初生产按恢复后的 20 点入账。
                let current = scenario.country_monthly_budget("FRA").unwrap();
                let preview = scenario
                    .power_monthly_breakdown("FRA", "guild", "credit", date, None)
                    .unwrap();
                assert_eq!(
                    (preview.balance.value_milli, preview.monthly_micro),
                    (0, 50_400)
                );
                assert_eq!(current.production, Money::new(15, 2));
                assert_eq!(forecast.production, Money::new(16, 2));
                assert!(current.trade > Money::ZERO);
                assert_eq!(forecast.trade, current.trade);
                let mut levy = scenario.clone();
                enact(&mut levy, "levy").unwrap();
                assert_eq!(
                    cash(&levy) - before,
                    current.total_income() * Money::from(12)
                );
                assert_eq!(cash(&scenario), before);
            }
            trial.simulation.advance_days(&mut trial.world, 20, None);
            let f = &trial.world.country("FRA").unwrap().finances;
            let settlement = f.last_settlement().unwrap();
            assert_eq!(settlement.colony_maintenance, expected);
            assert_eq!(settlement.production, forecast.production);
            assert_eq!(settlement.trade, forecast.trade);
            if policy == "fraction" && id == "first" {
                check_port_months(&game, &scenario, &trial);
                assert_eq!(trial.world.province_devastation(1), Some(Money::from(20)));
                assert!(trial.world.trade_projection().income["FRA"] > settlement.trade);
                assert_eq!(bill(&trial.world), Money::new(2048, 3));
                assert_eq!(
                    trial.world.recruitment_terms(1, Infantry).0,
                    old.cost + Money::new(120, 3)
                );
            }
            assert_eq!(f.treasury(), before + settlement.balance());
            assert_eq!(
                trial.world.colonies().rng.state(),
                scenario.colonies().rng.state()
            );
        }
    }
    enact(&mut w, "price").unwrap();
    assert_eq!(bill(&w), Money::ZERO);
    for (id, tenths) in [
        ("first", 22),
        ("second", 66),
        ("third", 176),
        ("undo", 160),
        ("price", 176),
        ("fleet", 68),
    ] {
        enact(&mut w, id).unwrap();
        assert_eq!(bill(&w), Money::new(tenths, 1), "{id}");
    }
    let before = ledger(&w, date);
    assert!(enact(&mut w, "fail").is_err());
    assert_eq!(before, ledger(&w, date));
    enact(&mut w, "undo").unwrap();
    assert_eq!(before.expense - ledger(&w, date).expense, Money::new(8, 1));
    enact(&mut w, "price").unwrap();
    assert_eq!(w.country("FRA").unwrap().finances.inflation, Money::TEN);
    let mut sim = Simulation::new(date);
    let mut resumed = SavedGame::capture(&w, &sim, "FRA")
        .restore(game.state())
        .unwrap();
    let treasury = w.country("FRA").unwrap().finances.treasury();
    sim.advance_days(&mut w, 19, None);
    assert_eq!(w.country("FRA").unwrap().finances.treasury(), treasury);
    sim.advance_days(&mut w, 1, None);
    let f = &w.country("FRA").unwrap().finances;
    let paid = f.last_settlement().unwrap();
    assert_eq!(paid.colony_maintenance, Money::new(68, 1));
    assert_eq!(f.treasury(), treasury + paid.balance());
    assert_eq!(ledger(&w, sim.clock().date()).net, paid.balance());
    assert_eq!(f.inflation, Money::new(99, 1));
    assert_eq!(bill(&w), Money::new(6792, 3));
    resumed
        .simulation
        .advance_days(&mut resumed.world, 51, None);
    sim.advance_days(&mut w, 31, None);
    assert_eq!(
        resumed.world.country("FRA").unwrap().finances,
        w.country("FRA").unwrap().finances
    );
    assert_eq!(
        resumed.world.colonies().rng.state(),
        w.colonies().rng.state()
    );
    // 读回年中已有月账与其他收支余量的存档，再跨月比较整份财政状态。
    sim.advance_days(&mut w, 165, None);
    let mut midyear = SavedGame::capture(&w, &sim, "FRA")
        .restore(game.state())
        .unwrap();
    let quote = bill(&w);
    assert_eq!(bill(&midyear.world), quote);
    sim.advance_days(&mut w, 30, None);
    midyear
        .simulation
        .advance_days(&mut midyear.world, 30, None);
    let finances = &w.country("FRA").unwrap().finances;
    assert_eq!(
        finances.last_settlement().unwrap().colony_maintenance,
        quote
    );
    assert_eq!(&midyear.world.country("FRA").unwrap().finances, finances);

    let mut w = game.state().clone();
    enact(&mut w, "first").unwrap();
    w.execute(
        Command::SendColonist {
            country: "FRA".into(),
            province: 2,
        },
        date,
    )
    .unwrap();
    w.execute(
        Command::RecallColonist {
            country: "FRA".into(),
            province: 2,
        },
        date,
    )
    .unwrap();
    assert_eq!(bill(&w), Money::from(2));
    enact(&mut w, "second").unwrap();
    enact(&mut w, "finish").unwrap();
    assert_eq!(bill(&w), Money::from(2));
    w.execute(
        Command::AbandonColony {
            country: "FRA".into(),
            province: 3,
        },
        date,
    )
    .unwrap();
    assert_eq!(bill(&w), Money::ZERO);
}

#[test]
fn colony_inflation_follows_last_visible_block_and_preserves_independent_rates() {
    use augustus_core::Command;
    let (low, _low) = layer(
        "low",
        &[
            (
                "history/provinces/3 - Gale.txt",
                "base_tax = 1 base_production = 1 base_manpower = 1",
            ),
            (
                "common/static_modifiers/z.txt",
                "inflation = { colony_cost_modifier = 0.02 }",
            ),
            (
                "decisions/harbour.txt",
                "country_decisions = { harbour = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 2.55 3 = { create_colony = 100 } } } }",
            ),
        ],
    );
    // 通胀为 2.55 点，另有独立的 −10% 基础修正。
    for (path, raw, replace, reverse, rate, expected, monthly_milli) in [
        ("a", Some("0.01"), false, false, Some(10), 25, 1850),
        ("a", Some("0.01"), false, true, Some(20), 51, 1902),
        ("z", Some("-0.015"), false, false, Some(-15), -38, 1724),
        ("a", Some("0"), true, false, Some(0), 0, 1800),
        ("a", None, false, false, None, 0, 1800),
        ("a", Some("invalid"), false, false, None, 0, 1800),
        ("a", Some("-0.5"), false, false, Some(-500), -1275, 0),
    ] {
        let field = raw
            .map(|value| format!("colony_cost_modifier = {value}"))
            .unwrap_or_default();
        let text = format!(
            "all_nations = {{ land_forcelimit = 6 }}
             development = {{ land_forcelimit = 0.1 }}
             base_values = {{ global_manpower = 12 colonists = 1 colony_cost_modifier = -0.1 }}
             inflation = {{ colony_cost_modifier = 1 }}
             inflation = {{ advisor_cost = 0.01 {field} }}"
        );
        let (mut high, _high) = layer("high", &[(&format!("{DIR}/{path}.txt"), &text)]);
        if replace {
            high.replace_paths.push(DIR.into());
        }
        let mut layers = [low.clone(), high];
        if reverse {
            layers.reverse();
        }
        let stack = stack(&layers);
        let mut game = opening(&stack).unwrap();
        let date = game.start_date();
        let w = game.state_mut();
        assert_eq!(w.economy_rules().colony_cost_per_inflation, rate);
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "harbour".into(),
            },
            date,
        )
        .unwrap();
        let detail = w
            .country_modifier_breakdown("FRA", ModifierKey::ColonyCostModifier)
            .unwrap();
        assert_eq!(detail.permille_total, expected - 100);
        assert_eq!(detail.entries.len(), 1 + usize::from(expected != 0));
        assert_eq!(w.colony_maintenance("FRA"), Money::new(monthly_milli, 3));
        let blocks = scan::scan(&stack).unwrap();
        assert_eq!(
            blocks.iter().any(|b| b.layer_id == "low"),
            !replace && path != "z"
        );
        let rows = audit::report(&blocks, Some(w));
        let active: Vec<_> = rows
            .iter()
            .filter(|r| r["name"] == "inflation")
            .flat_map(|r| r["fields"].as_array().unwrap())
            .filter(|f| f["effective"] == true && f["raw_key"] == "colony_cost_modifier")
            .collect();
        assert_eq!(active.len(), usize::from(rate.is_some()));
        if let Some(rate) = rate {
            assert_eq!(active[0]["scope"], "Country");
            assert_eq!(active[0]["unit"], "permille/percentage_point");
            assert_eq!(active[0]["observed"], rate);
            assert_eq!(active[0]["status"], "已装配");
        }
    }
}

#[test]
fn colony_ai_reserves_the_adjusted_price_before_dispatch() {
    use augustus_core::{Command, Simulation};
    let (rules, _dir) = layer(
        "voyage",
        &[
            (
                "history/provinces/3 - Gale.txt",
                "base_tax = 1 base_production = 1 base_manpower = 1 discovered_by = FRA",
            ),
            (
                "common/defines/voyage.lua",
                "NDefines.NMilitary.CONTROL_DEVASTATION_IMPACT = -60",
            ),
            (
                "common/static_modifiers/voyage.txt",
                "base_values = { colonists = 1 global_tax_income = 60 } inflation = { colony_cost_modifier = 0.5 infantry_cost = 0.01 } devastation = { trade_goods_size_modifier = -1 }",
            ),
            (
                "decisions/voyage.txt",
                "country_decisions = { damage = { effect = { 1 = { add_devastation = 25 } } ai_will_do = { factor = 0 } } prices = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 10 } ai_will_do = { factor = 0 } } }",
            ),
        ],
    );
    let game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    for expensive in [false, true] {
        let mut w = game.state().clone();
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "damage".into(),
            },
            date,
        )
        .unwrap();
        if expensive {
            w.execute(
                Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: "prices".into(),
                },
                date,
            )
            .unwrap();
        }
        assert!(w.quote_colonize("FRA", 3).is_ok());
        let forecast = w.forecast_country_monthly_budget("FRA", date).unwrap();
        assert_eq!(forecast.production, Money::new(36, 2));
        let balance = forecast.balance();
        assert!(
            (Money::from(2)..Money::from(12)).contains(&balance),
            "{balance}"
        );
        Simulation::new(date).advance_days(&mut w, 20, Some("ENG"));
        assert_eq!(
            w.country("FRA")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .production,
            forecast.production
        );
        assert_eq!(w.colonies().tasks("FRA").is_empty(), expensive);
        assert_eq!(w.colony_maintenance("FRA"), Money::ZERO);
    }
}

#[test]
fn inflation_unit_rates_follow_the_visible_block_and_only_the_target_class() {
    use ModifierKey::*;
    use augustus_core::{Command, Simulation, UnitKind::*, World};
    let keys = [
        CavalryCost,
        ArtilleryCost,
        HeavyShipCost,
        LightShipCost,
        GalleyCost,
        TransportCost,
    ];
    let (low, _base) = layer(
        "low",
        &[
            (
                "common/static_modifiers/z.txt",
                "inflation = { infantry_cost = 0.5 transport_cost = 0.4 }",
            ),
            (
                "decisions/prices.txt",
                "country_decisions = {
            fraction = { effect = { add_inflation = 2.560 } }
            raise = { effect = { add_inflation = 7.44 } }
        }",
            ),
        ],
    );
    for target in keys {
        let field = serde_json::to_value(target).unwrap();
        let name = field.as_str().unwrap();
        for (raw, expected) in [
            ("0.01", Some(10)),
            ("-0.01", Some(-10)),
            ("0", Some(0)),
            ("invalid", None),
        ] {
            let text = format!("all_nations = {{ land_forcelimit = 6 }}
            development = {{ land_forcelimit = 0.1 }}
            base_values = {{ global_manpower = 12 {name} = -0.1 global_regiment_cost = -0.05 inflation_reduction = 1.2 }}
            inflation = {{ cavalry_cost = 1 heavy_ship_cost = 1 }}
            inflation = {{ {name} = {raw} colony_cost_modifier = 0.02 }}");
            let file = if raw == "-0.01" {
                "common/static_modifiers/z.txt"
            } else {
                "common/static_modifiers/a.txt"
            };
            let (mut high, _mod) = layer("high", &[(file, &text)]);
            if raw == "0.01" {
                let reversed = opening(&stack(&[high.clone(), low.clone()])).unwrap();
                assert_eq!(
                    reversed.state().economy_rules().unit_cost_per_inflation,
                    [(InfantryCost, 500), (TransportCost, 400)].into()
                );
            }
            if raw == "0" {
                high.replace_paths.push(DIR.into());
            }
            let content = stack(&[low.clone(), high]);
            let mut game = opening(&content).unwrap();
            let date = game.start_date();
            let w = game.state_mut();
            assert_eq!(
                w.economy_rules().unit_cost_per_inflation,
                expected.map(|n| (target, n)).into_iter().collect()
            );
            let check = |w: &World, delta: i64| {
                for key in keys {
                    let rate = w
                        .country_modifier_breakdown("FRA", key)
                        .unwrap()
                        .permille_total;
                    assert_eq!(
                        rate,
                        if key == target { -100 + delta } else { 0 },
                        "{name} {raw} {key:?}"
                    );
                }
                for (kind, key, base) in
                    [(Cavalry, CavalryCost, 10), (Artillery, ArtilleryCost, 30)]
                {
                    let factor = if key == target { 850 + delta } else { 950 };
                    assert_eq!(w.recruitment_terms(1, kind).0, Money::new(base * factor, 3));
                }
            };
            check(w, 0);
            let sign = expected.unwrap_or_default().signum();
            for (id, delta) in [("fraction", 25), ("raise", 100)] {
                w.execute(
                    Command::EnactDecision {
                        country: "FRA".into(),
                        decision_id: id.into(),
                    },
                    date,
                )
                .unwrap();
                check(w, delta * sign);
            }
            assert_eq!(
                w.country_modifier_breakdown("FRA", ColonyCostModifier)
                    .unwrap()
                    .permille_total,
                200
            );
            let rows = audit::report(&scan::scan(&content).unwrap(), Some(w));
            let found = rows
                .iter()
                .filter(|b| b["name"] == "inflation")
                .flat_map(|b| b["fields"].as_array().unwrap())
                .find(|f| f["effective"] == true && f["raw_key"] == field);
            assert_eq!(found.is_some(), expected.is_some());
            if let Some(row) = found {
                assert_eq!(row["status"], "已装配");
                assert_eq!(row["sample"]["expected"], 100 * sign);
                assert!(row["consumer"].as_str().unwrap().contains(
                    if matches!(target, CavalryCost | ArtilleryCost) {
                        "quote_regiment"
                    } else {
                        "quote_ship"
                    }
                ));
            }
            Simulation::new(date).advance_days(w, 20, Some("FRA"));
            check(w, 99 * sign);
        }
    }
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_unit_inflation_reaches_paid_orders() {
    use augustus_core::{Command, ShipKind::*, UnitKind::*, World};
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let (extra,_tmp)=layer("prices",&[("decisions/prices.txt","country_decisions = {
        prices = { potential = { always = yes } allow = { always = yes } effect = { add_inflation = 10 add_treasury = 500 } }
    }")]);
    let content = ContentStack::from_layers([rules.stack.layers(), &[extra]].concat());
    let mut game = opening(&content).unwrap();
    let date = game.start_date();
    let w = game.state_mut();
    let cash = |w: &World, tag: &str| w.country(tag).unwrap().finances.treasury();
    let raise = |country: &str| Command::EnactDecision {
        country: country.into(),
        decision_id: "prices".into(),
    };
    let land = |w: &World| {
        [Infantry, Cavalry].map(|kind| w.quote_recruitment("FRA", 179, kind, date).unwrap().cost)
    };
    assert_eq!(land(w), [10, 25].map(Money::from));
    w.execute(raise("FRA"), date).unwrap();
    assert_eq!(land(w), [Money::from(11), Money::new(275, 1)]);
    let ships = [Heavy, Light, Galley, Transport];
    let costs = |w: &World| ships.map(|kind| w.quote_ship("ENG", 236, kind, date).unwrap().cost);
    assert_eq!(costs(w), [50, 20, 10, 12].map(Money::from));
    w.execute(raise("ENG"), date).unwrap();
    let prices = costs(w);
    assert_eq!(prices, [550, 220, 110, 132].map(|n| Money::new(n, 1)));
    for (kind, cost) in ships.into_iter().zip(prices) {
        let start = cash(w, "ENG");
        w.execute(
            Command::BuildShip {
                country: "ENG".into(),
                province: 236,
                kind,
            },
            date,
        )
        .unwrap();
        assert_eq!(cash(w, "ENG"), start - cost);
    }
    let (mut later, _) =
        OpeningWorld::load_requested(&content, Some("1579.1.23"), None, None).unwrap();
    let date = later.start_date();
    let w = later.state_mut();
    let cannon = |w: &World| w.quote_recruitment("FRA", 179, Artillery, date).unwrap();
    let old = cannon(w);
    w.execute(raise("FRA"), date).unwrap();
    let fresh = cannon(w);
    assert_eq!(fresh.cost - old.cost, Money::from(3));
    let start = cash(w, "FRA");
    assert_eq!(
        w.start_quoted_regiment("FRA", &old, date),
        Err(augustus_core::RecruitmentError::StaleQuote)
    );
    assert_eq!(cash(w, "FRA"), start);
    w.start_quoted_regiment("FRA", &fresh, date).unwrap();
    assert_eq!(cash(w, "FRA"), start - fresh.cost);
}

#[test]
fn cavalry_price_refreshes_for_owner_and_paid_order_survives_restore() {
    use augustus_core::{
        Command, SavedGame, Simulation,
        UnitKind::Cavalry,
        World,
        sync::{SeatFrame, SeatSyncTarget},
    };
    let (rules, _tmp) = layer(
        "contract",
        &[
            (
                "common/static_modifiers/contract.txt",
                "inflation = { cavalry_cost = 0.5 }",
            ),
            (
                "decisions/contract.txt",
                "country_decisions = {
            fund = { effect = { add_treasury = 100 } }
            raise = { effect = { add_inflation = 10 } }
        }",
            ),
        ],
    );
    let game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    let enact = |name: &str| Command::EnactDecision {
        country: "FRA".into(),
        decision_id: name.into(),
    };
    w.execute(enact("fund"), date).unwrap();
    let cash = |w: &World| w.country("FRA").unwrap().finances.treasury();
    let start = cash(&w);
    let quote = |w: &World| w.quote_recruitment("FRA", 1, Cavalry, date).unwrap();
    assert_eq!(quote(&w).cost, Money::TEN);
    w.start_recruitment("FRA", 1, Cavalry, date).unwrap();
    let order = w.recruitment(1).unwrap().id();
    let frame = || SeatFrame {
        date,
        humans: &["FRA"],
        events: &[],
    };
    let (base, mut cursor) = w.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &w.visibility_for(Some("FRA")),
        frame(),
    );
    let mut mirror = game.state().clone();
    mirror
        .apply_authoritative_baseline(game.state(), &base)
        .unwrap();
    w.take_change_log();
    w.execute(enact("raise"), date).unwrap();
    let delta = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
    mirror
        .apply_authoritative_patch(game.state(), &delta)
        .unwrap();
    let mut resumed = SavedGame::capture(&w, &Simulation::new(date), "FRA")
        .restore(game.state())
        .unwrap();
    for state in [&mut w, &mut mirror, &mut resumed.world] {
        assert_eq!(quote(state).cost, Money::from(60));
        assert_eq!(cash(state), start - Money::TEN);
        assert_eq!(
            state
                .cancel_recruitment("FRA", 1, order, date)
                .unwrap()
                .cost,
            Money::TEN
        );
        assert_eq!(cash(state), start);
    }
}

#[test]
fn war_goods_and_power_respect_independent_layer_winners() {
    use augustus_core::Command;
    let (low, _one) = layer(
        "low",
        &[
            (
                "common/static_modifiers/z.txt",
                "war_exhaustion = { global_trade_goods_size_modifier = -0.02 }
            occupied = { province_trade_power_modifier = -0.5 }
            under_siege = { province_trade_power_modifier = -0.25 }",
            ),
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
            ),
            (
                "decisions/fatigue.txt",
                "country_decisions = { fatigue = { effect = { add_war_exhaustion = 2.5 } } }",
            ),
        ],
    );
    for (name, raw, reverse, replace, expected) in [
        ("a", "0.123", false, false, Some([123, 123, 123])),
        ("a", "0.123", true, false, Some([-20, -500, -250])),
        ("z", "0", false, false, Some([0, 0, 0])),
        ("z", "bad", false, false, None),
        ("a", "missing", false, false, None),
        ("a", "-0.4", false, true, Some([-400, -400, -400])),
        ("a", "removed", false, true, None),
    ] {
        let mut text = String::from(
            "base_values = { global_manpower = 12 global_trade_goods_size_modifier = 0.1 } all_nations = { land_forcelimit = 6 } development = { land_forcelimit = 0.1 }",
        );
        if raw != "removed" {
            for (block, key, other) in [
                (
                    "war_exhaustion",
                    "global_trade_goods_size_modifier",
                    "trade_goods_size_modifier = 1 global_unrest = 1",
                ),
                (
                    "occupied",
                    "province_trade_power_modifier",
                    "global_prov_trade_power_modifier = 1 local_tax_modifier = -0.25",
                ),
                (
                    "under_siege",
                    "province_trade_power_modifier",
                    "global_prov_trade_power_modifier = 1 trade_goods_size_modifier = -0.25",
                ),
            ] {
                let field = if raw == "missing" {
                    String::new()
                } else {
                    format!("{key} = {raw} {key} = bad")
                };
                text.push_str(&format!(
                    " {block} = {{ {key} = 1 }} {block} = {{ {field} {other} }}"
                ));
            }
        }
        let (mut high, _two) = layer("high", &[(&format!("{DIR}/{name}.txt"), &text)]);
        if replace {
            high.replace_paths.push(DIR.into());
        }
        let mut layers = [low.clone(), high];
        if reverse {
            layers.reverse();
        }
        let content = stack(&layers);
        let mut game = opening(&content).unwrap();
        let date = game.start_date();
        let w = game.state_mut();
        let power = |w: &augustus_core::World| w.province_trade_power(3).unwrap().local_permille;
        assert_eq!(power(w), 0);
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "fatigue".into(),
            },
            date,
        )
        .unwrap();
        let [goods, occupied, siege] = expected.unwrap_or_default();
        let rules = w.economy_rules();
        assert_eq!(
            rules
                .war_exhaustion_permille
                .get(&ModifierKey::GoodsProducedModifier)
                .copied(),
            expected.map(|_| goods)
        );
        assert_eq!(rules.siege_trade_power_permille, expected.map(|_| siege));
        let base = 1100;
        let quantity = |rate| Money::new(12, 1) * Money::new(rate, 3);
        assert_eq!(
            w.goods_output(3).unwrap().quantity,
            quantity(base + goods * 5 / 2)
        );
        assert_eq!(w.goods_output(4).unwrap().quantity, quantity(base));
        w.declare_war("ENG", "FRA", date).unwrap();
        assert_eq!(power(w), occupied);
        let rows = audit::report(&scan::scan(&content).unwrap(), Some(w));
        let mut winners = 0;
        for block in &rows {
            if !matches!(
                block["name"].as_str(),
                Some("occupied" | "war_exhaustion" | "under_siege")
            ) {
                continue;
            }
            for field in block["fields"].as_array().unwrap() {
                if field["effective"] == true
                    && matches!(
                        field["raw_key"].as_str(),
                        Some("global_trade_goods_size_modifier" | "province_trade_power_modifier")
                    )
                {
                    winners += 1;
                    assert_eq!(
                        field["status"],
                        if block["name"] == "under_siege" {
                            "系数已装配，当前无样本"
                        } else {
                            "已装配"
                        }
                    );
                }
            }
        }
        assert_eq!(winners, if expected.is_some() { 3 } else { 0 });
    }
}

#[test]
fn subject_benefit_layers_replace_whole_blocks_and_restore_current_conditions() {
    use augustus_core::{SavedGame, Simulation};
    let (low, _a) = layer(
        "base_dues",
        &[
            (
                "history/diplomacy/dues.txt",
                "vassal = { first = FRA second = ENG start_date = 1444.11.11 }",
            ),
            (
                "common/subject_types/base.txt",
                "vassal = { modifier_subject = { modifier = gift } }",
            ),
            (
                "common/static_modifiers/z.txt",
                "gift = { land_forcelimit = 4 global_tax_income = 12 }",
            ),
        ],
    );
    let (high, _b) = layer(
        "new_dues",
        &[(
            "common/static_modifiers/a.txt",
            "gift = { global_tax_income = 60 }
         gift = { land_forcelimit = 7 land_forcelimit_flat = 0 global_tax_income = bad }",
        )],
    );
    let (waive, _c) = layer(
        "waive",
        &[(
            "common/subject_types/change.txt",
            "vassal = { modifier_subject = clear
            modifier_subject = { modifier = gift trigger = { always = no } } }",
        )],
    );
    let first = opening(&stack(std::slice::from_ref(&low))).unwrap();
    for (layers, limit, tax) in [
        (vec![low.clone(), high.clone()], 11, 2),
        (vec![high, low.clone()], 15, 3),
        (vec![low, waive], 11, 2),
    ] {
        let next = opening(&stack(&layers)).unwrap();
        let restored =
            SavedGame::capture(first.state(), &Simulation::new(first.start_date()), "ENG")
                .restore(next.state())
                .unwrap();
        for w in [next.state(), &restored.world] {
            assert_eq!(w.country_land_force_limit("ENG"), Some(limit));
            assert_eq!(
                w.country_monthly_budget("ENG").unwrap().tax,
                Money::from(tax)
            );
        }
    }
}

#[test]
fn subject_nation_uses_layer_block_and_rebuilds_conditions_on_restore() {
    use ModifierKey::{GlobalTaxIncome, LandForcelimitFlat, NavalForcelimitFlat};
    use augustus_core::{SavedGame, Simulation};
    let (low, _a) = layer(
        "dues",
        &[
            (
                "history/diplomacy/dues.txt",
                "vassal = { first = FRA second = ENG start_date = 1444.11.11 }",
            ),
            (
                "common/subject_types/shared.txt",
                "vassal = { modifier_subject = { modifier = subject_nation } }",
            ),
            (
                "common/static_modifiers/z.txt",
                "subject_nation = { global_tax_income = -6 land_forcelimit = -3 naval_forcelimit = -6 }",
            ),
        ],
    );
    let (mut high,_b)=layer("override",&[
        ("common/subject_types/shared.txt","vassal = { modifier_subject = { modifier = subject_nation trigger = { always = yes } } }"),
        ("common/static_modifiers/a.txt","development = { land_forcelimit = 0.1 } base_values = { global_manpower = 12 } all_nations = { land_forcelimit = 6 global_tax_income = 12 }
        subject_nation = { global_tax_income = -20 }
        subject_nation = { global_tax_income = -4 land_forcelimit = -7 land_forcelimit_flat = 0 naval_forcelimit = invalid }"),
    ]);
    let keys = [GlobalTaxIncome, LandForcelimitFlat, NavalForcelimitFlat];
    let dues = |w: &augustus_core::World| {
        keys.map(|key| {
            w.country_modifier_breakdown("ENG", key)
                .unwrap()
                .entries
                .into_iter()
                .filter(|e| matches!(e.source, ModifierSource::SubjectStatus { .. }))
                .map(|e| e.value)
                .collect::<Vec<_>>()
        })
    };
    for (reverse, replace) in [(false, false), (true, false), (false, true)] {
        if replace {
            high.replace_paths.push(DIR.into());
        }
        let content = if reverse {
            stack(&[high.clone(), low.clone()])
        } else {
            stack(&[low.clone(), high.clone()])
        };
        let game = opening(&content).unwrap();
        let w = game.state();
        let flat = |v: i32| vec![ModifierValue::Flat(v.into())];
        assert_eq!(
            dues(w),
            if reverse {
                [flat(-6), flat(-3), flat(-6)]
            } else {
                [flat(-4), flat(0), vec![]]
            }
        );
        assert_eq!(
            w.country_monthly_budget("ENG").unwrap().tax,
            Money::from(if reverse { 30 } else { 32 }) / Money::from(12)
        );
        let rows = audit::report(&scan::scan(&content).unwrap(), Some(w));
        let winners = rows
            .iter()
            .filter(|b| b["name"] == "subject_nation")
            .flat_map(|b| b["fields"].as_array().unwrap())
            .filter(|f| f["effective"] == true)
            .collect::<Vec<_>>();
        assert_eq!(winners.len(), if reverse { 3 } else { 2 });
        assert!(winners.iter().all(|f| f["trace"]["eligible_count"] == 1));
        assert!(
            winners
                .iter()
                .all(|f| f["status"] == "已装配" && f["sample"]["country"] == "ENG"),
            "{winners:?}"
        );
    }
    let game = opening(&stack(std::slice::from_ref(&low))).unwrap();
    let saved = SavedGame::capture(game.state(), &Simulation::new(game.start_date()), "FRA");
    let (patch, _c) = layer(
        "waiver",
        &[(
            "common/subject_types/shared.txt",
            "vassal = { modifier_subject = { modifier = subject_nation trigger = { always = no } } }",
        )],
    );
    let waived = opening(&stack(&[low, patch])).unwrap();
    let restored = saved.restore(waived.state()).unwrap().world;
    assert_eq!(dues(&restored), [vec![], vec![], vec![]]);
    assert_eq!(
        restored.country_monthly_budget("ENG").unwrap().tax,
        Money::from(2)
    );
}

#[test]
fn pool_rates_follow_the_winning_block_and_only_their_own_key() {
    use ModifierKey::*;
    let all = "war_exhaustion = { manpower_recovery_speed = -0.01 sailors_recovery_speed = -0.02 }
               occupied = { local_manpower_modifier = -0.3 local_sailors_modifier = -0.4 }
               devastation = { local_manpower_modifier = -1 local_sailors_modifier = -2 }";
    let (low, _low) = layer("low", &[("common/static_modifiers/z.txt", all)]);
    let expected = [-10, -20, -300, -400, -1000, -2000].map(Some);
    for (i, (block, field)) in [
        ("war_exhaustion", "manpower_recovery_speed"),
        ("war_exhaustion", "sailors_recovery_speed"),
        ("occupied", "local_manpower_modifier"),
        ("occupied", "local_sailors_modifier"),
        ("devastation", "local_manpower_modifier"),
        ("devastation", "local_sailors_modifier"),
    ]
    .into_iter()
    .enumerate()
    {
        for (name, amount, rate, reverse, replace) in [
            ("a", "0.1256", Some(126), false, false),
            ("a", "0.1256", Some(126), true, false),
            ("z", "0", Some(0), false, false),
            ("a", "bad", None, false, true),
        ] {
            let text = format!(
                "base_values = {{ global_manpower = 12 }}
                all_nations = {{ land_forcelimit = 6 }} development = {{ land_forcelimit = 0.1 }}
                {block} = {{ {field} = 1 }} {block} = {{ {field} = {amount} }}"
            );
            let (mut high, _high) = layer("high", &[(&format!("{DIR}/{name}.txt"), &text)]);
            if replace {
                high.replace_paths.push(DIR.into());
            }
            let mut layers = [low.clone(), high];
            if reverse {
                layers.reverse();
            }
            let content = stack(&layers);
            let game = opening(&content).unwrap();
            let r = game.state().economy_rules();
            let occ = |k| match r.occupied_modifiers.get(&k) {
                Some(ModifierValue::Permille(n)) => Some(*n),
                _ => None,
            };
            let actual = [
                r.war_exhaustion_permille
                    .get(&ManpowerRecoverySpeed)
                    .copied(),
                r.war_exhaustion_permille
                    .get(&SailorsRecoverySpeed)
                    .copied(),
                occ(LocalManpowerModifier),
                occ(LocalSailorsModifier),
                r.devastation_permille.get(&LocalManpowerModifier).copied(),
                r.devastation_permille.get(&LocalSailorsModifier).copied(),
            ];
            let mut wanted = if replace || name == "z" {
                [None; 6]
            } else {
                expected
            };
            if !reverse {
                wanted[i] = rate;
                wanted[i ^ 1] = None;
            }
            assert_eq!(actual, wanted, "{field} {name} {amount} {reverse}");
        }
    }
}

#[test]
fn damaged_ports_and_exhaustion_settle_from_opening_balances() {
    use augustus_core::{
        Command, NavalRules, SavedGame, Simulation, UnitKind, World,
        sync::{SeatFrame, SeatSyncTarget},
    };
    let (rates,_dir)=layer("pools",&[
        ("common/static_modifiers/pools.txt","base_values = { war_exhaustion = -0.5 }
         war_exhaustion = { global_unrest = 1 global_trade_goods_size_modifier = -0.02 manpower_recovery_speed = -0.02 sailors_recovery_speed = -0.04 }
         occupied = { local_manpower_modifier = -0.5 local_sailors_modifier = -0.5 }
         devastation = { trade_goods_size_modifier = -0.8 local_manpower_modifier = -1 local_sailors_modifier = -2 }"),
        ("common/defines/land.lua","NDefines.NMilitary.CONTROL_DEVASTATION_IMPACT = -60"),
        ("decisions/pools.txt","country_decisions = {
         spend = { effect = { add_manpower = -15.6 add_sailors = -1900 } }
         strain = { effect = { add_war_exhaustion = 5 } }
         damage = { effect = { 3 = { add_devastation = 25 } 1 = { add_devastation = 25 } } }
         destroy = { effect = { 3 = { add_devastation = 100 } } }
         repair = { effect = { 3 = { add_devastation = -100 } } }
         transfer = { effect = { 3 = { cede_province = ENG } } }
         invalid = { effect = { 3 = { add_devastation = 100 } add_war_exhaustion = 4 change_tag = ENG } }
        }"),
    ]);
    let content = stack(&[rates]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let initial = game.into_world().with_naval_rules(NavalRules {
        ports: [(3, 5)].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ..Default::default()
    });
    let mut w = initial.clone();
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: id.into(),
            },
            date,
        )
    };
    let mp = |w: &World| w.country_manpower("FRA").unwrap();
    assert!(enact(&mut w, "invalid").is_err());
    assert_eq!(w.sailors("FRA"), (1900, 1900));
    assert_eq!(mp(&w), mp(&initial));
    assert_eq!(w.country("FRA").unwrap().war_exhaustion_milli, 0);
    enact(&mut w, "destroy").unwrap();
    assert_eq!(w.sailors("FRA"), (0, 0));
    assert_eq!(w.province_manpower(3), Some(0));
    assert_eq!(
        (mp(&w).available, mp(&w).capacity, mp(&w).monthly_recovery),
        (16500, 15000, 0)
    );
    enact(&mut w, "repair").unwrap();
    assert_eq!(w.sailors("FRA"), (0, 1900));
    let mut w = initial.clone();
    let frame = || SeatFrame {
        date,
        humans: &["FRA"],
        events: &[],
    };
    let (base, mut cursor) = w.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &w.visibility_for(Some("FRA")),
        frame(),
    );
    let mut mirror = w.clone();
    mirror
        .apply_authoritative_baseline(&initial, &base)
        .unwrap();
    w.take_change_log();
    enact(&mut w, "spend").unwrap();
    assert_eq!((mp(&w).available, mp(&w).monthly_recovery), (900, 137));
    enact(&mut w, "strain").unwrap();
    assert_eq!(mp(&w).monthly_recovery, 123);
    enact(&mut w, "damage").unwrap();
    assert!(
        w.quote_recruitment("FRA", 1, UnitKind::Infantry, date)
            .is_err()
    );
    let patch = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
    assert_eq!(
        patch.extensions().unwrap().devastation_units[&1],
        Some(Money::from(300))
    );
    for (id, units) in [(1, 1201), (4, 300)] {
        let mut invalid = patch.clone();
        invalid
            .extensions_mut()
            .devastation_units
            .insert(id, Some(Money::from(units)));
        assert!(
            mirror
                .apply_authoritative_patch(&initial, &invalid)
                .is_err()
        );
        assert_eq!(mp(&mirror), mp(&initial));
        assert_eq!(mirror.sailors("FRA"), (1900, 1900));
    }
    mirror.apply_authoritative_patch(&initial, &patch).unwrap();
    for world in [&w, &mirror] {
        assert_eq!(world.province_sailors(1), Some(0));
        assert_eq!(world.province_sailors(3), Some(950));
        assert_eq!(world.province_manpower(1), Some(1125));
        assert_eq!(world.province_manpower(3), Some(1125));
        assert_eq!(world.sailors("FRA"), (0, 950));
        assert_eq!(
            (mp(world).capacity, mp(world).monthly_recovery),
            (15750, 118)
        );
    }
    let report = audit::report(&scan::scan(&content).unwrap(), Some(&w));
    let sampled: Vec<_> = report
        .iter()
        .filter(|b| b["name"] == "devastation" || b["name"] == "war_exhaustion")
        .flat_map(|b| b["fields"].as_array().unwrap())
        .filter(|f| f["effective"] == true)
        .collect();
    assert_eq!(sampled.len(), 7);
    for field in sampled {
        assert_eq!(field["status"], "已装配", "{field}");
    }
    assert_eq!(w.province_goods_output(3).unwrap().0, Money::new(84, 2));
    let mut transferred = w.clone();
    enact(&mut transferred, "transfer").unwrap();
    // 荒废仍在，换主后只撤掉原省主的厌战贡献。
    assert_eq!(
        transferred.province_goods_output(3).unwrap().0,
        Money::new(96, 2)
    );
    assert_eq!(
        transferred.province_effective_autonomy_milli(3),
        Some(75_000)
    );
    assert_eq!(transferred.province_manpower(3), Some(1125 / 4));
    assert_eq!(transferred.province_sailors(3), Some(950 / 4));
    assert_eq!(transferred.sailors("FRA"), (0, 0));
    assert_eq!(transferred.sailors("ENG").0, 0);
    assert!(transferred.sailors("ENG").1 > 0);
    let revoked =
        transferred.extract_seat_delta(&mut cursor, frame(), transferred.change_log(), None);
    assert_eq!(revoked.extensions().unwrap().devastation_units[&3], None);
    let mut sim = Simulation::new(date);
    for (days, men, sailors, cap, ports) in
        [(20, 1018, 76, 15900, 1140), (31, 1138, 169, 16050, 1330)]
    {
        let mut restored = SavedGame::capture(&w, &sim, "FRA")
            .restore(&initial)
            .unwrap();
        sim.advance_days(&mut w, days, None);
        restored
            .simulation
            .advance_days(&mut restored.world, days, None);
        assert_eq!(mp(&w), mp(&restored.world));
        assert_eq!(w.sailors("FRA"), restored.world.sailors("FRA"));
        assert_eq!((mp(&w).available, mp(&w).capacity), (men, cap));
        assert_eq!(w.sailors("FRA"), (sailors, ports));
        assert!(
            w.quote_recruitment("FRA", 1, UnitKind::Infantry, sim.clock().date())
                .is_ok()
        );
    }
}

#[test]
fn each_pool_source_changes_only_its_own_monthly_credit() {
    use ModifierKey::*;
    use augustus_core::{Command, NavalRules, Simulation, World};
    let (layer,_dir)=layer("harbour",&[
        ("history/provinces/3 - Gale.txt","owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed"),
        ("common/static_modifiers/harbour.txt","
          war_exhaustion = { manpower_recovery_speed = -0.02 sailors_recovery_speed = -0.04 }
          occupied = { local_manpower_modifier = -0.5 local_sailors_modifier = -0.25 }
          devastation = { local_manpower_modifier = -1 local_sailors_modifier = -1.5 }"),
        ("decisions/harbour.txt","country_decisions = {
          muster = { effect = { add_manpower = -10 add_sailors = -1900 add_war_exhaustion = 5 3 = { add_devastation = 25 } } }
        }"),
    ]);
    let content = stack(&[layer]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut base = game.into_world().with_naval_rules(NavalRules {
        ports: [(3, 5)].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ..Default::default()
    });
    base.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "muster".into(),
        },
        date,
    )
    .unwrap();
    let local = |w: &World| {
        (
            w.province_manpower(3).unwrap(),
            w.province_sailors(3).unwrap(),
        )
    };
    assert_eq!(local(&base), (1125, 1187));
    let foreign = base.country_manpower("ENG").unwrap().capacity;
    base.declare_war("ENG", "FRA", date).unwrap();
    assert_eq!(local(&base), (375, 712));
    assert_eq!(base.sailors("ENG"), (0, 0));
    assert_eq!(base.country_manpower("ENG").unwrap().capacity, foreign);
    let report = audit::report(&scan::scan(&content).unwrap(), Some(&base));
    let fields: Vec<_> = report
        .iter()
        .filter(|b| b["name"] == "occupied")
        .flat_map(|b| b["fields"].as_array().unwrap())
        .filter(|f| f["effective"] == true)
        .collect();
    assert_eq!(fields.len(), 2);
    for f in fields {
        assert_eq!(f["status"], "已装配", "{f}");
    }
    let advance = |mut w: World| {
        let before = w.country_manpower("FRA").unwrap();
        assert_eq!(before.available, 6500);
        assert_eq!(w.sailors("FRA").0, 0);
        let mut sim = Simulation::new(date);
        let mut credits = Vec::new();
        for days in [20, 31] {
            let prior = w.country_manpower("FRA").unwrap();
            let sailors = w.sailors("FRA").0;
            sim.advance_days(&mut w, days, None);
            let current = w.country_manpower("FRA").unwrap();
            assert_eq!(current.available - prior.available, prior.monthly_recovery);
            credits.push((current.available, w.sailors("FRA").0));
            assert!(w.sailors("FRA").0 > sailors);
        }
        credits
    };
    let both = advance(base.clone());
    for (key, occupied, expected) in [
        (ManpowerRecoverySpeed, false, (375, 712)),
        (SailorsRecoverySpeed, false, (375, 712)),
        (LocalManpowerModifier, true, (1125, 712)),
        (LocalSailorsModifier, true, (375, 1187)),
        (LocalManpowerModifier, false, (750, 712)),
        (LocalSailorsModifier, false, (375, 1425)),
    ] {
        let mut rules = base.economy_rules().clone();
        if occupied {
            rules.occupied_modifiers.remove(&key);
        } else if rules.war_exhaustion_permille.remove(&key).is_none() {
            rules.devastation_permille.remove(&key);
        }
        let without = base.clone().with_economy_rules(rules);
        assert_eq!(local(&without), expected);
        for ((men, crew), &(land, sea)) in advance(without).into_iter().zip(&both) {
            if matches!(key, ManpowerRecoverySpeed | LocalManpowerModifier) {
                assert!(men > land);
                assert_eq!(crew, sea);
            } else {
                assert_eq!(men, land);
                assert!(crew > sea);
            }
        }
    }
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn joint_real_subject_prices_and_wartime_income() {
    use augustus_core::{Command, ModifierKey::*, Simulation, UnitKind, World};
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let (extra, _tmp) = layer(
        "joint",
        &[(
            "decisions/joint.txt",
            "country_decisions = {
        joint = { potential = { tag = FRA } effect = {
          add_treasury = 500
          add_war_exhaustion = 5 add_inflation = 10
        } }
        demobilize = { effect = { add_manpower = -100 add_sailors = -100000 } }
    }",
        )],
    );
    let content = ContentStack::from_layers([rules.stack.layers(), &[extra]].concat());
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.into_world();
    for tag in ["AMG", "AUV", "BOU", "FOI", "ORL"] {
        assert_eq!(
            w.diplomacy().subject(tag).unwrap().script_type_id(),
            "appanage"
        );
        for key in [GlobalTaxIncome, LandForcelimitFlat, NavalForcelimitFlat] {
            assert!(
                !w.country_modifier_breakdown(tag, key)
                    .unwrap()
                    .entries
                    .iter()
                    .any(|e| matches!(e.source, ModifierSource::SubjectStatus { .. }))
            );
        }
    }
    assert_eq!(w.country_land_force_limit("AMG"), Some(8));
    assert_eq!(w.country_naval_force_limit("AMG"), Some(12));
    devotion::assert_bam_tax(&w);
    let quote = |w: &World| {
        w.quote_recruitment("FRA", 179, UnitKind::Cavalry, date)
            .unwrap()
            .cost
    };
    assert_eq!(quote(&w), Money::from(25));
    let budget = |w: &World| w.country_monthly_budget("FRA").unwrap();
    let old = budget(&w);
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "joint".into(),
        },
        date,
    )
    .unwrap();
    for (key, n) in [
        (ManpowerRecoverySpeed, -50),
        (SailorsRecoverySpeed, -50),
        (GoodsProducedModifier, -100),
    ] {
        let entries = w.country_modifier_breakdown("FRA", key).unwrap().entries;
        assert_eq!(
            entries
                .iter()
                .filter(|e| e.source == ModifierSource::WarExhaustion)
                .map(|e| e.value)
                .collect::<Vec<_>>(),
            [ModifierValue::Permille(n)]
        );
    }
    let now = budget(&w);
    assert!(old.production > now.production && old.trade > now.trade);
    assert_eq!(quote(&w), Money::new(275, 1));
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "demobilize".into(),
        },
        date,
    )
    .unwrap();
    // 其他省份的负容忍会通过贸易网络影响法国。保留旧系数为零时的独立对照。
    let mut religion = w.religion_rules().clone();
    let goods = religion.intolerance_goods_permille;
    assert_eq!(goods, 100);
    // 保留原来的两组无派系对照，再核对执政派系参与国家贸易后的实际值。
    for (factions, rate, december, january_eve, january) in [
        (false, 0, 3236, 3223, 3224),
        (false, goods, 3234, 3222, 3222),
        (true, 0, 3236, 3223, 3223),
        (true, goods, 3234, 3220, 3220),
    ] {
        religion.intolerance_goods_permille = rate;
        let mut w = w.clone().with_religion_rules(religion.clone());
        if !factions {
            let mut catalog = w.script_catalog().clone();
            catalog.faction_effects.clear();
            w = w.with_script_catalog(catalog);
        }
        let mut sim = Simulation::new(date);
        for (days, eve_trade, opening_trade, production, sailors) in [
            (20, december, december, 3714, 23),
            (31, january_eve, january, 3724, 46),
        ] {
            sim.advance_days(&mut w, days - 1, None);
            let mp = w.country_manpower("FRA").unwrap();
            let sea = w.sailors("FRA").0;
            let forecast = w
                .forecast_country_monthly_budget("FRA", sim.clock().date())
                .unwrap();
            let cash = w.country("FRA").unwrap().finances.treasury();
            sim.advance_days(&mut w, 1, None);
            let next = w.country_manpower("FRA").unwrap();
            let finances = &w.country("FRA").unwrap().finances;
            let bill = finances.last_settlement().unwrap();
            eprintln!(
                "{} men {} -> {}, sailors {} -> {}, production {}, trade {}, treasury {} -> {}",
                sim.clock().date(),
                mp.available,
                next.available,
                sea,
                w.sailors("FRA").0,
                bill.production,
                bill.trade,
                cash,
                finances.treasury()
            );
            assert_eq!(next.available, mp.available + mp.monthly_recovery);
            assert_eq!(w.sailors("FRA").0, sailors);
            assert_eq!(forecast.production, Money::new(production, 3));
            eprintln!(
                "factions={factions} goods_rate={rate} eve={} settlement={}",
                forecast.trade, bill.trade
            );
            assert_eq!(
                w.country_tags()
                    .any(|tag| w.government_factions(tag).is_some()),
                factions
            );
            assert_eq!(forecast.trade, Money::new(eve_trade, 3));
            assert_eq!(bill.production, forecast.production);
            // 1 月 1 日先执行 TimedModifiers，再计算月账贸易，故分别核对前夜和结算时的收入。
            assert_eq!(bill.trade, Money::new(opening_trade, 3));
            assert_eq!(finances.treasury() - cash, bill.balance());
        }
    }
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_exhaustion_project_times() {
    use augustus_core::{Command, ShipKind::*, UnitKind::*, World};
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let (extra,_tmp)=layer("fatigue",&[("decisions/fatigue.txt","country_decisions = {
        fatigue = { potential = { always = yes } allow = { always = yes } effect = { add_war_exhaustion = 5 add_treasury = 500 } }
    }")]);
    let content = ContentStack::from_layers([rules.stack.layers(), &[extra]].concat());
    let mut game = opening(&content).unwrap();
    let date = game.start_date();
    let w = game.state_mut();
    let raise = |country: &str| Command::EnactDecision {
        country: country.into(),
        decision_id: "fatigue".into(),
    };
    let days = |w: &World| {
        [Infantry, Cavalry].map(|k| {
            date.days_until(
                w.quote_recruitment("FRA", 179, k, date)
                    .unwrap()
                    .completes_on,
            )
        })
    };
    let sea = |w: &World| {
        [Heavy, Light, Galley, Transport]
            .map(|k| date.days_until(w.quote_ship("ENG", 236, k, date).unwrap().task.completes_on))
    };
    use ModifierKey::*;
    let before = (days(w), sea(w));
    let rules = w.politics_rules();
    assert_eq!(
        (
            rules.core_months,
            rules.core_months_minimum,
            rules.core_months_maximum
        ),
        (36, 6, 240)
    );
    w.execute(raise("FRA"), date).unwrap();
    w.execute(raise("ENG"), date).unwrap();
    assert_eq!(before.1, [730, 365, 365, 365]);
    assert_eq!(sea(w), [803, 402, 402, 402]);
    assert_eq!(before.0, [56, 83]);
    assert_eq!(days(w), [62, 92]);
    for (key, rate) in [
        (GlobalRegimentRecruitSpeed, 20),
        (GlobalShipRecruitSpeed, 20),
        (SiegeAbility, -10),
        (CoreCreationCost, 30),
    ] {
        assert_eq!(w.economy_rules().war_exhaustion_permille[&key], rate);
        let detail = w.country_modifier_breakdown("FRA", key).unwrap();
        let entries = detail
            .entries
            .iter()
            .filter(|e| e.source == ModifierSource::WarExhaustion)
            .map(|e| e.value)
            .collect::<Vec<_>>();
        assert_eq!(entries, [ModifierValue::Permille(rate * 5)]);
    }
}

#[test]
fn exhaustion_project_rates_are_independent_and_replace_the_whole_block() {
    use ModifierKey::*;
    use augustus_core::{Command, World};
    let fields = [
        (
            "global_regiment_recruit_speed",
            GlobalRegimentRecruitSpeed,
            "quote_regiment",
        ),
        (
            "global_ship_recruit_speed",
            GlobalShipRecruitSpeed,
            "quote_ship",
        ),
        ("core_creation", CoreCreationCost, "quote_coring"),
        ("siege_ability", SiegeAbility, "tick_siege"),
    ];
    let (low, _a) = layer(
        "low",
        &[
            (
                "common/static_modifiers/z.txt",
                "war_exhaustion = { global_unrest = 1 siege_ability = 0.9 }",
            ),
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA controller = FRA base_tax = 8 base_production = 6 base_manpower = 6 trade_goods = reed",
            ),
            (
                "common/defines/projects.lua",
                "NDefines.NCountry.MONTHS_TO_CORE = 40
              NDefines.NCountry.MONTHS_TO_CORE_MINIMUM = 25
              NDefines.NCountry.MONTHS_TO_CORE_MAXIMUM = 48",
            ),
            (
                "decisions/strain.txt",
                "country_decisions = {
          fraction = { effect = { add_war_exhaustion = 0.555 } }
          five = { effect = { add_war_exhaustion = 4.445 } }
          high = { effect = { add_war_exhaustion = 14.999 } }
          clear = { effect = { add_war_exhaustion = -20 } }
        }",
            ),
        ],
    );
    for (name, target, consumer) in fields {
        for (file, raw, rate) in [
            ("a", "0.0256", Some(26)),
            ("z", "-0.021", Some(-21)),
            ("a", "0", Some(0)),
            ("a", "bad", None),
        ] {
            let text = format!(
                "base_values = {{ global_manpower = 12 }}
              all_nations = {{ land_forcelimit = 6 }} development = {{ land_forcelimit = 0.1 }}
              war_exhaustion = {{ {name} = 0.8 }} war_exhaustion = {{ {name} = {raw} }}"
            );
            let idea = format!(
                "civic = {{ free = yes trigger = {{ tag = FRA }} start = {{ {name} = -0.1 }} }}"
            );
            let (mut high, _b) = layer(
                "high",
                &[
                    (&format!("{DIR}/{file}.txt"), &text),
                    ("common/ideas/projects.txt", &idea),
                ],
            );
            if raw == "0" {
                high.replace_paths.push(DIR.into());
            }
            if raw == "0.0256" {
                let reversed = opening(&stack(&[high.clone(), low.clone()])).unwrap();
                assert_eq!(
                    reversed.state().economy_rules().war_exhaustion_permille,
                    [(SiegeAbility, 900)].into()
                );
            }
            let content = stack(&[low.clone(), high]);
            let mut game = opening(&content).unwrap();
            let date = game.start_date();
            let w = game.state_mut();
            assert_eq!(
                w.economy_rules().war_exhaustion_permille,
                rate.map(|n| (target, n)).into_iter().collect()
            );

            assert_eq!(
                w.country_modifier_breakdown("ENG", target)
                    .unwrap()
                    .permille_total,
                0
            );
            let check = |w: &World, milli: i64| {
                assert_eq!(
                    i64::from(w.country("FRA").unwrap().war_exhaustion_milli),
                    milli
                );
                let delta = rate.unwrap_or_default() * milli / 1000;
                for (_, key, _) in fields {
                    let detail = w.country_modifier_breakdown("FRA", key).unwrap();
                    assert_eq!(
                        detail.permille_total,
                        if key == target { -100 + delta } else { 0 },
                        "{name} {raw} {key:?}"
                    );
                    assert_eq!(
                        detail
                            .entries
                            .iter()
                            .filter(|e| e.source == ModifierSource::WarExhaustion)
                            .count(),
                        usize::from(key == target && delta != 0)
                    );
                }
                let factor = |key| if key == target { 900 + delta } else { 1000 };
                let project = w.quote_coring("FRA", 3, date).unwrap();
                let months = (40 * factor(CoreCreationCost) / 1000).clamp(25, 48);
                assert_eq!(
                    project.task.completes_on,
                    date.checked_add_months(months as u32).unwrap()
                );
                let full = (200 * factor(CoreCreationCost) / 1000) as u32;
                assert_eq!(project.paid_adm, full);
                assert_eq!(
                    w.recruitment_terms(1, augustus_core::UnitKind::Infantry).1,
                    ((24 * factor(GlobalRegimentRecruitSpeed) + 999) / 1000) as u32
                );
                assert_eq!(
                    w.siege_context(Some("FRA"), 4, 0).siege_ability_permille,
                    if target == SiegeAbility {
                        -100 + delta
                    } else {
                        0
                    }
                );
            };
            check(w, 0);
            for (id, milli) in [
                ("fraction", 555),
                ("five", 5000),
                ("high", 19999),
                ("clear", 0),
            ] {
                w.execute(
                    Command::EnactDecision {
                        country: "FRA".into(),
                        decision_id: id.into(),
                    },
                    date,
                )
                .unwrap();
                check(w, milli);
                if milli == 5000 {
                    let rows = audit::report(&scan::scan(&content).unwrap(), Some(w));
                    let found = rows
                        .iter()
                        .filter(|b| b["name"] == "war_exhaustion")
                        .flat_map(|b| b["fields"].as_array().unwrap())
                        .find(|f| f["effective"] == true && f["raw_key"] == name);
                    assert_eq!(found.is_some(), rate.is_some());
                    if let Some(row) = found {
                        assert_eq!(row["status"], "已装配");
                        assert_eq!(row["sample"]["expected"], rate.unwrap() * 5);
                        assert!(row["consumer"].as_str().unwrap().contains(consumer));
                    }
                }
            }
        }
    }
}

#[test]
fn exhaustion_locks_paid_land_and_sea_dates_across_month_end_and_restore() {
    use augustus_core::{
        Command, NavalRules, SavedGame, ShipDefinition, ShipKind::Light, Simulation, UnitKind::*,
        World,
    };
    let (orders,_root)=layer("orders",&[
        ("common/static_modifiers/orders.txt","base_values = { war_exhaustion = -0.5 }
        inflation = { infantry_cost = 0.01 light_ship_cost = 0.01 }
        war_exhaustion = { global_regiment_recruit_speed = 0.051 global_ship_recruit_speed = -0.03
        global_unrest = 1 global_trade_goods_size_modifier = -0.02 manpower_recovery_speed = -0.01 sailors_recovery_speed = -0.01 }"),
        ("decisions/orders.txt","country_decisions = {
          fund = { effect = { add_treasury = 100 add_inflation = 10 } }
          fail = { effect = { add_war_exhaustion = 7 change_tag = ENG } }
          strain = { effect = { add_war_exhaustion = 5 } }
          relief = { effect = { add_war_exhaustion = -20 } }
        }"),
    ]);
    let game = opening(&stack(&[orders])).unwrap();
    let date = game.start_date();
    let initial = game.into_world().with_naval_rules(NavalRules {
        ports: [(3, 5)].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ships: [(
            "cutter".into(),
            ShipDefinition {
                id: "cutter".into(),
                kind: Light,
                dip_tech: 0,
                cost: Money::TEN,
                days: 41,
                sailors: 50,
                speed: Money::ONE,
                annual_maintenance: Money::ZERO,
                hull: 100,
                cannons: 10,
                trade_power: Money::ZERO,
            },
        )]
        .into(),
        ..Default::default()
    });
    let mut w = initial.clone();
    let enact = |w: &mut World, id: &str, now| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: id.into(),
            },
            now,
        )
    };
    let land = |w: &World| [Infantry, Cavalry, Artillery].map(|k| w.recruitment_terms(1, k).1);
    let sea = |w: &World, now| w.quote_ship("FRA", 3, Light, now).unwrap();
    enact(&mut w, "fund", date).unwrap();
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let frame = || SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let mut seats = ["FRA", "ENG"].map(|tag| {
        let (base, cursor) = w.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &w.visibility_for(Some(tag)),
            frame(),
        );
        let mut mirror = initial.clone();
        mirror
            .apply_authoritative_baseline(&initial, &base)
            .unwrap();
        (tag, cursor, mirror)
    });
    w.take_change_log();
    let old = w.quote_recruitment("FRA", 1, Infantry, date).unwrap();
    assert!(enact(&mut w, "fail", date).is_err());
    assert_eq!(land(&w), [24, 30, 120]);
    assert_eq!(sea(&w, date).task.progress(date).total_days, 41);
    enact(&mut w, "strain", date).unwrap();
    assert_eq!(land(&w), [31, 38, 151]);
    assert_eq!(sea(&w, date).task.progress(date).total_days, 35);
    for (key, expected) in [
        (ModifierKey::GoodsProducedModifier, -100),
        (ModifierKey::ManpowerRecoverySpeed, -50),
        (ModifierKey::SailorsRecoverySpeed, -50),
    ] {
        assert_eq!(
            w.country_modifier_breakdown("FRA", key)
                .unwrap()
                .permille_total,
            expected
        );
    }
    assert_eq!(
        w.country_modifier_breakdown("FRA", ModifierKey::GlobalUnrest)
            .unwrap()
            .flat_total,
        Money::from(5)
    );
    let cash = |w: &World| w.country("FRA").unwrap().finances.treasury();
    let start = cash(&w);
    assert!(w.start_quoted_regiment("FRA", &old, date).is_err());
    let buy = |w: &mut World| {
        w.start_recruitment("FRA", 1, Infantry, date).unwrap();
        w.execute(
            Command::BuildShip {
                country: "FRA".into(),
                province: 3,
                kind: Light,
            },
            date,
        )
        .unwrap();
    };
    buy(&mut w);
    assert_eq!(cash(&w), start - old.cost - Money::from(11));
    buy(&mut w);
    for (tag, cursor, mirror) in &mut seats {
        let patch = w.extract_seat_delta(cursor, frame(), w.change_log(), None);
        let own = *tag == "FRA";
        assert_eq!(patch.tables.recruitments.contains_key(&1), own);
        assert_eq!(patch.tables.orders.contains_key(&3), own);
        mirror.apply_authoritative_patch(&initial, &patch).unwrap();
        assert_eq!(mirror.recruitment_queue(1).len(), if own { 2 } else { 0 });
        assert_eq!(mirror.ship_queue(3).len(), if own { 2 } else { 0 });
        if own {
            assert_eq!(land(mirror), land(&w));
            assert_eq!(sea(mirror, date).task, sea(&w, date).task);
        }
    }
    let army = w.recruitment_queue(1)[0].id();
    let ship = w.ship_queue(3)[0].id;
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 20, Some("FRA"));
    let now = date.checked_add_days(20).unwrap();
    assert_eq!(w.country("FRA").unwrap().war_exhaustion_milli, 4500);
    assert_eq!(land(&w)[0], 30);
    assert_eq!(sea(&w, now).task.progress(now).total_days, 36);
    enact(&mut w, "relief", now).unwrap();
    assert_eq!(land(&w)[0], 24);
    assert_eq!(sea(&w, now).task.progress(now).total_days, 41);
    let restored = SavedGame::capture(&w, &sim, "FRA")
        .restore(&initial)
        .unwrap();
    for (mut w, mut sim) in [(w, sim), (restored.world, restored.simulation)] {
        assert_eq!(
            w.recruitment_queue(1)[1].completes_on,
            date.checked_add_days(62).unwrap()
        );
        assert_eq!(
            w.ship_queue(3)[1].task.completes_on,
            date.checked_add_days(70).unwrap()
        );
        let mut canceled = w.clone();
        assert_eq!(
            canceled
                .cancel_recruitment("FRA", 1, army, now)
                .unwrap()
                .cost,
            old.cost / Money::TWO
        );
        assert_eq!(
            canceled.recruitment_queue(1)[0].completes_on,
            now.checked_add_days(31).unwrap()
        );
        for (days, land_ready, sea_ready) in [
            (10, false, false),
            (1, true, false),
            (3, true, false),
            (1, true, true),
        ] {
            sim.advance_days(&mut w, days, Some("FRA"));
            assert_eq!(w.armies().contains_key(&army), land_ready);
            assert_eq!(
                w.fleets().values().any(|f| f.ships.contains_key(&ship)),
                sea_ready
            );
        }
    }
}

#[path = "static_coverage/conditions.rs"]
mod conditions;
#[path = "static_coverage/fees.rs"]
mod fees;

mod institution_spread {
    use super::*;
    use augustus_core::{Command, GameDate, Simulation, World};

    fn press() -> (OpeningWorld, Vec<scan::Block>) {
        let (overlay, _dir) = layer("press", &[
            ("history/provinces/3 - Gale.txt", "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed"),
            ("common/static_modifiers/press.txt", "
              occupied = { local_institution_spread = -0.125 }
              under_siege = { local_institution_spread = -0.25 }
              devastation = { local_institution_spread = -2 }"),
            ("common/institutions/press.txt", "press = {
                history = { is_year = 1400 province_id = 4 }
                can_embrace = { always = yes }
                embracement_speed = { modifier = { factor = 12.011 any_neighbor_province = { press = 100 } } }
            }
            relay = {
                history = { is_year = 1400 province_id = 2 }
                can_embrace = { NOT = { province_id = 1 } }
                embracement_speed = { modifier = { factor = 12 any_neighbor_province = { relay = 100 } } }
            }"),
            ("common/event_modifiers/press.txt", "patron = { global_institution_spread = 0.5 }"),
            ("decisions/press.txt", "country_decisions = {
              patronage = { ai_will_do = { factor = 0 } effect = { add_country_modifier = { name = patron duration = -1 } } }
              damage = { ai_will_do = { factor = 0 } effect = {
                add_treasury = 500
                3 = {
                  add_devastation = 25
                  add_institution_embracement = { which = press value = 99 }
                  add_institution_embracement = { which = relay value = 99.9 }
                }
              } }
              ruin = { ai_will_do = { factor = 0 } effect = { 3 = { add_devastation = 100 } } }
              transfer = { ai_will_do = { factor = 0 } effect = { 3 = { cede_province = ENG } } }
            }"),
        ]);
        let content = stack(&[overlay]);
        (opening(&content).unwrap(), scan::scan(&content).unwrap())
    }

    fn decision(w: &mut World, name: &str, date: GameDate) {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: name.into(),
            },
            date,
        )
        .unwrap();
    }

    #[test]
    fn spread_follows_the_receiver_and_delays_ai_embrace() {
        let (game, _) = press();
        let date = game.start_date();
        let mut w = game.into_world();
        let growth = |w: &World, id| w.institution_monthly_growth(id, "press", date);
        assert_eq!(growth(&w, 3), 1000);
        assert_eq!(growth(&w, 2), 0);
        decision(&mut w, "damage", date);
        assert_eq!(w.institutions().progress(3, "press"), 99000);
        assert_eq!(growth(&w, 3), 500);
        let mut ruined = w.clone();
        decision(&mut ruined, "ruin", date);
        assert_eq!(growth(&ruined, 3), 0);
        assert_eq!(
            ruined.development_institution_gain(3),
            w.development_institution_gain(3)
        );
        // The same affordable embrace is available a month earlier without devastation.
        for (damaged, expected) in [(true, false), (false, true)] {
            let mut rates = w.economy_rules().clone();
            if !damaged {
                rates
                    .devastation_permille
                    .remove(&ModifierKey::LocalInstitutionSpread);
            }
            let mut ai = w.clone().with_economy_rules(rates);
            Simulation::new(date).advance_days(&mut ai, 20, Some("ENG"));
            assert_eq!(ai.institutions().embraced("FRA", "press"), expected);
        }
        w.declare_war("ENG", "FRA", date).unwrap();
        let mut patron = w.clone();
        decision(&mut patron, "patronage", date);
        assert_eq!(growth(&patron, 3), 563);
        assert_eq!(growth(&patron, 2), 0);
        decision(&mut patron, "transfer", date);
        assert_eq!(patron.province(3).unwrap().owner.as_deref(), Some("ENG"));
        assert_eq!(growth(&patron, 3), 500);
        assert_eq!(growth(&w, 3), 375);
        let mut treaty = w.clone();
        treaty.make_peace("ENG", "FRA", &[], date).unwrap();
        assert_eq!(growth(&treaty, 3), 500);
    }

    #[test]
    fn relief_stacks_three_sources_only_on_the_damaged_city() {
        let (game, blocks) = press();
        let date = game.start_date();
        let initial = game.into_world();
        let mut relief = initial.clone();
        decision(&mut relief, "damage", date);
        relief.declare_war("ENG", "FRA", date).unwrap();
        let key = ModifierKey::LocalInstitutionSpread;
        let army = relief
            .armies()
            .values()
            .find(|a| a.country == "FRA")
            .unwrap()
            .id();
        let days = relief
            .quote_movement("FRA", army, 3, date)
            .unwrap()
            .days_remaining(date);
        relief.move_army("FRA", army, 3, date).unwrap();
        let mut clock = Simulation::new(date);
        clock.advance_days(&mut relief, days, None);
        let growth =
            |w: &World, id| w.institution_monthly_growth(id, "press", clock.clock().date());
        assert!(relief.province(3).unwrap().under_siege());
        assert_eq!(growth(&relief, 3), 125);
        use augustus_core::sync::{SeatFrame, SeatSyncTarget};
        for tag in ["FRA", "ENG"] {
            let (seat, _) = relief.extract_seat_baseline(
                SeatSyncTarget::Country(tag.into()),
                &[2; 7],
                SeatFrame {
                    date: clock.clock().date(),
                    humans: &["FRA", "ENG"],
                    events: &[],
                },
            );
            let units = seat
                .initial
                .extensions()
                .and_then(|e| e.devastation_units.get(&3))
                .copied();
            assert_eq!(units, (tag == "FRA").then_some(Some(Money::from(300))));
            if tag == "FRA" {
                let mut mirror = initial.clone();
                mirror
                    .apply_authoritative_baseline(&initial, &seat)
                    .unwrap();
                assert_eq!(growth(&mirror, 3), 125);
            }
        }
        let report = audit::report(&blocks, Some(&relief));
        let fields = report
            .iter()
            .flat_map(|b| b["fields"].as_array().unwrap())
            .filter(|f| f["raw_key"] == "local_institution_spread")
            .collect::<Vec<_>>();
        assert_eq!(fields.len(), 3);
        for f in fields {
            assert_eq!(f["status"], "已装配", "{f}");
            assert_eq!(f["sample"]["local_permille"], -875);
        }
        let actual = |mut branch: World| {
            let mut sim = clock.clone();
            let before = branch.institutions().progress(3, "press");
            sim.advance_days(&mut branch, 20 - days, None);
            branch.institutions().progress(3, "press") - before
        };
        assert_eq!(actual(relief.clone()), 125);
        for (source, expected) in [
            (ModifierSource::Occupied, 250),
            (ModifierSource::UnderSiege, 375),
            (ModifierSource::Devastation, 625),
        ] {
            let mut rules = relief.economy_rules().clone();
            match source {
                ModifierSource::Occupied => {
                    rules.occupied_modifiers.remove(&key);
                }
                ModifierSource::UnderSiege => rules.siege_institution_spread_permille = None,
                _ => {
                    rules.devastation_permille.remove(&key);
                }
            }
            let without = relief.clone().with_economy_rules(rules);
            assert_eq!(growth(&without, 3), expected);
            assert_eq!(growth(&without, 2), 0);
            assert_eq!(actual(without), expected);
        }
        clock.advance_days(&mut relief, augustus_core::OCCUPATION_PHASE_DAYS, None);
        assert_eq!(
            relief.province(3).unwrap().controller.as_deref(),
            Some("FRA")
        );
        assert_eq!(
            relief.institution_monthly_growth(3, "press", clock.clock().date()),
            500
        );
    }

    #[test]
    fn monthly_spread_reads_one_frontier_across_save_and_saturation() {
        let (game, _) = press();
        let date = game.start_date();
        let initial = game.into_world();
        let mut w = initial.clone();
        decision(&mut w, "damage", date);
        w.declare_war("ENG", "FRA", date).unwrap();
        let key = ModifierKey::LocalInstitutionSpread;

        let quote = |w: &World, now| w.quote_embrace_institution("FRA", "press", now);
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 20, None);
        assert_eq!(w.institutions().progress(3, "press"), 99375);
        // The opposite direction (2 → 3 → 4) catches interleaved reads and writes.
        assert_eq!(w.institutions().progress(1, "relay"), 0);
        assert_eq!(w.institutions().progress(3, "relay"), 100000);
        assert_eq!(w.institutions().progress(4, "relay"), 0);
        use augustus_core::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame};
        let bytes = SaveCodec::encode_json(&SaveEnvelope {
            rules_selection: w.rules_selection().clone(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            content_root: "eu4".into(),
            opening_date: date,
            debug_tainted: false,
            game: SavedGame::capture(&w, &sim, "FRA"),
        })
        .unwrap();
        let mut loaded = SaveCodec::decode_current_json(&bytes)
            .unwrap()
            .game
            .restore(&initial)
            .unwrap();
        for (days, progress, next) in [(31, 99750, 0), (31, 100000, 0), (28, 100000, 1000)] {
            sim.advance_days(&mut w, days, None);
            loaded
                .simulation
                .advance_days(&mut loaded.world, days, None);
            for state in [&w, &loaded.world] {
                assert_eq!(state.institutions().progress(3, "press"), progress);
                assert_eq!(state.institutions().progress(2, "press"), next);
                assert_eq!(
                    state.institutions().progress(4, "relay"),
                    u32::from(sim.clock().date().month()) * 1000
                );
                assert_eq!(quote(state, sim.clock().date()).is_ok(), progress == 100000);
            }
        }
        assert_eq!(
            w.institution_monthly_growth(3, "press", sim.clock().date()),
            0
        );
        let mut rules = w.economy_rules().clone();
        rules.devastation_permille.remove(&key);
        rules.occupied_modifiers.remove(&key);
        let without = w.clone().with_economy_rules(rules);
        assert_eq!(
            quote(&w, sim.clock().date()),
            quote(&without, sim.clock().date())
        );
    }
}

#[test]
fn institution_spread_follows_the_last_visible_province_block() {
    use ModifierKey::LocalInstitutionSpread as Spread;
    let (low, _low) = layer(
        "low",
        &[(
            "common/static_modifiers/z.txt",
            "
        occupied = { local_institution_spread = -0.1 }
        under_siege = { local_institution_spread = -0.2 }
        devastation = { local_institution_spread = -2 }",
        )],
    );
    let original = [-100, -200, -2000].map(Some);
    for (i, block) in ["occupied", "under_siege", "devastation"]
        .into_iter()
        .enumerate()
    {
        for (name, field, rate, reverse, replace) in [
            (
                "a",
                "local_institution_spread = 0.1256",
                Some(126),
                false,
                false,
            ),
            (
                "a",
                "local_institution_spread = 0.1256",
                Some(126),
                true,
                false,
            ),
            ("z", "local_institution_spread = 0", Some(0), false, false),
            ("a", "local_institution_spread = broken", None, false, false),
            ("a", "trade_goods_size_modifier = -1", None, false, false),
            (
                "a",
                "local_institution_spread = -0.0376",
                Some(-38),
                false,
                true,
            ),
        ] {
            let text = format!(
                "base_values = {{ global_manpower = 12 }} all_nations = {{ land_forcelimit = 6 }}
                development = {{ land_forcelimit = 0.1 }}
                {block} = {{ local_institution_spread = 1 }} {block} = {{ {field} }}"
            );
            let (mut high, _high) = layer("high", &[(&format!("{DIR}/{name}.txt"), &text)]);
            if replace {
                high.replace_paths.push(DIR.into());
            }
            let mut layers = [low.clone(), high];
            if reverse {
                layers.reverse();
            }
            let content = stack(&layers);
            let game = opening(&content).unwrap();
            let w = game.state();
            let r = w.economy_rules();
            let actual = [
                match r.occupied_modifiers.get(&Spread) {
                    Some(ModifierValue::Permille(n)) => Some(*n),
                    _ => None,
                },
                r.siege_institution_spread_permille,
                r.devastation_permille.get(&Spread).copied(),
            ];
            let mut expected = if replace || name == "z" {
                [None; 3]
            } else {
                original
            };
            if !reverse {
                expected[i] = rate;
            }
            assert_eq!(actual, expected, "{block} {name} {field}");
            let report = audit::report(&scan::scan(&content).unwrap(), Some(w));
            let effective = report
                .iter()
                .filter(|b| b["name"] == block)
                .flat_map(|b| b["fields"].as_array().unwrap())
                .filter(|f| f["raw_key"] == "local_institution_spread" && f["effective"] == true)
                .collect::<Vec<_>>();
            assert_eq!(effective.len(), usize::from(expected[i].is_some()));
            if let Some(field) = effective.first() {
                assert_eq!(
                    field["observed"],
                    serde_json::json!(expected[i].map(ModifierValue::Permille))
                );
            }
        }
    }
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_feudalism_uses_receiving_land_after_monthly_recovery() {
    use augustus_core::{Command, Simulation, World};
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mounted = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    // Keep the opening, institution definitions and static modifiers intact.
    let (extra, _tmp) = layer("press", &[("decisions/press.txt", "country_decisions = {
        damage_press = { effect = { 183 = { add_institution_embracement = { which = feudalism value = -100 } add_devastation = 25 } } }
    }")]);
    let content = ContentStack::from_layers([mounted.stack.layers(), &[extra]].concat());
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.into_world();
    let key = ModifierKey::LocalInstitutionSpread;
    let mut rates = w.economy_rules().clone();
    assert_eq!(
        rates.occupied_modifiers[&key],
        ModifierValue::Permille(-100)
    );
    assert_eq!(rates.siege_institution_spread_permille, Some(-100));
    assert_eq!(rates.devastation_permille.remove(&key), Some(-2000));
    let now = std::time::Instant::now();
    let incoming = |w: &World| {
        w.province_entries()
            .filter_map(|(&id, _)| {
                let amount = w.institution_monthly_growth(id, "feudalism", date);
                (amount > 0).then_some((id, amount))
            })
            .collect::<Vec<_>>()
    };
    let original = incoming(&w);
    assert!(!original.is_empty());
    eprintln!("incoming={} elapsed={:?}", original.len(), now.elapsed());
    assert_eq!(w.institutions().progress(183, "feudalism"), 100000);
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "damage_press".into(),
        },
        date,
    )
    .unwrap();
    let mut without = w.clone().with_economy_rules(rates);
    let growth = |w: &World| w.institution_monthly_growth(183, "feudalism", date);
    let detail = |w: &World| {
        w.province_modifier_breakdown(183, key)
            .unwrap()
            .permille_total
    };
    assert_eq!(detail(&w) - detail(&without), -500);
    assert!(growth(&w) > 0 && growth(&w) < growth(&without));
    eprintln!("Paris monthly={}/{}", growth(&w), growth(&without));
    let mut sim = Simulation::new(date);
    let mut other = sim.clone();
    sim.advance_days(&mut w, 20, None);
    other.advance_days(&mut without, 20, None);
    let actual = |w: &World| w.institutions().progress(183, "feudalism");
    eprintln!(
        "Paris actual={}/{} devastation={:?}",
        actual(&w),
        actual(&without),
        w.province_devastation(183)
    );
    assert!(actual(&w) > 0 && actual(&w) < actual(&without));
    assert_eq!(
        actual(&w),
        w.institution_monthly_growth(183, "feudalism", sim.clock().date())
    );
    for (id, _) in original {
        assert_eq!(
            w.institutions().progress(id, "feudalism"),
            without.institutions().progress(id, "feudalism")
        );
    }
}

#[test]
fn damaged_land_changes_development_and_supply() {
    use augustus_core::{Command, DevelopmentKind, World};
    let (rates, _dir) = layer(
        "land",
        &[
            (
                "common/static_modifiers/land.txt",
                "devastation = { local_development_cost = 0.4 supply_limit_modifier = -1 local_hostile_movement_speed = -0.6 local_friendly_movement_speed = -0.2 }",
            ),
            (
                "common/defines/land.lua",
                "NDefines.NMilitary.CONTROL_DEVASTATION_IMPACT = -60",
            ),
            (
                "decisions/land.txt",
                "country_decisions = {
         damage = { effect = { add_adm_power = 200 3 = { add_devastation = 50 } } }
         destroy = { effect = { 3 = { add_devastation = 100 } } }
         repair = { effect = { 3 = { add_devastation = -100 } } }
        }",
            ),
        ],
    );
    let content = stack(&[rates]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.into_world();
    let quote = |w: &World| {
        w.quote_develop_province("FRA", 3, DevelopmentKind::Tax)
            .unwrap()
    };
    let before = quote(&w);
    let limit = w.province_supply_limit(3).unwrap();
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: id.into(),
            },
            date,
        )
        .unwrap()
    };
    enact(&mut w, "damage");
    assert_eq!(quote(&w), before + 10);
    let half = w.province_supply_limit(3).unwrap();
    assert!(half < limit);
    let mut recovered = w.clone();
    augustus_core::Simulation::new(date).advance_days(&mut recovered, 20, None);
    assert_eq!(recovered.province_devastation(3), Some(Money::from(45)));
    assert_eq!(quote(&recovered), before + 9);
    for (key, rate) in [
        (ModifierKey::SupplyLimitModifier, -450),
        (ModifierKey::LocalFriendlyMovementSpeed, -90),
        (ModifierKey::LocalHostileMovementSpeed, -270),
    ] {
        assert_eq!(
            recovered
                .province_modifier_breakdown(3, key)
                .unwrap()
                .permille_total,
            rate
        );
    }
    let report = audit::report(&scan::scan(&content).unwrap(), Some(&w));
    let fields = report
        .iter()
        .find(|b| b["name"] == "devastation" && b["fields"].as_array().unwrap().len() == 4)
        .unwrap()["fields"]
        .as_array()
        .unwrap();
    for f in fields {
        assert_eq!(f["status"], "已装配", "{f}");
    }
    let mut paid = w.clone();
    let power = paid.country("FRA").unwrap().monarch_power.adm;
    paid.execute(
        Command::DevelopProvince {
            country: "FRA".into(),
            province: 3,
            kind: DevelopmentKind::Tax,
        },
        date,
    )
    .unwrap();
    assert_eq!(
        power - paid.country("FRA").unwrap().monarch_power.adm,
        quote(&w)
    );
    enact(&mut w, "destroy");
    assert_eq!(quote(&w), before + 20);
    assert!(w.province_supply_limit(3).unwrap() < half);
    enact(&mut w, "repair");
    assert_eq!(quote(&w), before);
    assert_eq!(w.province_supply_limit(3), Some(limit));
}

#[test]
fn local_land_fields_follow_whole_block_replacement_and_units() {
    use ModifierKey::*;
    let keys = [
        (
            "devastation",
            "local_development_cost",
            LocalDevelopmentCost,
        ),
        ("devastation", "supply_limit_modifier", SupplyLimitModifier),
        (
            "devastation",
            "local_friendly_movement_speed",
            LocalFriendlyMovementSpeed,
        ),
        (
            "devastation",
            "local_hostile_movement_speed",
            LocalHostileMovementSpeed,
        ),
        ("prosperity", "local_development_cost", LocalDevelopmentCost),
        ("prosperity", "local_autonomy", MonthlyAutonomyChange),
    ];
    let (low,_folder)=layer("marsh",&[("common/static_modifiers/z.txt",
      "devastation = { local_development_cost = 0.15 supply_limit_modifier = -0.35 local_friendly_movement_speed = 0.3 local_hostile_movement_speed = -0.7 }
       prosperity = { local_development_cost = -0.13 local_autonomy = -0.031 }")]);
    let base = [150, -350, 300, -700, -130, -31];
    for (i, (block, field, _)) in keys.iter().copied().enumerate() {
        for (path, text, reverse, replace) in [
            ("a", "-0.1236", false, false),
            ("a", "-0.1236", true, false),
            ("z", "0", false, false),
            ("a", "oops", false, true),
        ] {
            let script=format!("base_values = {{ global_manpower = 12 }} all_nations = {{ land_forcelimit = 6 }} development = {{ land_forcelimit = 0.1 }}
                {block} = {{ {field} = 1 }} {block} = {{ {field} = {text} }}");
            let (mut high, _mod_dir) = layer("harbour", &[(&format!("{DIR}/{path}.txt"), &script)]);
            if replace {
                high.replace_paths.push(DIR.into());
            }
            let mut layers = [low.clone(), high];
            if reverse {
                layers.reverse();
            }
            let game = opening(&stack(&layers)).unwrap();
            let rules = game.state().economy_rules();
            for (j, (other, _, key)) in keys.iter().copied().enumerate() {
                let observed = if other == "prosperity" {
                    rules.prosperity_modifiers.get(&key).copied()
                } else {
                    rules
                        .devastation_permille
                        .get(&key)
                        .copied()
                        .map(ModifierValue::Permille)
                };
                let expected = if reverse || (other != block && path != "z" && !replace) {
                    Some(if key == MonthlyAutonomyChange {
                        ModifierValue::Flat(Money::new(base[j], 3))
                    } else {
                        ModifierValue::Permille(base[j])
                    })
                } else if i == j && !replace {
                    Some(if key == MonthlyAutonomyChange {
                        ModifierValue::Flat(text.parse().unwrap())
                    } else {
                        ModifierValue::Permille(if text == "0" { 0 } else { -124 })
                    })
                } else {
                    None
                };
                assert_eq!(
                    observed, expected,
                    "{block}.{field} {path} {text} {reverse} {key:?}"
                );
            }
        }
    }
}

#[test]
fn prosperity_stacks_until_monthly_decline_without_goods_or_extra_ticks() {
    use ModifierKey::*;
    use augustus_core::{
        Command, DevelopmentKind, SavedGame, Simulation, World,
        sync::{SeatFrame, SeatSyncTarget},
    };
    let (mut land, _root) = layer(
        "Mandate of Heaven",
        &[
            ("map/area.txt", "delta = { 1 2 3 } coast = { 4 5 6 }"),
            (
                "common/static_modifiers/land.txt",
                "prosperity = { local_development_cost = -0.16 local_autonomy = -0.0519 } devastation = { local_development_cost = 0.4 }",
            ),
            (
                "common/defines/land.lua",
                "NDefines.NCountry.PROSPERITY_MONTHLY_DECLINE = -2",
            ),
            ("common/event_modifiers/land.txt","levee = { min_local_autonomy = 15 }"),
            (
                "decisions/land.txt",
                "country_decisions = {
          damage = { effect = { 3 = { add_devastation = 25 add_local_autonomy = 10 add_province_modifier = { name = levee duration = -1 } } } }
          transfer = { effect = { 3 = { cede_province = ENG } } }
        }",
            ),
        ],
    );
    land.kind = LayerKind::Dlc;
    let content = stack(&[land]);
    let game = opening(&content).unwrap();
    let start = game.start_date();
    let mut w = game.state().clone();
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: id.into(),
            },
            start,
        )
        .unwrap()
    };
    enact(&mut w, "damage");
    let sim = Simulation::new(start);
    let load = |progress: &str| {
        let mut save = serde_json::to_value(SavedGame::capture(&w, &sim, "FRA")).unwrap();
        save["land_conditions"]["states"]["FRA"]["delta"] = serde_json::json!(progress);
        serde_json::from_value::<SavedGame>(save)
            .unwrap()
            .restore(game.state())
            .unwrap()
    };
    let mut full = load("100");
    let mut partial = load("99.999");
    let quote = |w: &World| {
        w.quote_develop_province("FRA", 3, DevelopmentKind::Tax)
            .unwrap()
    };
    let detail = |w: &World| {
        w.province_modifier_breakdown(3, MonthlyAutonomyChange)
            .unwrap()
    };
    assert_eq!((quote(&partial.world), quote(&full.world)), (70, 62));
    assert_eq!(detail(&partial.world).flat_total, Money::ZERO);
    let mut catalog = full.world.script_catalog().clone();
    catalog.celestial_rules.enabled = false;
    let disabled = full.world.clone().with_script_catalog(catalog);
    assert_eq!(detail(&disabled).flat_total, Money::ZERO);
    assert_eq!(quote(&disabled), 70);
    let local = detail(&full.world);
    assert_eq!(
        (local.flat_total, local.permille_total),
        (Money::new(-519, 4), 0)
    );
    assert_eq!(local.entries[0].source, ModifierSource::Prosperity);
    let report = audit::report(&scan::scan(&content).unwrap(), Some(&full.world));
    for f in report.iter().find(|b| b["name"] == "prosperity").unwrap()["fields"]
        .as_array()
        .unwrap()
    {
        assert_eq!(f["status"], "已装配", "{f}");
    }
    let mut transferred = full.world.clone();
    enact(&mut transferred, "transfer");
    assert_eq!(detail(&transferred).flat_total, Money::ZERO);
    let frame = |date| SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let seat = |tag: &str| {
        full.world.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &full.world.visibility_for(Some(tag)),
            frame(start),
        )
    };
    let (base, mut cursor) = seat("FRA");
    let (foreign, _) = seat("ENG");
    assert!(foreign.initial.extensions().is_none_or(
        |e| !e.prosperous_goods.contains_key(&3) && !e.devastation_units.contains_key(&3)
    ));
    let mut mirror = game.state().clone();
    mirror
        .apply_authoritative_baseline(game.state(), &base)
        .unwrap();
    assert_eq!(detail(&mirror), local);
    assert_eq!(quote(&mirror), 62);
    full.world.take_change_log();
    for n in [20, 31] {
        for branch in [&mut full, &mut partial] {
            branch.simulation.advance_days(&mut branch.world, n, None);
        }
        let autonomy = |w: &World| w.province(3).unwrap().local_autonomy_milli;
        assert_eq!(autonomy(&partial.world) - autonomy(&full.world), 51);
        assert_eq!(
            full.world.province_effective_autonomy_milli(3),
            Some(15_000)
        );
        assert_eq!(full.world.province_effective_autonomy_milli(2), Some(0));
        assert_eq!(detail(&full.world).flat_total, Money::ZERO);
        assert_eq!(quote(&full.world), quote(&partial.world));
        let patch = full.world.extract_seat_delta(
            &mut cursor,
            frame(full.simulation.clock().date()),
            full.world.change_log(),
            None,
        );
        mirror
            .apply_authoritative_patch(game.state(), &patch)
            .unwrap();
        assert_eq!(detail(&mirror), detail(&full.world));
        full.world.take_change_log();
    }
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_land_conditions_change_quotes_and_march_times() {
    use augustus_core::{Command, DevelopmentKind, ModifierKey::*, SavedGame, Simulation, World};
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc066_mandate_of_heaven/dlc066.zip".into());
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let (extra, _tmp) = layer(
        "flood",
        &[(
            "decisions/flood.txt",
            "country_decisions = { flooded_fields = { potential = { tag = FRA } effect = { add_adm_power = 200 185 = { add_devastation = 100 } } } }",
        )],
    );
    let content = ContentStack::from_layers([rules.stack.layers(), &[extra]].concat());
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    let quote = |w: &World| {
        w.quote_develop_province("FRA", 185, DevelopmentKind::Tax)
            .unwrap()
    };
    let cost = quote(&w);
    let limit = w.province_supply_limit(185).unwrap();
    let army = w
        .armies()
        .iter()
        .find_map(|(&id, a)| {
            (a.country == "FRA"
                && a.province != 185
                && w.quote_movement("FRA", id, 185, date).is_ok())
            .then_some(id)
        })
        .unwrap();
    let route = |w: &World| {
        w.quote_movement("FRA", army, 185, date)
            .unwrap()
            .days_remaining(date)
    };
    let days = route(&w);
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "flooded_fields".into(),
        },
        date,
    )
    .unwrap();
    for (key, expected) in [
        (LocalDevelopmentCost, 200),
        (SupplyLimitModifier, -500),
        (LocalFriendlyMovementSpeed, -250),
        (LocalHostileMovementSpeed, -250),
    ] {
        let detail = w.province_modifier_breakdown(185, key).unwrap();
        assert_eq!(
            detail
                .entries
                .iter()
                .filter(|e| e.source == ModifierSource::Devastation)
                .map(|e| e.value)
                .collect::<Vec<_>>(),
            [ModifierValue::Permille(expected)]
        );
    }
    let damaged = quote(&w);
    let reduced = w.province_supply_limit(185).unwrap();
    let slower = route(&w);
    assert_eq!(damaged, cost + 10);
    assert!(reduced < limit);
    assert!(slower > days);
    let sim = Simulation::new(date);
    let mut save = serde_json::to_value(SavedGame::capture(&w, &sim, "FRA")).unwrap();
    save["land_conditions"]["states"]["FRA"][w.area_of(185).unwrap()] = serde_json::json!("100");
    let mut restored = serde_json::from_value::<SavedGame>(save)
        .unwrap()
        .restore(game.state())
        .unwrap()
        .world;
    assert_eq!(quote(&restored), damaged - 5);
    let autonomy = restored
        .province_modifier_breakdown(185, MonthlyAutonomyChange)
        .unwrap();
    assert!(
        autonomy
            .entries
            .iter()
            .any(|e| e.source == ModifierSource::Prosperity
                && e.value == ModifierValue::Flat(Money::new(-5, 2)))
    );
    let power = restored.country("FRA").unwrap().monarch_power.adm;
    restored
        .execute(
            Command::DevelopProvince {
                country: "FRA".into(),
                province: 185,
                kind: DevelopmentKind::Tax,
            },
            date,
        )
        .unwrap();
    let paid = power - restored.country("FRA").unwrap().monarch_power.adm;
    assert_eq!(paid, damaged - 5);
    println!(
        "FRA 185 tax {cost} -> {damaged} -> {paid} paid, supply {limit} -> {reduced}, army {army} days {days} -> {slower}"
    );
}

#[path = "static_coverage/readers.rs"]
mod readers;

#[path = "static_coverage/power_accounts.rs"]
mod power_accounts;

#[path = "static_coverage/climate.rs"]
mod climate;
#[path = "static_coverage/infrastructure.rs"]
mod infrastructure;
#[path = "static_coverage/local_rates.rs"]
mod local_rates;
#[path = "static_coverage/local_yields.rs"]
mod local_yields;
#[path = "static_coverage/war_costs.rs"]
mod war_costs;

#[path = "static_coverage/local_costs.rs"]
mod local_costs;
#[path = "static_coverage/officers.rs"]
mod officers;
#[path = "static_coverage/recruitment.rs"]
mod recruitment;
#[path = "static_coverage/settlement.rs"]
mod settlement;

#[path = "static_coverage/isolationism.rs"]
mod isolationism;
