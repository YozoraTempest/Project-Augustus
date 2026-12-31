// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::espionage::NetworkKey;
use augustus_eu4::{
    Error,
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

fn opening(patch: &str) -> Result<OpeningWorld, Error> {
    let overlay = tempfile::tempdir().unwrap();
    let dir = overlay.path().join("common/defines");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("spy.lua"), patch).unwrap();
    let mut layers = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .layers()
    .to_vec();
    layers.push(ContentLayer {
        id: "spy".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers))
}

#[test]
fn spy_overlay_changes_network_growth_and_converts_annual_discovery_to_monthly() {
    let world = opening(
        "NDefines.NDiplomacy.BUILD_SPY_NETWORK_SPEED = 0
         NDefines.NDiplomacy.BASE_SPY_DISCOVERY_CHANCE = 0.48",
    )
    .unwrap();
    let rate = world
        .state()
        .spy_rate_breakdown(&NetworkKey::new("FRA", "ENG"));
    assert_eq!(rate.growth_micro, 0);
    assert_eq!(rate.monthly_discovery_ppm, 40_000);
}

#[test]
fn reversed_spy_damage_bounds_reject_the_overlay_at_opening() {
    let result = opening(
        "NDefines.NDiplomacy.DETECTED_SPY_NETWORK_DAMAGE_MIN = 9
         NDefines.NDiplomacy.DETECTED_SPY_NETWORK_DAMAGE_MAX = 8",
    );
    assert!(matches!(
        result,
        Err(Error::InvalidData { path, message })
            if path.ends_with("spy.lua") && message.contains("DETECTED_SPY_NETWORK_DAMAGE_MAX")
    ));
}
