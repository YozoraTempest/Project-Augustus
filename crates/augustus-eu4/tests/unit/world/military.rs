// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{ModifierKey, UnitKind};

#[test]
#[ignore = "requires EU4_GAME_DIR pointing to a local EU4 installation"]
fn real_opening_seeds_eligible_armies_fleets_and_dated_modifiers() {
    let root = std::env::var_os("EU4_GAME_DIR").expect("EU4_GAME_DIR");
    let stack = crate::content::ContentStack::single_base(root);
    let (early, _) = crate::world::OpeningWorld::load_requested_with_scripts(
        &stack,
        Some("1444.11.11"),
        None,
        None,
        false,
    )
    .unwrap();
    let world = early.state();
    let french_army = world
        .armies()
        .values()
        .find(|army| army.country == "FRA")
        .unwrap();
    assert!(french_army.composition(UnitKind::Infantry).0 > 0);
    assert!(french_army.composition(UnitKind::Cavalry).0 > 0);
    assert_eq!(french_army.composition(UnitKind::Artillery).0, 0);
    assert!(world.fleets().values().any(|fleet| fleet.country == "FRA"));
    assert!(!world.fleets().values().any(|fleet| fleet.country == "SWI"));
    assert!(world.fleets().values().all(|fleet| {
        world.port_sea(fleet.province).is_some()
            && world.province(fleet.province).unwrap().owner.as_deref()
                == Some(fleet.country.as_str())
    }));
    assert!(
        !world
            .script_state()
            .country_modifiers
            .get("TUR")
            .is_some_and(|entries| { entries.iter().any(|entry| entry.id == "tur_janissary") })
    );

    let (later, _) = crate::world::OpeningWorld::load_requested_with_scripts(
        &stack,
        Some("1446.1.1"),
        None,
        None,
        false,
    )
    .unwrap();
    assert!(
        later.state().script_state().country_modifiers["TUR"]
            .iter()
            .any(|entry| entry.id == "tur_janissary")
    );
    assert!(
        later
            .state()
            .country_modifier_breakdown("TUR", ModifierKey::Discipline)
            .unwrap()
            .permille_total
            >= 25
    );
}
