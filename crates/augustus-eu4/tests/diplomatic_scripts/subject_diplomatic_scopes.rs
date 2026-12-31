// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Command, CommandOutcome, GameDate};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

#[test]
fn scripted_subject_conversion_keeps_exact_type_and_supports_tributary_scopes() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/subject_types/charters.txt",
            "default = {}
             harbor_charter = { copy_from = default count = vassal takes_diplo_slot = no }",
        ),
        (
            "decisions/charters.txt",
            "country_decisions = {
                establish_charter = {
                    potential = { tag = FRA }
                    allow = { always = yes }
                    effect = {
                        create_vassal = ENG
                        create_subject = { who = ENG subject_type = harbor_charter }
                    }
                }
                convert_charter = {
                    potential = { tag = FRA }
                    allow = {
                        has_subject_of_type = harbor_charter
                        num_subjects_of_type_with_liberty_desire = {
                            type = harbor_charter liberty_desire = 0 value = 1
                        }
                        any_subject_country = {
                            tag = ENG
                            subject_type = harbor_charter
                            NOT = { is_subject_of_type = vassal }
                            is_subject_of_type_with_overlord = { who = PREV type = harbor_charter }
                        }
                    }
                    effect = { ENG = { change_subject_type = { subject_type = tributary_state } } }
                }
                release_tributary = {
                    potential = { tag = FRA }
                    allow = {
                        num_of_subjects = 1
                        NOT = { num_of_non_tributary_subjects = 1 }
                        overlord_of = ENG
                        any_subject_country = {
                            is_tributary = yes
                            is_subject = yes
                            overlord = { tag = FRA }
                        }
                    }
                    effect = { every_subject_country = { grant_independence = yes } }
                }
                establish_union = {
                    potential = { tag = FRA }
                    allow = { NOT = { num_of_subjects = 1 } }
                    effect = { create_union = ENG }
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
        id: "subject-script-test".into(),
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
    for (decision_id, expected_type, expected_tributary) in [
        ("establish_charter", Some("harbor_charter"), None),
        ("convert_charter", None, Some("FRA")),
        ("release_tributary", None, None),
        ("establish_union", Some("personal_union"), None),
    ] {
        assert_eq!(
            world
                .execute_with_events(
                    Command::EnactDecision {
                        country: "FRA".into(),
                        decision_id: decision_id.into(),
                    },
                    date,
                    None,
                )
                .unwrap(),
            CommandOutcome::Applied,
            "{decision_id}",
        );
        assert_eq!(
            world
                .diplomacy()
                .subject("ENG")
                .map(|tie| tie.script_type_id()),
            expected_type,
            "{decision_id}",
        );
        assert_eq!(
            world.diplomacy().tributary_overlord("ENG"),
            expected_tributary
        );
    }
}
