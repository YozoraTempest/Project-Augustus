// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::GameDate;
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn content(files: &[(&str, &str)]) -> (ContentStack, tempfile::TempDir) {
    let overlay = tempfile::tempdir().unwrap();
    for (relative, text) in files {
        let path = overlay.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "agreements".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    (ContentStack::from_layers(layers), overlay)
}

fn opening(content: &ContentStack, date: &str) -> OpeningWorld {
    OpeningWorld::load_requested(content, Some(date), None, None)
        .unwrap()
        .0
}

#[test]
fn opening_agreements_use_date_bounds_direction_and_unique_partners() {
    let (content, _overlay) = content(&[(
        "history/diplomacy/agreements.txt",
        "
        royal_marriage = { first = FRA second = ENG start_date = 1444.11.11 end_date = 1444.11.12 }
        royal_marriage = { first = ENG second = FRA start_date = 1444.11.11 end_date = 1444.11.12 }
        alliance = { first = FRA second = ENG start_date = 1444.11.11 end_date = 1444.11.12 }
        guarantee = { first = FRA second = ENG start_date = 1444.11.11 }
        guarantee = { first = FRA second = ENG start_date = 1444.11.11 }
        guarantee = { first = ENG second = FRA start_date = 1444.11.13 }
        guarantee = { first = FRA second = AAA start_date = 1444.11.11 }
        ",
    )]);
    let first = opening(&content, "1444.11.11");
    let ties = first.state().diplomacy();
    assert!(ties.married("FRA", "ENG") && ties.married("ENG", "FRA"));
    assert!(ties.allied("ENG", "FRA"));
    assert!(ties.guarantees("FRA", "ENG"));
    assert!(!ties.guarantees("ENG", "FRA") && !ties.guarantees("FRA", "AAA"));
    assert_eq!(ties.used_relation_slots("FRA"), 1);
    assert_eq!(ties.used_relation_slots("ENG"), 1);
    let presentation = first.country_presentation("FRA").unwrap();
    assert_eq!(
        presentation
            .diplomacy
            .iter()
            .filter(|tie| tie.label == "royal_marriage")
            .count(),
        1
    );

    let end = opening(&content, "1444.11.12");
    let ties = end.state().diplomacy();
    assert!(!ties.married("FRA", "ENG") && !ties.allied("FRA", "ENG"));
    assert!(ties.guarantees("FRA", "ENG"));
    assert_eq!(ties.used_relation_slots("FRA"), 1);
    assert_eq!(ties.used_relation_slots("ENG"), 0);
}

#[test]
fn latest_subject_history_uses_the_government_at_the_bookmark() {
    let (content, _overlay) = content(&[
        (
            "common/governments/agreements.txt",
            "monarchy = { reform_levels = { first = { reforms = { shogunate daimyo indep_daimyo } } } }",
        ),
        (
            "common/government_reforms/agreements.txt",
            "shogunate = {} daimyo = {} indep_daimyo = {}",
        ),
        (
            "common/subject_types/agreements.txt",
            "vassal = { takes_diplo_slot = yes }
             daimyo_vassal = { copy_from = vassal takes_diplo_slot = no }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt
             government = monarchy add_government_reform = shogunate",
        ),
        (
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt
             government = monarchy add_government_reform = daimyo
             1444.11.12 = { remove_government_reform = daimyo add_government_reform = indep_daimyo }",
        ),
        (
            "history/diplomacy/a_current.txt",
            "vassal = { first = FRA second = ENG start_date = 1444.11.11 }",
        ),
        (
            "history/diplomacy/z_old.txt",
            "march = { first = FRA second = ENG start_date = 1444.1.1 }",
        ),
    ]);
    let first = opening(&content, "1444.11.11");
    let ties = first.state().diplomacy();
    let subject = ties.subject("ENG").unwrap();
    assert_eq!(subject.overlord, "FRA");
    assert_eq!(subject.script_type_id(), "daimyo_vassal");
    assert_eq!(subject.established_on, GameDate::new(1444, 11, 11));
    assert_eq!(ties.used_relation_slots("FRA"), 0);
    let later = opening(&content, "1444.11.12");
    let ties = later.state().diplomacy();
    assert_eq!(ties.subject("ENG").unwrap().script_type_id(), "vassal");
    assert_eq!(ties.used_relation_slots("FRA"), 1);
}
