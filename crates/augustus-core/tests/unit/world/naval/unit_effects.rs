// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{SpecialShip::*, revolution::guard::ShipEffects};

#[test]
fn combat_pairs_ship_numbers_and_keeps_morale_separate_from_durability() {
    let mut w = conflict(20);
    let model = w.naval_rules.ships.get_mut("light").unwrap();
    model.hull = 10;
    model.cannons = 10;
    let mut galley = model.clone();
    galley.kind = ShipKind::Galley;
    galley.id = "galley".into();
    w.naval_rules.ships.insert(galley.id.clone(), galley);
    w.naval.fleets.insert(20, fleet("AAA", 21));
    w.naval
        .fleets
        .get_mut(&10)
        .unwrap()
        .ships
        .insert(12, "light".into());
    w.naval.fleets.get_mut(&20).unwrap().ships =
        [(21, "galley".into()), (22, "galley".into())].into();
    w.naval
        .special_ships
        .extend([(11, VocIndiamen), (21, Geobukseon)]);
    w.guard_rules_mut().unit_effects.ships.extend([
        (
            VocIndiamen,
            ShipEffects {
                cannons: 330,
                ..Default::default()
            },
        ),
        (
            Geobukseon,
            ShipEffects {
                durability: 100,
                power: 100,
                ..Default::default()
            },
        ),
    ]);
    w.resolve_naval_combat(date());
    let losses = |id, ship| {
        let c = w.fleets()[&id].ship_condition(ship);
        (1000 - c.hull, 1000 - c.morale)
    };
    assert_eq!(losses(20, 22), (50, 120));
    assert_eq!(losses(20, 21), (61, 154));
    assert_eq!(losses(10, 11), (55, 130));
    assert_eq!(losses(10, 12), (50, 120));
}

#[test]
fn ship_trade_power_and_transport_follow_captured_light_ship() {
    let mut w = conflict(20);
    w.naval_rules.ships.get_mut("light").unwrap().trade_power = Money::from(5);
    w.guard_rules_mut().unit_effects.ships.insert(
        VocIndiamen,
        ShipEffects {
            trade_power: 200,
            transport: true,
            ..Default::default()
        },
    );
    let mut enemy = fleet("AAA", 21);
    enemy.condition.insert(
        21,
        ShipCondition {
            hull: 1,
            morale: 1000,
        },
    );
    w.naval.fleets.insert(20, enemy);
    w.naval.special_ships.insert(21, VocIndiamen);
    w.resolve_naval_combat_with_bonus(date(), |_| 1000);
    assert_eq!(w.transport_load(10).unwrap().capacity, 1);
    let power = |w: &World, id| w.protection_power(&w.fleets()[&id]);
    assert_eq!(power(&w, 10), Money::from(11));
    let other = w.split_fleet("BBB", 10, vec![21]).unwrap();
    assert_eq!(power(&w, 10), Money::from(5));
    assert_eq!(power(&w, other), Money::from(6));
    assert_eq!(w.transport_load(10).unwrap().capacity, 0);
    assert_eq!(w.transport_load(other).unwrap().capacity, 1);
    w.merge_fleets("BBB", 10, other).unwrap();
    w.guard_rules_mut().unit_effects.ships.remove(&VocIndiamen);
    assert_eq!(power(&w, 10), Money::from(10));
    assert_eq!(w.transport_load(10).unwrap().capacity, 0);
}

#[test]
fn heavy_ship_hull_power_and_morale_modify_only_their_own_strikes() {
    let mut w = conflict(20);
    let model = w.naval_rules.ships.get_mut("light").unwrap();
    model.kind = ShipKind::Heavy;
    model.cannons = 10;
    model.hull = 10;
    w.naval.fleets.insert(20, fleet("AAA", 21));
    w.naval
        .special_ships
        .extend([(11, Galleon), (21, ManOfWar)]);
    w.guard_rules_mut().unit_effects.ships.extend([
        (
            Galleon,
            ShipEffects {
                power: 100,
                hull: 100,
                ..Default::default()
            },
        ),
        (
            ManOfWar,
            ShipEffects {
                morale_damage: 150,
                ..Default::default()
            },
        ),
    ]);
    w.resolve_naval_combat(date());
    let a = w.fleets()[&10].ship_condition(11);
    let b = w.fleets()[&20].ship_condition(21);
    assert_eq!((a.hull, a.morale), (954, 871));
    assert_eq!((b.hull, b.morale), (945, 870));
}
