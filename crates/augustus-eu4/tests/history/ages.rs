// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Simulation, World};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

#[test]
fn government_age_modifiers_change_only_when_the_next_age_begins() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, input) in [
        (
            "common/ages/harvest.txt",
            "spring = { start = 1400 } autumn = { start = 1445 }",
        ),
        (
            "common/defines/harvest.lua",
            "NDefines.NGame = { AGE_USHER_IN_TIME = 1 }",
        ),
        (
            "common/governments/harvest.txt",
            "monarchy = { reform_levels = { first = { reforms = { orchard } } } }",
        ),
        (
            "common/government_reforms/harvest.txt",
            "orchard = { government_abilities = { harvest } }",
        ),
        (
            "common/government_mechanics/harvest.txt",
            "harvest = { available = { always = yes } powers = { fruit = { max = 10 } } }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt government = monarchy add_government_reform = orchard",
        ),
        (
            "common/event_modifiers/harvest.txt",
            "bud = { monthly_fruit = 0.25 } yield_fruit = { monthly_fruit = 0.5 } late = {}",
        ),
        (
            "common/scripted_effects/harvest.txt",
            r#"plant = {
                if = {
                    limit = { has_government_mechanic = harvest current_age = spring }
                    add_country_modifier = { name = bud duration = -1 desc = season_end }
                }
                if = {
                    limit = { current_age = spring has_government_mechanic = harvest unknown_gate = yes }
                    add_country_modifier = { name = late duration = -1 }
                }
            }"#,
        ),
        (
            "common/on_actions/harvest.txt",
            r#"on_startup = { plant = yes }
            on_new_age = {
                if = {
                    limit = { OR = { has_country_modifier = bud has_country_modifier = yield_fruit } }
                    remove_country_modifier = bud
                    remove_country_modifier = yield_fruit
                }
                if = {
                    limit = { current_age = autumn has_government_mechanic = harvest }
                    add_country_modifier = { name = yield_fruit duration = -1 }
                }
            }"#,
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, input).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "harvest".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let mut opening = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.12.12"),
        None,
        None,
    )
    .unwrap()
    .0;
    let mut sim = Simulation::new(opening.start_date());
    let world = opening.state_mut();
    let check = |world: &World, date, expected: &str, income: i64| {
        let active = &world.script_state().country_modifiers;
        let modifiers = &active["FRA"];
        assert_eq!(modifiers.len(), 1);
        assert_eq!(modifiers[0].id, expected);
        assert_eq!(modifiers[0].expires_on, None);
        assert!(!modifiers[0].hidden);
        assert!(active.get("ENG").is_none_or(Vec::is_empty));
        let report = world
            .power_monthly_breakdown("FRA", "harvest", "fruit", date, None)
            .unwrap();
        assert_eq!(report.monthly_sources_micro, income);
    };
    check(world, sim.clock().date(), "bud", 250_000);
    sim.advance_days(world, 20, Some("FRA"));
    assert!(world.ages().transition_started_on.is_some());
    check(world, sim.clock().date(), "bud", 250_000);
    sim.advance_days(world, 31, Some("FRA"));
    check(world, sim.clock().date(), "yield_fruit", 500_000);
}
