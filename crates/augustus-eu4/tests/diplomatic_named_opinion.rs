// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{GameDate, OpinionModifier, OpinionModifierKind, Simulation, World};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn named<'a>(
    world: &'a World,
    observer: &str,
    target: &str,
    id: &str,
) -> Option<&'a OpinionModifier> {
    world.diplomacy().opinion_modifiers(observer, target).iter().find(|entry| {
        matches!(&entry.kind, OpinionModifierKind::Named { id: name, .. } if name == id)
    })
}

#[test]
fn diplomatic_effects_preserve_opinion_direction_and_clear_claims() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/opinion_modifiers/envoy.txt",
            "envoy_visit = { opinion = 18 years = 5 }
             envoy_warning = { opinion = -7 years = 2 }",
        ),
        (
            "common/new_diplomatic_actions/envoy.txt",
            r#"
            prepare_visit = {
                category = influence
                require_acceptance = no
                is_visible = { always = yes }
                is_allowed = { always = yes }
                on_accept = {
                    4 = { add_permanent_claim = ROOT }
                    5 = { add_claim = ROOT }
                }
            }
            visit = {
                category = influence
                require_acceptance = no
                is_visible = { always = yes }
                is_allowed = {
                    FROM = { NOT = { has_opinion_modifier = { who = ROOT modifier = envoy_visit } } }
                }
                on_accept = {
                    reverse_add_opinion = { who = FROM modifier = envoy_visit years = 1 }
                    add_opinion = { who = FROM modifier = envoy_warning }
                    add_opinion = { who = FROM amount = 2 }
                    force_create_marriage = FROM
                    4 = { remove_claim = ROOT }
                    5 = { remove_claim = ROOT }
                }
            }"#,
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "envoy-test".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    let (opening, _) = OpeningWorld::load_requested(&stack, Some("1453.5.29"), None, None).unwrap();
    let date = opening.start_date();
    let mut world = opening.into_world();
    world
        .resolve_scripted_action("FRA", "ENG", "prepare_visit", true, date, None, None)
        .unwrap();
    assert!(world.diplomacy().has_permanent_claim("FRA", 4));
    assert!(world.diplomacy().has_claim("FRA", 4));
    assert!(world.diplomacy().has_claim("FRA", 5));

    world
        .resolve_scripted_action("FRA", "ENG", "visit", true, date, None, None)
        .unwrap();
    assert!(!world.diplomacy().has_permanent_claim("FRA", 4));
    assert!(!world.diplomacy().has_claim("FRA", 4));
    assert!(!world.diplomacy().has_claim("FRA", 5));
    assert!(world.diplomacy().married("ENG", "FRA"));
    assert!(!world.diplomacy().allied("ENG", "FRA"));
    assert_eq!(
        named(&world, "ENG", "FRA", "envoy_visit")
            .unwrap()
            .value_milli,
        18_000
    );
    assert!(named(&world, "FRA", "ENG", "envoy_visit").is_none());
    assert_eq!(
        named(&world, "FRA", "ENG", "envoy_warning")
            .unwrap()
            .value_milli,
        -7_000
    );
    assert!(
        world
            .diplomacy()
            .opinion_modifiers("FRA", "ENG")
            .iter()
            .any(|entry| {
                entry.kind == OpinionModifierKind::ImprovedRelations && entry.value_milli == 2_000
            })
    );

    let expires = date.checked_add_months(12).unwrap();
    let prior = GameDate::new(expires.year(), expires.month(), expires.day() - 1).unwrap();
    assert_eq!(
        world
            .quote_scripted_action("FRA", "ENG", "visit", prior, None)
            .reason
            .as_deref(),
        Some(augustus_core::DiplomacyError::ScriptRequirements.error_code())
    );
    assert!(
        world
            .quote_scripted_action("FRA", "ENG", "visit", expires, None)
            .allowed
    );
    let mut sim = Simulation::new(prior);
    assert_eq!(sim.advance_days(&mut world, 1, None).days, 1);
    assert!(named(&world, "ENG", "FRA", "envoy_visit").is_none());
    assert!(named(&world, "FRA", "ENG", "envoy_warning").is_some());
}
