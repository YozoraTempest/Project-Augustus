// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::GameDate;
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

#[test]
fn country_effects_follow_bookmark_scope_and_expiry() {
    let overlay = tempfile::tempdir().unwrap();
    for (relative, input) in [
        ("map/area.txt", "crossing = { 3 4 } far_shore = { 6 }"),
        ("map/region.txt", "backwater = { areas = { far_shore } }"),
        (
            "common/defines/01_history.lua",
            "NDefines.NDiplomacy.TRUCE_YEARS = 1",
        ),
        (
            "common/opinion_modifiers/01_history.txt",
            "reed_gift = { opinion = 23 }",
        ),
        (
            // Province 1 shares the wrapped map edge with 6.
            "history/provinces/1 - Dawn.txt",
            "owner = ENG controller = ENG add_core = ENG
             base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt add_truce_with = ENG
             1444.11.12 = {
                 5 = { add_claim = ROOT }
                 every_province = {
                     limit = { OR = { region = backwater province_id = 5 } }
                     ROOT = { discover_province = PREV }
                 }
                 crossing = { add_local_autonomy = 8 }
                 every_owned_province = {
                     limit = { area = crossing NOT = { has_dlc = Fictional } }
                     add_local_autonomy = 17
                 }
                 add_opinion = { who = ENG modifier = reed_gift months = 1 }
             }",
        ),
        (
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt
             1444.11.13 = { add_truce_with = FRA }",
        ),
    ] {
        let path = overlay.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, input).unwrap();
    }
    let mut layers = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .layers()
    .to_vec();
    layers.push(ContentLayer {
        id: "country_scope_history".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let content = ContentStack::from_layers(layers);
    let open = |date| {
        OpeningWorld::load_requested(&content, Some(date), None, None)
            .unwrap()
            .0
            .into_world()
    };
    let before = open("1444.11.11");
    let active = open("1444.11.13");
    assert!(!before.diplomacy().has_claim("FRA", 5));
    assert!(active.diplomacy().has_claim("FRA", 5));
    assert_eq!(&before.visibility_for(Some("FRA"))[5..=6], &[0, 0]);
    assert_eq!(&active.visibility_for(Some("FRA"))[5..=6], &[1, 1]);
    assert_eq!(active.province(3).unwrap().local_autonomy_milli, 25_000);
    assert_eq!(active.province(4).unwrap().local_autonomy_milli, 8_000);
    assert_eq!(
        active.opinion_milli("FRA", "ENG"),
        Some(before.opinion_milli("FRA", "ENG").unwrap() + 23_000)
    );
    assert_eq!(
        active.opinion_milli("ENG", "FRA"),
        before.opinion_milli("ENG", "FRA")
    );
    assert!(before.truce_between("FRA", "ENG").is_some());
    assert_eq!(active.truces_of("FRA").count(), 1);
    assert_eq!(
        active.truce_between("FRA", "ENG").unwrap().until(),
        GameDate::new(1445, 11, 13).unwrap()
    );
    let expired = open("1445.11.13");
    assert!(expired.truce_between("ENG", "FRA").is_none());
    assert_eq!(
        expired.opinion_milli("FRA", "ENG"),
        before.opinion_milli("FRA", "ENG")
    );

    fs::write(
        overlay.path().join("map/region.txt"),
        "backwater = { areas = { crossing } }",
    )
    .unwrap();
    let rebound = open("1444.11.13");
    assert_eq!(&rebound.visibility_for(Some("FRA"))[5..=6], &[1, 0]);
}
