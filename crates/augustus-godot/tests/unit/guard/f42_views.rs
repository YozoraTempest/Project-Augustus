// SPDX-License-Identifier: GPL-3.0-only

use super::*;
#[test]
fn both_land_entries_requote_the_last_guard_slot() {
    let mut opening = augustus_eu4::world::OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let day = opening.start_date();
    let world = opening.state_mut();
    let tag = "FRA";
    let kind = UnitKind::Infantry;
    world.take_loan(tag, day).unwrap();
    let rules = world.guard_rules_mut();
    rules.emperor = true;
    rules.max_ratio = augustus_core::Money::ONE;
    rules.allowed = vec![kind];
    rules.initial_strength = 1000;
    rules.recruitment = augustus_core::Money::TWO;
    let mut country = world.guard_country(tag);
    country.eligible = true;
    let limit = world.country_land_force_limit(tag).unwrap();
    country.fraction = augustus_core::Money::new(15, 1) / augustus_core::Money::from(limit);
    world.reconcile_guard_country(tag, country, day);
    let key = "infantry:revolutionary_guard";
    let id = world.owned_land_provinces(tag).next().unwrap();
    let offer = province_offer(world, tag, id, kind, day).unwrap();
    assert_eq!(macro_offer(world, tag, id, key, day).unwrap(), offer);
    assert_ne!(
        offer.cost,
        world.quote_recruitment(tag, id, kind, day).unwrap().cost
    );
    world.start_quoted_regiment(tag, &offer, day).unwrap();
    assert_eq!(
        macro_offer(world, tag, id, key, day),
        Err(RecruitmentError::GuardFull)
    );
    assert_eq!(
        province_offer(world, tag, id, kind, day),
        Err(RecruitmentError::GuardFull)
    );
    assert_eq!(
        macro_offer(world, tag, id, "infantry:regular", day).unwrap(),
        world.quote_recruitment(tag, id, kind, day).unwrap()
    );
    assert!(macro_offer(world, tag, id, "infantry:merc", day).is_err());
}
