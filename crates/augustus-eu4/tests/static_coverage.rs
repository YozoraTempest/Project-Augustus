// SPDX-License-Identifier: GPL-3.0-only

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
                "common/static_modifiers/z.txt",
                "army_tradition = { monthly_credit = 0.14 monthly_reserve = 0.1 }",
            ),
        ],
    );
    let (mut high, _high) = layer(
        "charter_patch",
        &[(
            "common/static_modifiers/a.txt",
            "base_values = { global_manpower = 12 } all_nations = { land_forcelimit = 6 } development = { land_forcelimit = 0.1 } army_tradition = { monthly_credit = 0.3 monthly_reserve = 0.1 } navy_tradition = { monthly_credit = -0.1 }",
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
        for b in [Branch::Army, Branch::Navy] {
            w.change_tradition("FRA", b, 50_000_000, TraditionSource::Script, date)
                .unwrap();
        }
        let delta = if replace { 100_000 } else { 20_000 };
        let before = preview(&w, "FRA").unwrap();
        assert_eq!((before.monthly_micro, before.sources.len()), (delta, 2));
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
            let legacy = if key == ModifierKey::Missionaries {
                base
            } else {
                7
            };
            assert_eq!(
                world.economy_rules().legacy_capacity_modifiers.get(&key),
                Some(&ModifierValue::Flat(Money::from(legacy)))
            );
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
            "all_nations = { land_forcelimit = 6 }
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
                assert_eq!(winners.len(), usize::from(rate.is_some()));
                if let Some(row) = winners.first() {
                    assert_eq!(row["status"], "已装配");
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
        ("common/static_modifiers/strain.txt", "base_values = { global_unrest = -10 war_exhaustion = -0.5 } war_exhaustion = { global_unrest = 4 }"),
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
        assert_eq!(Money::from(f.total_unrest_milli), total * Money::from(1000));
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
                "war_exhaustion = { global_unrest = 1.5 }",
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
        w.change_log()
            .domains
            .contains(D::MODIFIERS | D::SCRIPT | D::REBELS | D::PROVINCE_ECO)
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
                "occupied = { local_tax_modifier = -0.25 }",
            ),
            (
                "common/static_modifiers/shared.txt",
                "occupied = { local_tax_modifier = -0.75 }",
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
                        "occupied = {{ local_tax_modifier = 0.5 }} occupied = {{ {field} trade_goods_size_modifier = -1 }}"
                    ),
                ),
                (
                    "common/static_modifiers/shared.txt",
                    "base_values = { global_manpower = 12 global_tax_modifier = 0.25 } all_nations = { land_forcelimit = 6 global_tax_income = 12 } development = { land_forcelimit = 0.1 }",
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
            let production = w.province_monthly_production(3);
            w.declare_war("ENG", "FRA", date).unwrap();
            let tax =
                (Money::from(base) + Money::new(rate.unwrap_or_default() * 8, 3)).max(Money::ZERO);
            assert_eq!(w.province_annual_tax(3), Some(tax));
            assert_eq!(w.province_monthly_production(3), production);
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
            assert_eq!(winners.len(), usize::from(rate.is_some()));
            if let Some(row) = winners.first() {
                assert_eq!(row["scope"], "Province");
                assert_eq!(row["status"], "已装配");
                assert_eq!(row["sample"]["matching_entries"], 1);
            }
        }
    }
}
