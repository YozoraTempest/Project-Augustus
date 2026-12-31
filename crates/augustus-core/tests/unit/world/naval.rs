// SPDX-License-Identifier: GPL-3.0-only

use super::super::trade::test_fixtures::military_rules;
use super::{BTreeMap, World};
use crate::{Development, NavalRules};

#[test]
fn naval_route_replaces_longer_path_and_breaks_distance_ties_by_sea() {
    let rules = NavalRules {
        ports: [(10, 1)].into(),
        sea_edges: [
            (1, [(2, 1), (3, 1), (4, 9)].into()),
            (2, [(4, 2)].into()),
            (3, [(4, 2)].into()),
            (4, BTreeMap::new()),
        ]
        .into(),
        ..Default::default()
    };
    let world = World::new([], BTreeMap::new(), [], [], military_rules(), [])
        .unwrap()
        .with_naval_rules(rules);
    assert_eq!(world.naval_path("AAA", 10, 4).unwrap(), [1, 2, 4]);
}

fn distance_fixture() -> World {
    use crate::{Country, Fleet, Money, Province, ProvinceKind, ShipDefinition, ShipKind};

    let mut port = Province::new(ProvinceKind::Land);
    port.owner = Some("AAA".into());
    port.controller = port.owner.clone();
    port.cores.insert("AAA".into());
    port.development = Development {
        tax: Some(1),
        production: Some(1),
        manpower: Some(1),
    };
    let sea = || Province::new(ProvinceKind::Sea);
    let rules = NavalRules {
        ships: [(
            "ship".into(),
            ShipDefinition {
                id: "ship".into(),
                kind: ShipKind::Light,
                dip_tech: 0,
                cost: Money::ZERO,
                days: 1,
                sailors: 0,
                speed: Money::from(10),
                annual_maintenance: Money::ZERO,
                hull: 6,
                cannons: 5,
                trade_power: Money::ZERO,
            },
        )]
        .into(),
        ports: [(10, 1)].into(),
        port_distances: [(10, 51)].into(),
        sea_edges: [
            (1, [(2, 20)].into()),
            (2, [(1, 20), (3, 20)].into()),
            (3, [(2, 20)].into()),
        ]
        .into(),
        coastal_supply: Some([(1, vec![10]), (2, vec![])].into()),
        ..Default::default()
    };
    let mut world = World::new(
        [Country::new("AAA")],
        [(1, sea()), (2, sea()), (3, sea()), (10, port)].into(),
        [10],
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_naval_rules(rules);
    for (id, province) in [(1, 10), (2, 1), (3, 2), (4, 3)] {
        world.naval.fleets.insert(
            id,
            Fleet {
                flagships: Default::default(),
                mission: None,
                admiral: None,
                explorer: false,
                country: "AAA".into(),
                province,
                ships: [(id, "ship".into())].into(),
                movement: None,
                condition: BTreeMap::new(),
                retreating: false,
            },
        );
    }
    world
}

#[test]
fn regrouping_keeps_one_explorer_and_releases_the_displaced_admiral() {
    use crate::{GameDate, Leader, LeaderHistory, LeaderKind, NavalError};

    let mut world = distance_fixture().with_fleet_exploration_rules(Some(1), None);
    world.naval.last_id = 4;
    for fleet in world.naval.fleets.values_mut() {
        fleet.province = 10;
    }
    let officer = |name: &str, kind: LeaderKind| Leader {
        is_admiral: kind.is_naval(),
        personality: None,
        commissioned: None,
        country: "AAA".into(),
        fire: 1,
        shock: 1,
        maneuver: 1,
        siege: 0,
        history: Some(LeaderHistory {
            name: name.into(),
            kind,
            since: None,
            until: None,
            personality: None,
            court_role: None,
        }),
    };
    world.install_opening_leaders(
        vec![
            officer("Aster", LeaderKind::Explorer),
            officer("Beryl", LeaderKind::Explorer),
            officer("Cyra", LeaderKind::Admiral),
        ],
        GameDate::new(1450, 1, 1).unwrap(),
    );
    let explorer = world.fleets()[&1].admiral.unwrap();
    let admiral = world.fleets()[&3].admiral.unwrap();
    world.merge_fleets("AAA", 3, 1).unwrap();
    assert!(world.generals().contains_key(&admiral));
    assert!(!world.fleets().values().any(|f| f.admiral == Some(admiral)));
    let split = world.split_fleet("AAA", 3, vec![1]).unwrap();
    assert_eq!(world.fleets()[&3].admiral, Some(explorer));
    assert!(world.fleets()[&3].explorer);
    assert_eq!(world.fleets()[&split].admiral, None);
    assert!(!world.fleets()[&split].explorer);
    assert_eq!(
        world.merge_fleets("AAA", 3, 2),
        Err(NavalError::ExplorerAssigned)
    );
    assert_eq!(world.fleets()[&2].ships.len(), 1);
}

#[test]
fn voyage_can_only_be_cancelled_at_its_origin_before_progress() {
    use crate::{Command, CommandError, GameDate, NavalError};

    let mut world = distance_fixture();
    let date = GameDate::new(1450, 1, 1).unwrap();
    let next_day = date.checked_add_days(1).unwrap();
    let cancel = |country: &str, origin| Command::CancelFleetMovement {
        country: country.into(),
        fleet: 1,
        origin,
    };
    let sail = || Command::MoveFleet {
        country: "AAA".into(),
        fleet: 1,
        destination: 3,
    };
    world.execute(sail(), date).unwrap();
    let original = world.fleets()[&1].movement.clone().unwrap();
    assert!(matches!(
        world.execute(cancel("BBB", 10), date),
        Err(CommandError::Naval(NavalError::Fleet))
    ));
    world.execute(cancel("AAA", 1), date).unwrap();
    assert_eq!(world.fleets()[&1].movement.as_ref(), Some(&original));

    world.execute(cancel("AAA", 10), date).unwrap();
    assert_eq!(world.fleets()[&1].province, 10);
    assert!(world.fleets()[&1].movement.is_none());

    world.execute(sail(), date).unwrap();
    world.execute(cancel("AAA", 10), next_day).unwrap();
    assert_eq!(world.fleets()[&1].movement.as_ref(), Some(&original));
    world
        .execute(
            Command::MoveFleet {
                country: "AAA".into(),
                fleet: 1,
                destination: 2,
            },
            next_day,
        )
        .unwrap();
    let rerouted = world.fleets()[&1].movement.as_ref().unwrap();
    assert_eq!(rerouted.leg, original.leg);
    assert_eq!(rerouted.path, [1, 2]);
}

#[test]
fn voyage_uses_port_distance_and_distant_waters_damage_hulls() {
    use crate::GameDate;

    let mut world = distance_fixture();
    let date = GameDate::new(1450, 1, 1).unwrap();
    let sail = world.quote_voyage("AAA", 1, 3, date).unwrap();
    assert_eq!(sail.leg.completes_on, GameDate::new(1450, 1, 7).unwrap());
    world.recover_sailors();
    let hulls = || [1, 2, 3, 4].map(|id| world.fleets()[&id].ship_condition(id).hull);
    assert_eq!(hulls(), [1000, 1000, 990, 940]);
    world.recover_sailors();
    assert_eq!(world.fleets()[&4].ship_condition(4).hull, 860);
}

#[test]
fn port_capacity_keeps_fractional_sailors_until_local_rates_apply() {
    let rules = NavalRules {
        sailors_per_development: 1,
        ..Default::default()
    };
    let port = Development {
        tax: Some(2),
        production: Some(2),
        manpower: Some(1),
    };
    // 五点发展、半自治，未修正时每港提供两人，加成后可跨过三人线。
    assert_eq!(rules.port_sailor_capacity(port, 50_000, 0), 2);
    assert_eq!(rules.port_sailor_capacity(port, 50_000, 200), 3);
    assert_eq!(rules.port_sailor_capacity(port, 50_000, -1_500), 0);
    let large = NavalRules {
        sailors_per_development: u32::MAX,
        ..rules
    };
    let developed = Development {
        tax: Some(u32::MAX),
        ..port
    };
    assert_eq!(large.port_sailor_capacity(developed, 0, 100), u32::MAX);
}

#[test]
fn bankruptcy_stops_both_pools_until_expiry_without_repeating_the_shock() {
    use crate::{GameDate, ModifierKey as K, ModifierValue as V, Money};
    let mut w = distance_fixture();
    let mut economy = w.economy_rules().clone();
    economy
        .base_modifiers
        .insert(K::GlobalSailors, V::Flat(Money::from(1200)));
    economy.bankruptcy_modifiers = BTreeMap::from([
        (K::ManpowerRecoverySpeed, V::Permille(-1000)),
        (K::SailorsRecoverySpeed, V::Permille(-1000)),
        (K::InterestRate, V::Permille(50)),
    ]);
    w = w.with_economy_rules(economy);
    let date = GameDate::new(1444, 11, 11).unwrap();
    let rate = |w: &World| {
        w.country_modifier_breakdown("AAA", K::InterestRate)
            .unwrap()
            .permille_total
    };
    let stocks = |w: &World| {
        (
            w.country_manpower("AAA").unwrap().available,
            w.sailors("AAA").0,
        )
    };
    let regular = rate(&w);
    w.take_loan("AAA", date).unwrap();
    w.declare_bankruptcy("AAA", date).unwrap();
    let until = date.checked_add_months(60).unwrap();
    let country = w.countries.get_mut("AAA").unwrap();
    country.manpower.as_mut().unwrap().available = 0;
    country.monarch_power.adm = 12;
    country.stability = -2;
    let before = stocks(&w);
    w.expire_bankruptcies(GameDate::new(1449, 11, 10).unwrap());
    w.recover_monthly_manpower();
    w.recover_sailors();
    assert_eq!(stocks(&w), before);
    assert_eq!(rate(&w), regular + 50);
    assert_eq!(w.countries["AAA"].monarch_power.adm, 12);
    assert_eq!(w.countries["AAA"].stability, -2);
    w.expire_bankruptcies(until);
    assert_eq!(rate(&w), regular);
    w.recover_monthly_manpower();
    w.recover_sailors();
    let after = stocks(&w);
    assert!(after.0 > before.0 && after.1 > before.1);
    w.take_loan("AAA", until).unwrap();
    assert_eq!(
        i64::from(w.countries["AAA"].finances.loans()[0].annual_interest_permille),
        regular
    );
}

#[test]
fn caravel_speed_precedes_slowest_ship_selection_and_attrition_is_individual() {
    use crate::{GameDate, Money, SpecialShip::Caravel, revolution::guard::ShipEffects};
    let mut w = distance_fixture();
    w.naval.last_id = 5;
    w.naval.special_ships.insert(1, Caravel);
    w.guard_rules_mut().unit_effects.ships.insert(
        Caravel,
        ShipEffects {
            speed: Money::ONE,
            attrition: -250,
            ..Default::default()
        },
    );
    let date = GameDate::new(1450, 1, 1).unwrap();
    let arrival = |w: &World| w.quote_voyage("AAA", 1, 3, date).unwrap().leg.completes_on;
    assert_eq!(arrival(&w), date.checked_add_days(5).unwrap());
    w.naval
        .fleets
        .get_mut(&1)
        .unwrap()
        .ships
        .insert(5, "ship".into());
    assert_eq!(arrival(&w), date.checked_add_days(6).unwrap());
    w.naval.fleets.get_mut(&1).unwrap().province = 3;
    w.recover_sailors();
    assert_eq!(w.fleets()[&1].ship_condition(1).hull, 955);
    assert_eq!(w.fleets()[&1].ship_condition(5).hull, 940);
}

#[path = "naval/sea_rules.rs"]
mod sea_rules;
