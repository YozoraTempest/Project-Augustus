// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    ModifierKey::*,
    tradition::{Branch, MICRO_PER_POINT, TraditionSource},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

#[test]
fn naval_tradition_scales_the_loaded_trade_and_sailor_rates_once() {
    let overlay = tempfile::tempdir().unwrap();
    let dir = overlay.path().join("common/static_modifiers");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("tidal.txt"),
        "navy_tradition = {
             recover_navy_morale_speed = 0.12 blockade_efficiency = 0.88 trade_steering = 0.64 privateer_efficiency = 0.32
             sailors_recovery_speed = 0.16 naval_morale = 0 burghers_loyalty_modifier = 0.05 vaisyas_loyalty_modifier = 0.05
         }
         army_tradition = { land_morale = 0.12 nobles_loyalty_modifier = 0.05 maratha_loyalty_modifier = 0.05
            rajput_loyalty_modifier = 0.05 janissaries_loyalty_modifier = 0.05
            qizilbash_loyalty_modifier = 0.05 ghulams_loyalty_modifier = 0.05 }",
    )
    .unwrap();
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "tidal".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    for scripts in [true, false] {
        let (opening, _) = OpeningWorld::load_requested_with_scripts(
            &stack,
            Some("1444.11.11"),
            None,
            None,
            scripts,
        )
        .unwrap();
        let date = opening.start_date();
        let mut world = opening.into_world();
        let rates = |w: &augustus_core::World| {
            [
                RecoverNavyMoraleSpeed,
                BlockadeEfficiency,
                TradeSteering,
                PrivateerEfficiency,
                SailorsRecoverySpeed,
                NavalMoraleModifier,
                LandMoraleModifier,
            ]
            .map(|key| {
                w.country_modifier_breakdown("FRA", key)
                    .unwrap()
                    .permille_total
            })
        };
        let before = rates(&world);
        for branch in [Branch::Navy, Branch::Army] {
            world
                .change_tradition(
                    "FRA",
                    branch,
                    25 * MICRO_PER_POINT,
                    TraditionSource::Script,
                    date,
                )
                .unwrap();
        }
        for key in [
            NoblesLoyaltyModifier,
            MarathaLoyaltyModifier,
            RajputLoyaltyModifier,
            JanissariesLoyaltyModifier,
            QizilbashLoyaltyModifier,
            GhulamsLoyaltyModifier,
            BurghersLoyaltyModifier,
            VaisyasLoyaltyModifier,
        ] {
            let breakdown = world.country_modifier_breakdown("FRA", key).unwrap();
            assert_eq!(breakdown.permille_total, 12, "{key:?} scripts={scripts}");
            assert_eq!(
                breakdown
                    .entries
                    .iter()
                    .filter(|s| matches!(s.source, augustus_core::ModifierSource::Tradition { .. }))
                    .count(),
                1
            );
        }
        let after = rates(&world);
        let delta: [i64; 7] = std::array::from_fn(|i| after[i] - before[i]);
        assert_eq!(delta, [30, 220, 160, 80, 40, 0, 30], "scripts={scripts}");
    }
}
