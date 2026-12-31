// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{Money, SavedGame, Simulation};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn opening_supply_uses_coast_and_development_scripts_after_restore() {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let open = |stack: &ContentStack| {
        OpeningWorld::load_requested(stack, Some("1444.11.11"), None, None)
            .unwrap()
            .0
    };
    let baseline = open(&base);
    assert_eq!(baseline.state().province_supply_limit(5), Some(16));
    assert_eq!(baseline.state().declared_technology_supply(0), None);

    let overlay = tempfile::tempdir().unwrap();
    let map = include_str!("../../../../tests/fixtures/mini_eu4/map/default.map");
    for (path, contents) in [
        ("map/default.map", format!("{map}\nsea_starts = {{ 6 }}")),
        ("history/provinces/6 - Moss.txt", String::new()),
        (
            "common/static_modifiers/supply.txt",
            "coastal = { supply_limit_modifier = 0.67 }
             non_coastal = { supply_limit_modifier = -0.15 }
             development = { supply_limit_modifier = 0 }"
                .into(),
        ),
        (
            "common/technologies/mil.txt",
            "technology = {
                 year = 1444 land_morale = 3 enable = belt_foot enable = belt_horse
                 supply_limit = 0.37
             }"
            .into(),
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, contents).unwrap();
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "opening-supply".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let opening = open(&ContentStack::from_layers(layers));
    let check = |world: &augustus_core::World| {
        assert_eq!(world.port_sea(5), Some(6));
        assert_eq!(world.port_sea(4), None);
        assert_eq!(world.province_supply_limit(5), Some(22));
        assert_eq!(world.province_supply_limit(4), Some(14));
        assert_eq!(world.province_supply_limit(6), None);
        assert_eq!(world.declared_technology_supply(0), Some(Money::new(37, 2)));
    };
    let world = opening.state();
    check(world);
    let restored = SavedGame::capture(world, &Simulation::new(opening.start_date()), "FRA")
        .restore(world)
        .unwrap();
    check(&restored.world);
}
