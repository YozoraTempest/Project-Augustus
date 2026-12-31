// SPDX-License-Identifier: GPL-3.0-only

use crate::common;

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    Country, CountryMilitary, CourtPerson, Development, GameDate, InstitutionRules, LandConnection,
    Money, NavalRules, Province, ProvinceKind, REGIMENT_STRENGTH, ShipDefinition, ShipKind,
    UnitKind, World,
};

fn scenario(land_limit: u64, capital_controlled: bool) -> World {
    let mut rules = common::military_rules();
    rules.base_land_forcelimit = Money::from(land_limit);
    rules.base_naval_forcelimit = Money::from(25);
    rules.starting_army_size = Money::ONE;
    let mut configuration = CountryMilitary::from_shared(&rules.combat);
    configuration.artillery = Some(configuration.infantry.clone());
    let countries = [("AAA", 1), ("BBB", 7), ("CCC", 8)].map(|(tag, capital)| {
        let mut country = Country::new(tag);
        country.capital = Some(capital);
        country.dip_tech = Some(1);
        country.military = Some(configuration.clone());
        country.monarch = Some(CourtPerson {
            name: "Rowan".into(),
            adm: 2,
            dip: 4,
            mil: 6,
            dynasty: None,
            birth_date: None,
            female: false,
            culture: None,
            religion: None,
        });
        country
    });
    let mut provinces: BTreeMap<_, _> = [
        (1, "AAA", if capital_controlled { "AAA" } else { "BBB" }, 5),
        (2, "AAA", "AAA", 5),
        (3, "AAA", "AAA", 12),
        (4, "AAA", "AAA", 12),
        (5, "AAA", "AAA", 12),
        (6, "AAA", "AAA", 12),
        (7, "BBB", "BBB", 12),
        (8, "CCC", "BBB", 12),
    ]
    .into_iter()
    .map(|(id, owner, controller, terrain_supply)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(controller.into());
        province.terrain_supply = terrain_supply;
        province.development = Development {
            tax: Some(4),
            production: Some(2),
            manpower: Some(2),
        };
        (id, province)
    })
    .collect();
    provinces.insert(9, Province::new(ProvinceKind::Sea));
    provinces.insert(10, Province::new(ProvinceKind::Sea));
    let naval = NavalRules {
        ports: [(1, 9), (3, 9), (4, 9), (6, 10), (8, 9)].into(),
        inland_seas: BTreeSet::from([9]),
        ships: ShipKind::ALL
            .into_iter()
            .map(|kind| {
                let id = kind.id().to_owned();
                (
                    id.clone(),
                    ShipDefinition {
                        id,
                        kind,
                        dip_tech: 1,
                        cost: Money::ZERO,
                        days: 1,
                        sailors: 0,
                        speed: Money::ONE,
                        annual_maintenance: Money::ZERO,
                        hull: 10,
                        cannons: 1,
                        trade_power: Money::ZERO,
                    },
                )
            })
            .collect(),
        ..Default::default()
    };
    let edges = [(1, 2, 1), (2, 3, 20), (2, 4, 1), (4, 5, 1)]
        .map(|(from, to, distance)| LandConnection { from, to, distance });
    let date = GameDate::new(1444, 11, 11).unwrap();
    World::new(countries, provinces, 1..=10, [], rules, edges)
        .unwrap()
        .with_naval_rules(naval)
        .with_age_rules(common::age_rules(), date)
        .with_institution_rules(
            InstitutionRules {
                trade_centers: [(6, 3)].into(),
                ..Default::default()
            },
            date,
        )
}

#[test]
fn scenario_tradition_counts_owned_ports_and_truncates_before_history() {
    let mut world = scenario(20, false);
    let navy = BTreeMap::from([("AAA".into(), Money::new(-25, 2))]);
    let empty = BTreeMap::new();
    world.seed_military_experience(&empty, &navy, &empty, Money::ZERO);
    let tradition = world.traditions("AAA").unwrap();
    assert_eq!(tradition.army.balance_micro, 17_000_000);
    assert_eq!(tradition.navy.balance_micro, 12_750_000);
    assert_eq!(world.traditions("BBB").unwrap().navy.balance_micro, 0);

    let mut world = world.with_naval_rules(NavalRules {
        ports: [(1, 9)].into(),
        ..Default::default()
    });
    world.seed_military_experience(&empty, &navy, &empty, Money::ZERO);
    assert_eq!(
        world.traditions("AAA").unwrap().navy.balance_micro,
        6_150_000
    );
}

#[test]
fn scenario_armies_cover_a_detached_region_before_reusing_the_capital_region() {
    let mut world =
        scenario(23, true).with_province_regions([(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 2)]);
    world.spawn_scenario_armies(Money::ZERO, Money::ZERO, Money::ZERO, None);
    let forces: Vec<_> = world
        .armies()
        .values()
        .filter(|army| army.country == "AAA")
        .map(|army| (army.province, army.regiments.len()))
        .collect();
    assert_eq!(forces, [(1, 8), (6, 15)]);
}

#[test]
fn scenario_armies_add_controlled_stations_when_supply_requires_it() {
    let mut world = scenario(45, true);
    let mut repeated = scenario(45, true);
    for opening in [&mut world, &mut repeated] {
        opening.spawn_scenario_armies(Money::ZERO, Money::new(25, 2), Money::new(25, 2), None);
    }
    assert_eq!(world.armies(), repeated.armies());
    let armies: Vec<_> = world
        .armies()
        .values()
        .filter(|army| army.country == "AAA")
        .collect();
    assert_eq!(armies[0].province, 1);
    assert_eq!(
        armies
            .iter()
            .map(|army| army.province)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([1, 3, 4, 5])
    );
    assert!(armies.iter().all(|army| {
        army.regiments.len() <= world.province_supply_limit(army.province).unwrap() as usize
            && army
                .regiments
                .iter()
                .all(|regiment| regiment.strength == REGIMENT_STRENGTH)
    }));
    for (kind, total) in [
        (UnitKind::Infantry, 28),
        (UnitKind::Cavalry, 11),
        (UnitKind::Artillery, 6),
    ] {
        assert_eq!(
            armies
                .iter()
                .map(|army| army.composition(kind).0)
                .sum::<usize>(),
            total
        );
    }
    assert!(world.armies().values().all(|army| army.country != "CCC"));
}

#[test]
fn scenario_army_group_size_uses_preexisting_regiments_not_force_limit() {
    let mut empty = scenario(32, false);
    let mut active = scenario(32, false);
    active.spawn_starting_armies();
    for opening in [&mut empty, &mut active] {
        opening.spawn_scenario_armies(Money::ZERO, Money::ZERO, Money::ZERO, None);
    }
    let aaa_stations = |world: &World| {
        world
            .armies()
            .values()
            .filter(|army| army.country == "AAA")
            .map(|army| army.province)
            .collect::<Vec<_>>()
    };
    assert_eq!(aaa_stations(&empty), [3, 4, 5]);
    assert_eq!(aaa_stations(&active), [2, 3, 4]);
}

#[test]
fn scenario_fleets_keep_combat_and_light_groups_separate_in_one_safe_port() {
    let mut world = scenario(40, false);
    let mut repeated = scenario(40, false);
    for opening in [&mut world, &mut repeated] {
        opening.spawn_scenario_fleets(
            Money::new(9, 1),
            Money::new(5, 1),
            Money::new(4, 1),
            Some(Money::ONE),
        );
    }
    assert_eq!(world.fleets(), repeated.fleets());
    assert_eq!(world.trade_center_level(6), 3);
    assert_eq!(world.fleets().len(), 2);
    let mut fleets = world.fleets().values();
    let war = fleets.next().unwrap();
    let trade = fleets.next().unwrap();
    assert_eq!((war.country.as_str(), war.province), ("AAA", 4));
    assert_eq!((trade.country.as_str(), trade.province), ("AAA", 4));
    assert_eq!(war.ships.len(), 19);
    assert_eq!(
        war.ships.values().filter(|id| *id == "transport").count(),
        12
    );
    assert_eq!(war.ships.values().filter(|id| *id == "galley").count(), 7);
    assert_eq!(trade.ships.len(), 3);
    assert!(trade.ships.values().all(|id| id == "light"));
}
