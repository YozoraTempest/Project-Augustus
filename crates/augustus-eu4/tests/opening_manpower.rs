// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{
    Command, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation, World,
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn opening_manpower_includes_late_capacity_and_preserves_history_on_restore() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, contents) in [
        (
            "common/defines/01_opening_manpower.lua",
            "NDefines.NCountry.ESTATE_PRIVILEGES_MAX_CONCURRENT = 2",
        ),
        (
            "common/estates/01_opening_manpower.txt",
            "estate_reedkeepers = {
                 trigger = { always = yes }
                 privileges = { reed_reserve reed_levy }
             }",
        ),
        (
            "common/estate_privileges/01_opening_manpower.txt",
            "reed_reserve = { benefits = { global_manpower = 4 } }
             reed_levy = { on_granted = { add_manpower = -2 add_manpower = 0.5 } }",
        ),
        (
            "decisions/01_opening_manpower.txt",
            "country_decisions = {
                 send_reed_guard = { effect = { add_manpower = -1 } }
             }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt
             1444.11.12 = { set_estate_privilege = reed_reserve }
             1444.11.13 = { set_estate_privilege = reed_levy }",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, contents).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "opening-manpower-test".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    let open = |date| {
        OpeningWorld::load_requested(&stack, Some(date), None, None)
            .unwrap()
            .0
    };
    let pool = |world: &World| {
        let summary = world.country_manpower("FRA").unwrap();
        (summary.available, summary.capacity)
    };

    let later = open("1444.11.13");
    let earlier = open("1444.11.12");
    let before = open("1444.11.11");
    let (before_available, before_capacity) = pool(before.state());
    // 基础 12,000 人加三个省份各 1,500 人。
    assert_eq!(before_capacity, 16_500);
    assert_eq!(before_available, before_capacity);
    let (available, capacity) = pool(earlier.state());
    assert_eq!(capacity, before_capacity + 4_000);
    assert_eq!(available, capacity);
    let after_levy = (capacity - 1_500, capacity);
    assert_eq!(pool(later.state()), after_levy);

    let opening_date = later.start_date();
    let simulation = Simulation::new(opening_date);
    let mut world = later.into_world();
    world
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "send_reed_guard".into(),
            },
            opening_date,
        )
        .unwrap();
    let saved_pool = (capacity - 2_500, capacity);
    assert_eq!(pool(&world), saved_pool);
    let bytes = SaveCodec::encode_json(&SaveEnvelope {
        rules_selection: world.rules_selection().clone(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "eu4".into(),
        debug_tainted: false,
        opening_date,
        game: SavedGame::capture(&world, &simulation, "FRA"),
    })
    .unwrap();
    let restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(open(&opening_date.to_string()).state())
        .unwrap();
    assert_eq!(pool(&restored.world), saved_pool);
}
