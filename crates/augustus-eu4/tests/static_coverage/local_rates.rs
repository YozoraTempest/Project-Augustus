// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{Command, SavedGame, Simulation};

#[test]
fn climate_changes_recalled_population_but_not_placement_units() {
    let map = format!(
        "{}\nclimate = \"weather.txt\"",
        include_str!("../../../../tests/fixtures/mini_eu4/map/default.map")
    );
    for (name, field, annual) in [
        ("arctic", "local_colonial_growth = -10", 15),
        ("tropical", "local_colonial_growth = -13", 12),
        ("arid", "local_colonial_growth = 11", 36),
        ("arctic", "local_colonial_growth = 0", 25),
        ("arctic", "", 25),
        ("arctic", "local_colonial_growth = -50", 0),
    ] {
        let (low, _a) = layer(
            "low",
            &[
                ("map/default.map", &map),
                ("map/weather.txt", &format!("{name} = {{ 2 }}")),
                (
                    "history/provinces/2 - Lark.txt",
                    "base_tax = 1 base_production = 1 base_manpower = 1",
                ),
                (
                    "common/static_modifiers/z.txt",
                    &format!(
                        "base_values = {{ colonists = 1 }} {name} = {{ local_colonial_growth = 100 }}"
                    ),
                ),
                (
                    "decisions/test.txt",
                    "country_decisions = { first = { potential = { always = yes } allow = { always = yes } effect = { 2 = { create_colony = 100 } } } }",
                ),
            ],
        );
        let (high, _b) = layer(
            "high",
            &[(
                "common/static_modifiers/a.txt",
                &format!("{name} = {{ {field} }}"),
            )],
        );
        let game = opening(&stack(&[low, high])).unwrap();
        let mut w = game.state().clone();
        let date = game.start_date();
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "first".into(),
            },
            date,
        )
        .unwrap();
        assert_eq!(w.colony_annual_growth(2), Some(annual), "{name} {field}");
        assert_eq!(w.placement_chance_bp(2), Some(0));
        let before = w.colonies().active_colonies[&2].population;
        let mut dispatched = w.clone();
        dispatched
            .execute(
                Command::SendColonist {
                    country: "FRA".into(),
                    province: 2,
                },
                date,
            )
            .unwrap();
        Simulation::new(date).advance_days(&mut dispatched, 3, None);
        assert_eq!(
            dispatched.placement_chance_bp(2),
            Some(if name == "arctic" { 800 } else { 900 })
        );
        let mut sim = Simulation::new(date);
        let mut resumed = SavedGame::capture(&w, &sim, "FRA")
            .restore(game.state())
            .unwrap();
        sim.advance_days(&mut w, 20, None);
        resumed
            .simulation
            .advance_days(&mut resumed.world, 20, None);
        for state in [&w, &resumed.world] {
            assert_eq!(
                state.colonies().active_colonies[&2].population,
                before + annual / 12
            );
        }
    }
}

#[test]
fn unrest_uses_remaining_fractional_years_and_disappears_on_removal() {
    for (key, rate) in [
        ("local_unrest = -0.125", -125),
        ("local_unrest = 0.5", 500),
        ("local_unrest = 0", 0),
        ("", 0),
    ] {
        let (rules, _d) = layer(
            "rates",
            &[
                (
                    "common/static_modifiers/rates.txt",
                    &format!(
                        "nationalism = {{ local_unrest = 5 }} nationalism = {{ {key} }} friendly_regiments = {{ }}"
                    ),
                ),
                (
                    "decisions/test.txt",
                    "country_decisions = { first = { effect = { 1 = { add_nationalism = 1 } } } undo = { effect = { 1 = { add_nationalism = -1 } } } ceiling = { effect = { 1 = { add_nationalism = 31 } } } }",
                ),
            ],
        );
        let content = stack(&[rules]);
        let game = opening(&content).unwrap();
        let mut w = game.state().clone();
        let date = game.start_date();
        let command = |id: &str| Command::EnactDecision {
            country: "FRA".into(),
            decision_id: id.into(),
        };
        let base = w.province_unrest(1, date).unwrap();
        w.execute(command("first"), date).unwrap();
        assert_eq!(w.province_unrest(1, date), Some(base + Money::new(rate, 3)));
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 20, None);
        let now = sim.clock().date();
        assert_eq!(w.separatism_milli(1), 917);
        let total = w.province_unrest(1, now).unwrap();
        if rate == 500 {
            let blocks = scan::scan(&content).unwrap();
            let detail = |state: &augustus_core::World, day| {
                audit::report_at(&blocks, Some(state), Some(day))
                    .into_iter()
                    .find(|b| b["name"] == "nationalism" && b["last_layer_block"] == true)
                    .unwrap()["fields"][0]["trace"]["sample"]
                    .clone()
            };
            assert_eq!(detail(&w, now)["unrest"], serde_json::json!(total));
            let mut natural = SavedGame::capture(&w, &sim, "FRA")
                .restore(game.state())
                .unwrap();
            natural
                .simulation
                .advance_days(&mut natural.world, 31, None);
            assert_eq!(natural.world.separatism_milli(1), 830);
            natural
                .simulation
                .advance_days(&mut natural.world, 304, None);
            assert_eq!(natural.world.separatism_milli(1), 0);
            assert!(detail(&natural.world, natural.simulation.clock().date()).is_null());
            let mut capped = w.clone();
            capped.execute(command("ceiling"), now).unwrap();
            assert_eq!(capped.separatism_milli(1), 30000);
            assert_eq!(
                capped.province_unrest(1, now).unwrap() - total,
                Money::new(145415, 4)
            );
        }
        w.execute(command("undo"), now).unwrap();
        assert_eq!(
            total - w.province_unrest(1, now).unwrap(),
            Money::new(rate * 917, 6)
        );
    }
}

#[test]
fn stationary_regiments_use_strength_and_capped_basis_once() {
    for (field, rate) in [
        ("local_unrest = -1", -1),
        ("local_unrest = -1 local_unrest = 2", 2),
        ("local_unrest = 0", 0),
        ("", 0),
    ] {
        let (extra, _d) = layer(
            "rates",
            &[
                (
                    "common/static_modifiers/a.txt",
                    &format!(
                        "friendly_regiments = {{ {field} }} in_golden_era = {{ max_revolutionary_zeal = -3.5 }}"
                    ),
                ),
                (
                    "common/defines/rates.lua",
                    "NDefines.NMilitary.MAX_REBEL_SUPPRESSION = 0.125",
                ),
            ],
        );
        let game = opening(&stack(&[extra])).unwrap();
        let date = game.start_date();
        let mut w = game.state().clone();
        assert_eq!(w.age_rules().golden_era_zeal_milli, Some(-3500));
        let (army_id, id) = w
            .armies()
            .iter()
            .find(|(_, a)| a.country == "FRA")
            .map(|(&i, a)| (i, a.province))
            .unwrap();
        let before = w.province_unrest(id, date).unwrap();
        w.execute(
            Command::MoveArmy {
                country: "FRA".into(),
                army_id,
                destination: if id == 1 { 2 } else { 1 },
            },
            date,
        )
        .unwrap();
        assert_eq!(
            before - w.province_unrest(id, date).unwrap(),
            Money::new(125 * rate, 3)
        );
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR"]
fn real_local_declarations_follow_the_installed_map() {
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
    let game = opening(&rules.stack).unwrap();
    let w = game.state();
    for name in ["arctic", "arid", "tropical"] {
        let (&id, _) = w
            .colony_rules()
            .sites
            .iter()
            .find(|(_, site)| site.climate.as_deref() == Some(name))
            .unwrap();
        let q = w
            .province_modifier_breakdown(id, ModifierKey::GlobalColonialGrowth)
            .unwrap();
        assert!(q.entries.iter().any(
            |e| matches!(&e.source,ModifierSource::Climate{id} if id==name)
                && e.value == ModifierValue::Flat(Money::from(-10))
        ));
    }
    assert_eq!(w.rebel_rules().unrest_per_year, Some(Money::new(5, 1)));
    assert_eq!(w.rebel_rules().unrest_per_suppression, Some(-Money::ONE));
    assert_eq!(w.age_rules().golden_era_zeal_milli, Some(10000));
}

#[test]
fn ai_uses_climate_to_break_ties_between_reachable_targets() {
    let map = format!(
        "{}\nclimate = \"weather.txt\"",
        include_str!("../../../../tests/fixtures/mini_eu4/map/default.map")
    );
    for (rate, target) in [(12, 1), (-12, 3)] {
        let land = "base_tax = 1 base_production = 1 base_manpower = 1 discovered_by = FRA";
        let (extra, _d) = layer(
            "priority",
            &[
                ("map/default.map", &map),
                (
                    "history/countries/FRA - Fen.txt",
                    "capital = 2 technology_group = belt",
                ),
                ("map/weather.txt", "arctic = { 1 }"),
                ("history/provinces/1 - Dawn.txt", land),
                ("history/provinces/3 - Gale.txt", land),
                (
                    "history/provinces/2 - Lark.txt",
                    "owner = FRA controller = FRA add_core = FRA base_tax = 120 base_production = 10 base_manpower = 2",
                ),
                (
                    "common/static_modifiers/a.txt",
                    &format!(
                        "base_values = {{ colonists = 1 global_tax_income = 120 }} arctic = {{ local_colonial_growth = {rate} }}"
                    ),
                ),
            ],
        );
        let game = opening(&stack(&[extra])).unwrap();
        let mut w = game.state().clone();
        let choices = w.colonial_targets("FRA");
        assert_eq!(choices.len(), 2, "{choices:?}");
        Simulation::new(game.start_date()).advance_days(&mut w, 20, Some("ENG"));
        assert_eq!(
            w.colonies().tasks("FRA").first().and_then(|x| x.target()),
            Some(target)
        );
    }
}
