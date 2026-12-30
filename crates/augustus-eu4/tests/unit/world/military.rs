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

#[test]
#[ignore = "requires local EU4 1.37.5 with Domination"]
fn real_shogunate_reserves_a_samurai_and_recovers_the_slot() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    use augustus_core::{Command, Money, revolution::guard::RegimentClass};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc119_domination/dlc119.zip".into());
    let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let (opening, _) =
        crate::world::OpeningWorld::load_requested(&mounted.stack, Some("1444.11.11"), None, None)
            .unwrap();
    let date = opening.start_date();
    let mut world = opening.into_world();
    let class = RegimentClass::Samurai;
    assert_eq!(world.guard_rules().special_construction.len(), 5);
    let tag = world
        .country_tags()
        .find(|t| {
            world.has_reform(t, "shogunate") == Some(true)
                && world.owned_land_provinces(t).next().is_some()
        })
        .unwrap()
        .clone();
    let before = world.special_regiment_quota(&tag, class).unwrap();
    assert!(before.cap >= 10);
    let province = world.country(&tag).unwrap().capital.unwrap();
    if world.country(&tag).unwrap().finances.treasury() < Money::from(20) {
        world.take_loan(&tag, date).unwrap();
    }
    let quote = world
        .quote_regiment(&tag, province, UnitKind::Infantry, class, date)
        .unwrap();
    let cash = world.country(&tag).unwrap().finances.treasury();
    println!(
        "{tag} province={province} cap={} paid={} manpower={}",
        before.cap, quote.cost, quote.manpower
    );
    let cost = quote.cost;
    world
        .execute(
            Command::StartRecruitment {
                country: tag.clone(),
                province,
                kind: quote.kind,
                class,
                expected: Some(Box::new(quote)),
            },
            date,
        )
        .unwrap();
    assert_eq!(
        cash - world.country(&tag).unwrap().finances.treasury(),
        cost
    );
    assert_eq!(
        world.special_regiment_quota(&tag, class).unwrap().free() + 1,
        before.free()
    );
    let order_id = world.recruitment_queue(province).last().unwrap().id();
    world
        .execute(
            Command::CancelRecruitment {
                country: tag.clone(),
                province,
                order_id: order_id.into(),
                class,
            },
            date,
        )
        .unwrap();
    assert_eq!(world.special_regiment_quota(&tag, class).unwrap(), before);
    assert_eq!(cash, world.country(&tag).unwrap().finances.treasury());
}
