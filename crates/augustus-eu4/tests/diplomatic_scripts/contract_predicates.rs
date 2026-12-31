// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Command, CommandOutcome, GameDate, Money};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

#[test]
fn script_distinguishes_the_protected_country_from_the_guarantor() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "history/diplomacy/agreements.txt",
            "royal_marriage = { first = FRA second = ENG start_date = 1444.11.11 }
             guarantee = { first = FRA second = ENG start_date = 1444.11.11 }",
        ),
        (
            "decisions/drill.txt",
            "country_decisions = {
                start_drill = {
                    potential = { tag = FRA }
                    allow = {
                        marriage_with = ENG
                        num_of_royal_marriages = 1
                        NOT = { guaranteed_by = ENG }
                        ENG = { guaranteed_by = ROOT marriage_with = ROOT }
                    }
                    effect = {
                        add_army_tradition = 12.375
                        add_navy_tradition = 7.125
                        add_army_professionalism = 0.125
                    }
                }
                qualify_drill = {
                    potential = { tag = FRA }
                    allow = { army_tradition >= 12.375 navy_tradition >= 7.125 army_professionalism < 0.126 }
                    effect = { add_army_professionalism = -0.025 }
                }
                malformed_relation = {
                    potential = { tag = FRA }
                    allow = { NOT = { guaranteed_by = { who = ENG } } }
                    effect = { add_army_tradition = 10 }
                }
            }",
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
        id: "contract-predicates".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let (opening, _) = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap();
    let mut world = opening.into_world();
    let date = GameDate::new(1444, 11, 11).unwrap();
    for (decision_id, applied) in [
        ("start_drill", true),
        ("qualify_drill", true),
        ("malformed_relation", false),
    ] {
        let outcome = world.execute_with_events(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: decision_id.into(),
            },
            date,
            None,
        );
        if applied {
            assert_eq!(outcome.unwrap(), CommandOutcome::Applied, "{decision_id}");
        } else {
            assert!(outcome.is_err(), "{decision_id} unexpectedly allowed");
        }
    }
    let traditions = world.traditions("FRA").unwrap();
    assert_eq!(traditions.army.balance_micro, 12_375_000);
    assert_eq!(traditions.navy.balance_micro, 7_125_000);
    assert_eq!(world.army_professionalism("FRA"), Money::new(1, 1));
}
