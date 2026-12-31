// SPDX-License-Identifier: GPL-3.0-only

use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::{CourtTitle, OpeningWorld},
};
use std::fs;

#[test]
fn opening_replays_reforms_and_regents_at_the_bookmark() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, input) in [
        (
            "common/governments/charters.txt",
            "monarchy = { reform_levels = { first = { reforms = { crown steward council } } } }",
        ),
        (
            "common/government_reforms/charters.txt",
            "crown = {} steward = {} council = {}",
        ),
        (
            "history/countries/FRA - Fen.txt",
            r#"
capital = 2
technology_group = belt
government = monarchy
add_government_reform = crown
monarch = { name = Alder adm = 1 dip = 2 mil = 3 culture = river religion = sun }
queen = { name = Rowan adm = 1 dip = 1 mil = 1 }
1444.11.10 = { monarch = { religion = moon } }
1444.11.14 = {
    remove_government_reform = steward
    add_government_reform = crown
    monarch = { name = Linden adm = 2 dip = 2 mil = 2 }
}
1444.11.13 = {
    if = {
        limit = { NOT = { has_dlc = "Marsh Charter" } }
        add_government_reform = council
        2 = { add_government_reform = crown }
    }
    monarch_consort = { name = Willow female = yes regent = yes adm = 5 dip = 4 mil = 3 }
    heir = { name = Tansy adm = 1 dip = 1 mil = 1 culture = forest religion = sun }
}
1444.11.13 = {
    if = {
        limit = { NOT = { has_dlc = "Marsh Charter" } }
        remove_government_reform = council
        if = {
            limit = { NOT = { has_dlc = "Reed Pact" } }
            add_government_reform = steward
        }
        if = { limit = { unsupported_gate = no } add_government_reform = crown }
        2 = { add_government_reform = crown }
    }
}
"#,
        ),
    ] {
        let path = overlay.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, input).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "opening-charters".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let no_dlc = ContentStack::from_layers(layers.clone());
    let dlc = tempfile::tempdir().unwrap();
    layers.insert(
        1,
        ContentLayer {
            id: "Marsh Charter".into(),
            kind: LayerKind::Dlc,
            source: MountSource::Directory(dlc.path().into()),
            replace_paths: vec![],
        },
    );
    let with_dlc = ContentStack::from_layers(layers);
    let open = |stack: &ContentStack, date| {
        OpeningWorld::load_requested(stack, Some(date), None, None)
            .unwrap()
            .0
    };
    let check = |opening: &OpeningWorld, reform, ruler, regent| {
        let world = opening.state();
        let country = world.country("FRA").unwrap();
        assert_eq!(
            world.government("FRA").unwrap().selected_reforms(),
            [reform]
        );
        assert_eq!(country.monarch.as_ref().unwrap().name, ruler);
        assert_eq!(
            opening
                .court_title_key("FRA", opening.start_date(), CourtTitle::Ruler)
                .filter(|title| matches!(*title, "regent" | "regent_female")),
            regent
        );
    };
    let before = open(&no_dlc, "1444.11.11");
    check(&before, "crown", "Alder", None);
    let alder = before
        .state()
        .country("FRA")
        .unwrap()
        .monarch
        .as_ref()
        .unwrap();
    assert_eq!(alder.culture.as_deref(), Some("river"));
    assert_eq!(alder.religion.as_deref(), Some("moon"));
    assert_eq!(
        before
            .state()
            .country("FRA")
            .unwrap()
            .consort
            .as_ref()
            .unwrap()
            .name,
        "Rowan"
    );
    let fallback = open(&no_dlc, "1444.11.13");
    check(&fallback, "steward", "Willow", Some("regent_female"));
    let country = fallback.state().country("FRA").unwrap();
    assert_eq!(country.monarch.as_ref().unwrap().adm, 5);
    let heir = country.heir.as_ref().unwrap();
    assert_eq!(heir.name, "Tansy");
    assert_eq!(heir.culture.as_deref(), Some("forest"));
    assert_eq!(heir.religion.as_deref(), Some("sun"));
    assert!(country.monarch.as_ref().unwrap().culture.is_none());
    assert!(country.consort.is_none());
    assert!(
        fallback
            .state()
            .government_history("FRA")
            .unwrap()
            .ever
            .contains("council")
    );
    check(
        &open(&with_dlc, "1444.11.13"),
        "crown",
        "Willow",
        Some("regent_female"),
    );
    check(&open(&no_dlc, "1444.11.14"), "crown", "Linden", None);
}
