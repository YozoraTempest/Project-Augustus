// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    CommandError, CommandOutcome, Province, ProvinceKind, SaveCodec, SaveEnvelope, SavedGame,
    Simulation,
    debug::tests::{date, world},
};

fn opening() -> World {
    opening_with_extra_countries(0)
}

fn opening_with_extra_countries(extra: u32) -> World {
    let world = world();
    let mut provinces = world.provinces().clone();
    for province in provinces.values_mut() {
        if let Some(owner) = &province.owner {
            province.cores.insert(owner.clone());
        }
    }
    provinces.insert(8, Province::new(ProvinceKind::Sea));
    provinces.insert(9, Province::new(ProvinceKind::Lake));
    provinces.insert(10, Province::new(ProvinceKind::Sea));
    let mut countries = world
        .country_entries()
        .map(|(_, c)| c.clone())
        .collect::<Vec<_>>();
    countries[0].dip_tech = Some(3);
    countries[1].dip_tech = Some(2);
    countries.extend((0..extra).map(|index| crate::Country::new(format!("T{index:02}"))));
    let ships = ShipKind::ALL
        .into_iter()
        .map(|kind| {
            (
                kind.id().to_owned(),
                ShipDefinition {
                    id: kind.id().to_owned(),
                    kind,
                    dip_tech: if kind == ShipKind::Heavy { 3 } else { 2 },
                    cost: Money::from(10),
                    days: 5,
                    sailors: 50,
                    speed: Money::from(4),
                    annual_maintenance: Money::from(12),
                },
            )
        })
        .collect();
    World::new(
        countries,
        provinces,
        1..=10,
        [],
        (*world.military_rules).clone(),
        [],
    )
    .unwrap()
    .with_naval_rules(NavalRules {
        ships,
        ports: BTreeMap::from([(1, 6), (2, 8), (4, 8), (5, 10)]),
        sea_edges: BTreeMap::from([
            (6, BTreeMap::from([(8, 64)])),
            (8, BTreeMap::from([(6, 64)])),
            (10, BTreeMap::new()),
        ]),
        sailors_per_development: 60,
        recovery_months: 120,
        min_monthly_sailors: 5,
        sailor_upkeep: Money::new(2, 2),
        ..NavalRules::default()
    })
}

fn build(country: &str, province: u32, kind: ShipKind) -> Command {
    Command::BuildShip {
        country: country.into(),
        province,
        kind,
    }
}
fn sail(fleet: u32, destination: u32) -> Command {
    Command::MoveFleet {
        country: "AAA".into(),
        fleet,
        destination,
    }
}
fn save(world: &World, simulation: &Simulation) -> SaveEnvelope {
    SaveEnvelope {
        schema_version: 4,
        module_id: "eu4".into(),
        content_root: "test".into(),
        opening_date: date(),
        debug_tainted: false,
        game: SavedGame::capture(world, simulation, "AAA"),
    }
}

#[test]
fn builds_four_classes_on_one_slipway_and_quotes_rejections() {
    let mut world = opening();
    let mut simulation = Simulation::new(date());
    let treasury = world.country("AAA").unwrap().finances.treasury();
    let (available, capacity) = world.sailors("AAA");
    assert_eq!(capacity, 1080);
    for (i, kind) in ShipKind::ALL.into_iter().enumerate() {
        let quote = world.quote_ship("AAA", 1, kind, date()).unwrap();
        assert_eq!(
            quote.task.started_on,
            date().checked_add_days(i as u32 * 5).unwrap()
        );
        world.execute(build("AAA", 1, kind), date()).unwrap();
    }
    assert_eq!(world.sailors("AAA"), (available - 200, capacity));
    assert_eq!(
        world.country("AAA").unwrap().finances.treasury(),
        treasury - Money::from(40)
    );
    assert_eq!(
        world.execute(build("AAA", 3, ShipKind::Light), date()),
        Err(E::Port.into())
    );
    assert_eq!(
        world.execute(build("AAA", 2, ShipKind::Light), date()),
        Err(E::Control.into())
    );
    assert_eq!(
        world.execute(build("BBB", 2, ShipKind::Heavy), date()),
        Err(E::Technology.into())
    );
    assert!(matches!(
        world.execute(build("BBB", 2, ShipKind::Light), date()),
        Err(CommandError::Naval(E::Funds { .. }))
    ));
    world.naval.sailors.insert("AAA".into(), 5);
    assert_eq!(
        world.execute(build("AAA", 1, ShipKind::Light), date()),
        Err(E::Sailors {
            cost: 50,
            available: 5
        }
        .into())
    );
    simulation.advance_days(&mut world, 20, None);
    assert!(world.armies().is_empty());
    assert!(world.ship_queue(1).is_empty());
    let kinds = world
        .fleets()
        .values()
        .flat_map(|fleet| fleet.ships.values())
        .map(|id| world.ship_definition(id).unwrap().kind)
        .collect::<BTreeSet<_>>();
    assert_eq!(kinds, ShipKind::ALL.into_iter().collect());
    assert_eq!(
        world
            .country_monthly_budget("AAA")
            .unwrap()
            .naval_maintenance,
        Money::from(4)
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .naval_maintenance,
        Money::from(3)
    );
    assert_eq!(world.sailors("AAA").0, 14);
}

#[test]
fn fleets_regroup_only_at_rest_and_a_queued_ship_and_voyage_round_trip() {
    let content = opening();
    let mut world = content.clone();
    let mut sim = Simulation::new(date());
    for kind in [ShipKind::Galley, ShipKind::Light] {
        world.execute(build("AAA", 1, kind), date()).unwrap();
    }
    sim.advance_days(&mut world, 10, None);
    let now = sim.clock().date();
    world
        .execute(
            Command::MergeFleets {
                country: "AAA".into(),
                fleet: 1,
                other: 2,
            },
            now,
        )
        .unwrap();
    let split = world
        .execute(
            Command::SplitFleet {
                country: "AAA".into(),
                fleet: 1,
                ships: vec![2],
            },
            now,
        )
        .unwrap();
    assert_eq!(split, CommandOutcome::FleetSplit { new_fleet_id: 3 });
    assert_eq!(
        world.fleets()[&3].ships,
        BTreeMap::from([(2, "light".into())])
    );
    for invalid in [2, 3, 9, 10] {
        assert_eq!(world.execute(sail(1, invalid), now), Err(E::Route.into()));
    }
    assert_eq!(world.naval_path("AAA", 1, 4).unwrap(), [6, 8, 4]);
    assert_eq!(world.naval_path("AAA", 4, 1).unwrap(), [8, 6, 1]);
    world.execute(sail(1, 4), now).unwrap();
    world
        .execute(build("AAA", 1, ShipKind::Heavy), now)
        .unwrap();
    world
        .execute(build("AAA", 1, ShipKind::Transport), now)
        .unwrap();
    assert_eq!(
        world.execute(
            Command::MergeFleets {
                country: "AAA".into(),
                fleet: 1,
                other: 3
            },
            now
        ),
        Err(E::Stationary.into())
    );
    sim.advance_days(&mut world, 3, None);
    let bytes = SaveCodec::encode_json(&save(&world, &sim)).unwrap();
    let restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    let (mut branch, mut branch_sim) = (restored.world, restored.simulation);
    for (world, sim) in [(&mut world, &mut sim), (&mut branch, &mut branch_sim)] {
        assert_eq!(world.fleets()[&1].province, 6);
        assert_eq!(world.fleets()[&1].movement.as_ref().unwrap().path, [8, 4]);
        assert_eq!(world.ship_queue(1).len(), 2);
        sim.advance_days(world, 18, None);
        assert_eq!(world.fleets()[&1].province, 4);
        assert!(world.ship_queue(1).is_empty());
        let now = sim.clock().date();
        world.execute(sail(1, 1), now).unwrap();
        sim.advance_days(world, 20, None);
        assert_eq!(world.fleets()[&1].province, 1);
    }
    assert_eq!(
        SaveCodec::encode_json(&save(&world, &sim)).unwrap(),
        SaveCodec::encode_json(&save(&branch, &branch_sim)).unwrap()
    );

    let mut old = serde_json::to_value(save(&content, &Simulation::new(date()))).unwrap();
    old["game"].as_object_mut().unwrap().remove("naval");
    let old = SaveCodec::decode_json(&serde_json::to_vec(&old).unwrap())
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    assert!(old.world.fleets().is_empty());
    assert_eq!(old.world.sailors("AAA"), (1080, 1080));
}

#[test]
fn ordinary_ai_builds_and_sails_and_sea_crews_consume_sailors() {
    let mut world = opening();
    world
        .countries
        .get_mut("BBB")
        .unwrap()
        .finances
        .refund(Money::from(50));
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut world, 21, Some("AAA"));
    assert_eq!(world.ship_queue(2).len(), 1);
    assert!(world.ship_queue(1).is_empty());
    let (_, capacity) = world.sailors("BBB");
    assert_eq!(world.sailors("BBB").0, capacity - 50);
    sim.advance_days(&mut world, 10, Some("AAA"));
    let fleet = world
        .fleets()
        .values()
        .find(|fleet| fleet.country == "BBB")
        .unwrap();
    assert_eq!(fleet.province, 8);
    sim.advance_days(&mut world, 31, Some("AAA"));
    assert_eq!(world.sailors("BBB").0, capacity - 50 + capacity / 120 - 1);
    assert!(
        world
            .country("BBB")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .naval_maintenance
            > Money::ZERO
    );
}

#[test]
fn naval_finance_and_ai_agree_between_serial_and_worker_pool() {
    use crate::compute::testing::{Mode, with_plan};
    let opening = opening_with_extra_countries(38);
    let run = |workers, mode| {
        with_plan(workers, mode, || {
            let mut world = opening.clone();
            world
                .countries
                .get_mut("BBB")
                .unwrap()
                .finances
                .refund(Money::from(50));
            let mut sim = Simulation::new(date());
            world
                .execute(build("AAA", 1, ShipKind::Heavy), date())
                .unwrap();
            sim.advance_days(&mut world, 65, Some("AAA"));
            assert_eq!(world.fleets()[&1].province, 1);
            assert!(
                world
                    .fleets()
                    .values()
                    .any(|fleet| fleet.country == "BBB" && fleet.province == 8)
            );
            SaveCodec::encode_json(&save(&world, &sim)).unwrap()
        })
    };
    assert_eq!(run(1, Mode::Serial), run(4, Mode::Candidate));
}
