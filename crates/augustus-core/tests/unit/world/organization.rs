// SPDX-License-Identifier: GPL-3.0-only

use crate::world::trade::test_fixtures::coast;
use crate::{Money, ShipKind};

#[test]
fn reorganization_preserves_army_origins_and_reserves_embarked_numbers() {
    let mut world = coast::maritime(coast::realm());
    world.military_rules.base_land_forcelimit = Money::from(4);
    world.military_rules.base_naval_forcelimit = Money::ONE;
    world.military_rules.starting_army_size = Money::ONE;
    world.naval_rules.ships.get_mut("heavy").unwrap().kind = ShipKind::Transport;
    world.spawn_starting_armies();
    world.spawn_scenario_fleets(Money::ONE, Money::ONE, Money::ZERO, None);
    let first = |tag: &str| {
        world
            .army_rows()
            .values()
            .find(|army| army.country == tag)
            .unwrap()
    };
    assert_eq!(first("BBB").country_number, 1);
    let original = first("AAA").id();
    let aboard = world.split_army("AAA", original, 1).unwrap();
    world.embark_army("AAA", 1, aboard).unwrap();
    let embarked = world.embarked_armies(1).next().unwrap();
    assert_eq!((embarked.country_number, embarked.home_province), (2, 1));

    world.military.armies.get_mut(&original).unwrap().province = 2;
    let (_, detached, _) = world.reorganize_army("AAA", original, 0, &[0]).unwrap();
    let source = &world.army_rows()[&original];
    assert_eq!((source.country_number, source.home_province), (1, 1));
    let new_army = &world.army_rows()[&detached];
    assert_eq!((new_army.country_number, new_army.home_province), (3, 2));

    world.merge_armies("AAA", detached, &[original]).unwrap();
    let replacement = world.split_army("AAA", detached, 1).unwrap();
    assert_eq!(world.army_rows()[&replacement].country_number, 1);
    assert_eq!(world.army_rows()[&detached].country_number, 3);
}
