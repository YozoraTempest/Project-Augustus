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
                    hull: 10,
                    cannons: 10,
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

fn station_fleet(world: &mut World, id: u32, tag: &str, at: u32, kind: ShipKind) {
    world.naval.last_id = world.naval.last_id.max(id);
    world.naval.fleets.insert(
        id,
        Fleet {
            country: tag.into(),
            province: at,
            movement: None,
            ships: BTreeMap::from([(id, kind.id().to_owned())]),
            condition: BTreeMap::new(),
            retreating: false,
        },
    );
}

fn strait_front(world: &mut World) {
    world.land_routes = BTreeMap::from([
        (1, BTreeMap::from([(2, 20)])),
        (2, BTreeMap::from([(1, 20), (3, 20)])),
        (3, BTreeMap::from([(2, 20)])),
    ])
    .into();
    world.naval_rules.straits =
        BTreeMap::from([(2, BTreeMap::from([(3, 6)])), (3, BTreeMap::from([(2, 6)]))]);
    world.set_province_controller(2, "AAA");
    world.military.next_army_id = 2;
    world.military.armies.insert(
        1,
        crate::Army {
            id: 1,
            country: "AAA".into(),
            province: 1,
            regiments: vec![crate::Regiment::fresh(crate::UnitKind::Infantry, 1_000)],
            movement: None,
            battle_id: None,
            retreating: false,
            retreat_shattered: None,
            exiled: false,
            retreat_previous: None,
            retreat_return: None,
            general: None,
        },
    );
}

#[test]
fn strait_route_quote_and_crossing_follow_arrival_with_both_banks_exception() {
    let mut world = opening();
    world.force_war("AAA", "BBB", date()).unwrap();
    strait_front(&mut world);
    station_fleet(&mut world, 1, "BBB", 8, ShipKind::Light);
    let movement = world.quote_movement("AAA", 1, 3, date()).unwrap();
    world
        .execute(
            Command::MoveArmy {
                country: "AAA".into(),
                army_id: 1,
                destination: 3,
            },
            date(),
        )
        .unwrap();
    let mut simulation = Simulation::new(date());
    let first = movement.legs()[0].arrives_on;
    simulation.advance_days(&mut world, date().days_until(first) as u32, None);
    assert_eq!(world.armies()[&1].province, 2);
    let last = movement.arrives_on();
    simulation.advance_days(&mut world, first.days_until(last) as u32 - 1, None);
    let before_crossing = simulation.clock().date();
    world.naval.fleets.get_mut(&1).unwrap().province = 6;
    assert!(world.strait_blockaded("AAA", 2, 3));
    assert!(world.strait_blockaded("AAA", 3, 2));
    assert!(matches!(
        world.quote_movement("AAA", 1, 3, before_crossing),
        Err(crate::MovementError::StraitBlockade)
    ));
    assert!(
        !world.land_travel_batch("AAA", &[(2.into(), Money::ONE)], &BTreeSet::new(),)[0]
            .contains_key(&3)
    );
    simulation.advance_days(&mut world, 1, None);
    assert_eq!(world.armies()[&1].province, 2);
    assert!(world.armies()[&1].movement.is_none());

    world.set_province_controller(3, "AAA");
    assert!(!world.strait_blockaded("AAA", 2, 3));
    assert!(world.quote_movement("AAA", 1, 3, last).is_ok());
    assert!(
        world.land_travel_batch("AAA", &[(2.into(), Money::ONE)], &BTreeSet::new(),)[0]
            .contains_key(&3)
    );
    world.set_province_controller(3, "BBB");
    world
        .execute(
            Command::MoveFleet {
                country: "BBB".into(),
                fleet: 1,
                destination: 8,
            },
            last,
        )
        .unwrap();
    assert!(world.strait_blockaded("AAA", 2, 3));
    simulation.advance_days(&mut world, 16, None);
    assert_eq!(world.fleets()[&1].province, 8);
    assert!(!world.strait_blockaded("AAA", 2, 3));
    assert!(
        world
            .quote_movement("AAA", 1, 3, simulation.clock().date())
            .is_ok()
    );
}

#[test]
fn combat_uses_live_hostility_and_model_data_and_resumes_through_retreat() {
    let mut content = opening_with_extra_countries(1);
    content.naval_rules.inland_seas.insert(6);
    content.naval_rules.galley_inland_bonus = Money::ONE;
    let mut world = content.clone();
    station_fleet(&mut world, 1, "AAA", 6, ShipKind::Galley);
    station_fleet(&mut world, 2, "BBB", 6, ShipKind::Light);
    station_fleet(&mut world, 3, "T00", 6, ShipKind::Transport);
    world.diplomacy.add_alliance("AAA", "T00");
    world.advance_navy(date());
    assert!(!world.naval_battle_at(6));
    assert!(
        world
            .fleets()
            .values()
            .all(|fleet| fleet.condition.is_empty())
    );
    world.force_war("AAA", "BBB", date()).unwrap();
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut world, 1, None);
    assert!(world.naval_battle_at(6));
    assert_eq!(world.fleets()[&1].ship_condition(1).hull, 950);
    assert_eq!(world.fleets()[&2].ship_condition(2).hull, 900);
    assert!(world.fleets()[&3].condition.is_empty());
    assert_eq!(
        world.execute(sail(1, 1), sim.clock().date()),
        Err(E::Engaged.into())
    );

    let bytes = SaveCodec::encode_json(&save(&world, &sim)).unwrap();
    let mut legacy: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for fleet in legacy["game"]["naval"]["fleets"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        let fields = fleet.as_object_mut().unwrap();
        fields.remove("retreating");
        fields.remove("condition");
    }
    let old = SaveCodec::decode_json(&serde_json::to_vec(&legacy).unwrap())
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    assert!(
        old.world
            .fleets()
            .values()
            .all(|fleet| fleet.condition.is_empty() && !fleet.retreating)
    );
    let restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    let (mut branch, mut branch_sim) = (restored.world, restored.simulation);
    for (world, sim) in [(&mut world, &mut sim), (&mut branch, &mut branch_sim)] {
        sim.advance_days(world, 5, None);
        assert!(world.fleets()[&2].retreating);
        assert!(world.fleets()[&2].movement.is_some());
        assert!(!world.naval_battle_at(6));
        sim.advance_days(world, 18, None);
        assert_eq!(world.fleets()[&2].province, 2);
        assert!(!world.fleets()[&2].retreating);
    }
    assert_eq!(
        SaveCodec::encode_json(&save(&world, &sim)).unwrap(),
        SaveCodec::encode_json(&save(&branch, &branch_sim)).unwrap()
    );
}

#[test]
fn separate_peace_drops_only_the_participants_that_left() {
    let mut world = opening_with_extra_countries(1);
    world.transfer_debug_province(5, "T00", true, date());
    let other = world.force_war("BBB", "T00", date()).unwrap();
    let war_id = world.force_war("AAA", "BBB", date()).unwrap();
    world.war_state.add_participant(
        war_id,
        crate::WarSide::Defender,
        "T00".into(),
        crate::WarParticipant {
            role: crate::WarRole::Ally,
            joined_on: date(),
            overlord: None,
        },
    );
    for (id, tag) in [(1, "AAA"), (2, "BBB"), (3, "T00")] {
        station_fleet(&mut world, id, tag, 6, ShipKind::Light);
    }
    assert!(world.fleet_engaged(3));
    world
        .execute(
            Command::NegotiatePeace {
                war_id,
                proposer: "AAA".into(),
                target: "T00".into(),
                offer: false,
                provinces: vec![],
                ducats_loans: 0,
                annul_alliances: vec![],
                return_cores: vec![],
            },
            date(),
        )
        .unwrap();
    assert!(!world.at_war("AAA", "T00"));
    assert_eq!(world.war_between("BBB", "T00").unwrap().id(), other);
    assert!(world.fleet_engaged(3));
    world.advance_navy(date());
    assert_eq!(world.fleets()[&1].ship_condition(1).hull, 950);
    assert_eq!(world.fleets()[&2].ship_condition(2).hull, 900);
    assert_eq!(world.fleets()[&3].ship_condition(3).hull, 1000);
}

#[test]
fn ordinary_ai_sails_to_block_a_strait_but_avoids_an_enemy_fleet() {
    let mut world = opening();
    world.force_war("AAA", "BBB", date()).unwrap();
    strait_front(&mut world);
    station_fleet(&mut world, 1, "BBB", 2, ShipKind::Light);
    station_fleet(&mut world, 2, "AAA", 6, ShipKind::Light);
    world.direct_naval_ai(&["AAA"], date());
    assert_eq!(world.fleets()[&1].movement.as_ref().unwrap().path, [8]);
    world.naval.fleets.remove(&2);
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut world, 1, None);
    world.direct_naval_ai(&["AAA"], sim.clock().date());
    assert_eq!(world.fleets()[&1].movement.as_ref().unwrap().path, [6]);
    sim.advance_days(&mut world, 16, None);
    assert_eq!(world.fleets()[&1].province, 6);
    assert!(world.strait_blockaded("AAA", 2, 3));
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
fn historical_save_versions_resume_the_same_war_without_creating_fleets() {
    use crate::GameSpeed;
    use serde_json::json;

    let content = opening();
    let mut world = content.clone();
    world.force_war("AAA", "BBB", date()).unwrap();
    let mut simulation = Simulation::new(date());
    simulation.set_speed(GameSpeed::Two);
    let current = serde_json::to_value(save(&world, &simulation)).unwrap();
    let finish = |mut world: World, mut simulation: Simulation| {
        simulation.advance_days(&mut world, 45, Some("AAA"));
        SaveCodec::encode_json(&save(&world, &simulation)).unwrap()
    };
    let expected = finish(world, simulation);

    for version in 1..=4 {
        let mut input = current.clone();
        input["schema_version"] = json!(version);
        let game = input["game"].as_object_mut().unwrap();
        game.remove("naval");
        if version < 4 {
            game.get_mut("clock").unwrap()["speed"] = json!(1);
        }
        if version < 3 {
            game.remove("diplomacy");
            for war in game.get_mut("wars").unwrap()["active"]
                .as_object_mut()
                .unwrap()
                .values_mut()
            {
                let war = war.as_object_mut().unwrap();
                for field in [
                    "attackers",
                    "defenders",
                    "casus_belli",
                    "coalition_defense",
                    "battles",
                ] {
                    war.remove(field);
                }
            }
        }
        if version == 1 {
            game.get_mut("clock")
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove("opening_date");
        }
        let decoded = SaveCodec::decode_json(&serde_json::to_vec(&input).unwrap()).unwrap();
        assert_eq!(decoded.schema_version, 4);
        let restored = decoded.game.restore(&content).unwrap();
        assert!(restored.world.at_war("AAA", "BBB"), "v{version}");
        assert!(restored.world.fleets().is_empty(), "v{version}");
        assert_eq!(restored.simulation.clock().speed(), GameSpeed::Two);
        assert!(
            expected == finish(restored.world, restored.simulation),
            "v{version} continuation differs from the uninterrupted game"
        );
    }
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

fn transport_command(army: u32, fleet: u32, destination: Option<u32>) -> Command {
    if let Some(destination) = destination {
        Command::LandArmy {
            country: "AAA".into(),
            fleet,
            army,
            destination,
        }
    } else {
        Command::EmbarkArmy {
            country: "AAA".into(),
            fleet,
            army,
        }
    }
}

#[test]
fn transports_round_trip_with_one_location_and_can_attack_an_island() {
    let mut content = opening();
    strait_front(&mut content);
    content.set_province_controller(2, "BBB");
    content.transfer_debug_province(4, "BBB", true, date());
    content
        .naval_rules
        .landing_coasts
        .insert(4, BTreeSet::from([6, 8]));
    let mut world = content.clone();
    let mut sim = Simulation::new(date());
    station_fleet(&mut world, 1, "AAA", 1, ShipKind::Light);
    assert_eq!(
        world.quote_embark("AAA", 1, 1),
        Err(E::Capacity {
            required: 1,
            available: 0
        })
    );
    station_fleet(&mut world, 1, "AAA", 1, ShipKind::Transport);
    world.set_province_controller(1, "BBB");
    assert_eq!(world.quote_embark("AAA", 1, 1), Err(E::EmbarkPort));
    world.set_province_controller(1, "AAA");
    let mut enemy = world.armies()[&1].clone();
    enemy.id = 2;
    enemy.country = "BBB".into();
    enemy.province = 4;
    world.military.next_army_id = 3;
    world.military.armies.insert(2, enemy);
    world.fill_unset_morale();
    let before = world.country_monthly_budget("AAA").unwrap();
    world
        .execute(transport_command(1, 1, None), date())
        .unwrap();
    assert_eq!(world.country_monthly_budget("AAA").unwrap(), before);
    assert!(!world.armies().contains_key(&1));
    assert_eq!(world.quote_landing("AAA", 1, 1, 4), Err(E::Landing));
    world.execute(sail(1, 8), date()).unwrap();
    assert_eq!(world.quote_landing("AAA", 1, 1, 4), Err(E::TransportMoving));
    sim.advance_days(&mut world, 2, None);
    let stored = SaveCodec::encode_json(&save(&world, &sim)).unwrap();
    let restored = SaveCodec::decode_json(&stored)
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    let (mut loaded, mut loaded_sim) = (restored.world, restored.simulation);
    for (world, sim) in [(&mut world, &mut sim), (&mut loaded, &mut loaded_sim)] {
        sim.advance_days(world, 16, None);
        assert_eq!(world.fleets()[&1].province, 8);
        assert_eq!(world.embarked_armies(1).count(), 1);
        assert_eq!(world.quote_landing("AAA", 1, 1, 5), Err(E::Landing));
        assert_eq!(world.quote_landing("AAA", 1, 1, 4), Err(E::Landing));
        world.force_war("AAA", "BBB", sim.clock().date()).unwrap();
        world
            .execute(transport_command(1, 1, Some(4)), sim.clock().date())
            .unwrap();
        assert_eq!(world.armies()[&1].province, 4);
        assert!(world.armies()[&1].battle_id().is_some());
        assert_eq!(world.embarked_armies(1).count(), 0);
    }
    assert_eq!(
        SaveCodec::encode_json(&save(&world, &sim)).unwrap(),
        SaveCodec::encode_json(&save(&loaded, &loaded_sim)).unwrap()
    );

    let old_bytes = SaveCodec::encode_json(&save(&content, &Simulation::new(date()))).unwrap();
    let mut old: serde_json::Value = serde_json::from_slice(&old_bytes).unwrap();
    old["game"]["naval"]
        .as_object_mut()
        .unwrap()
        .remove("cargo");
    let legacy = SaveCodec::decode_json(&serde_json::to_vec(&old).unwrap())
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    assert!(legacy.world.transport_load(1).is_none());
    assert_eq!(legacy.world.armies()[&1].province, 1);
}

#[test]
fn transport_regroup_loss_and_port_capture_leave_cargo_in_the_carrier() {
    let mut world = opening();
    strait_front(&mut world);
    let mut second = world.armies()[&1].clone();
    second.id = 2;
    world.military.next_army_id = 3;
    world.military.armies.insert(2, second);
    station_fleet(&mut world, 1, "AAA", 1, ShipKind::Transport);
    station_fleet(&mut world, 2, "AAA", 1, ShipKind::Transport);
    world
        .execute(transport_command(1, 1, None), date())
        .unwrap();
    world
        .execute(transport_command(2, 2, None), date())
        .unwrap();
    world.merge_fleets("AAA", 1, 2).unwrap();
    assert_eq!(
        world
            .embarked_armies(1)
            .map(crate::Army::id)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(
        world.split_fleet("AAA", 1, vec![1]),
        Err(E::Capacity {
            required: 2,
            available: 1
        })
    );
    world.set_province_controller(1, "BBB");
    assert_eq!(world.quote_landing("AAA", 1, 1, 1), Err(E::Landing));
    world.execute(sail(1, 6), date()).unwrap();
    let tomorrow = date().checked_add_days(1).unwrap();
    world.advance_navy(tomorrow);
    assert_eq!(world.fleets()[&1].province, 6);

    world.force_war("AAA", "BBB", tomorrow).unwrap();
    station_fleet(&mut world, 3, "BBB", 6, ShipKind::Heavy);
    assert_eq!(world.quote_landing("AAA", 1, 1, 1), Err(E::Engaged));
    world.naval.fleets.get_mut(&1).unwrap().condition.insert(
        1,
        crate::ShipCondition {
            hull: 1,
            morale: 1000,
        },
    );
    world.advance_navy(tomorrow.checked_add_days(1).unwrap());
    assert_eq!(world.transport_load(1).unwrap().capacity, 1);
    assert_eq!(
        world
            .embarked_armies(1)
            .map(crate::Army::id)
            .collect::<Vec<_>>(),
        [1]
    );
    assert!(world.armies().is_empty());
    world.naval.fleets.get_mut(&1).unwrap().condition.insert(
        2,
        crate::ShipCondition {
            hull: 1,
            morale: 1000,
        },
    );
    world.advance_navy(tomorrow.checked_add_days(2).unwrap());
    assert!(world.transport_load(1).is_none());
    assert_eq!(world.embarked_armies(1).count(), 0);
    assert!(world.armies().is_empty());
}

#[test]
fn a_retreating_carrier_takes_its_cargo_to_a_safe_port() {
    let mut world = opening();
    strait_front(&mut world);
    station_fleet(&mut world, 1, "AAA", 1, ShipKind::Transport);
    world
        .execute(transport_command(1, 1, None), date())
        .unwrap();
    world.execute(sail(1, 8), date()).unwrap();
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut world, 17, None);
    station_fleet(&mut world, 2, "BBB", 8, ShipKind::Heavy);
    world.force_war("AAA", "BBB", sim.clock().date()).unwrap();
    world.naval.fleets.get_mut(&1).unwrap().condition.insert(
        1,
        crate::ShipCondition {
            hull: 1000,
            morale: 1,
        },
    );
    sim.advance_days(&mut world, 1, None);
    assert!(world.fleets()[&1].retreating);
    assert_eq!(world.quote_landing("AAA", 1, 1, 4), Err(E::Engaged));
    assert_eq!(world.embarked_armies(1).count(), 1);
    sim.advance_days(&mut world, 18, None);
    assert!(!world.fleets()[&1].retreating);
    assert_eq!(world.fleets()[&1].province, 4);
    assert!(world.armies().is_empty());
    world
        .execute(transport_command(1, 1, Some(4)), sim.clock().date())
        .unwrap();
    assert_eq!(world.armies()[&1].province, 4);
}

fn expedition_opening() -> World {
    let mut world = opening_with_extra_countries(38);
    strait_front(&mut world);
    world.transfer_debug_province(3, "AAA", true, date());
    world.transfer_debug_province(4, "BBB", true, date());
    world.transfer_debug_province(5, "AAA", true, date());
    world.set_province_controller(2, "BBB");
    world.naval_rules.ports.extend([(2, 10), (5, 6)]);
    world.naval_rules.straits.clear();
    world.land_routes =
        BTreeMap::from([(1, BTreeMap::from([(3, 8)])), (3, BTreeMap::from([(1, 8)]))]).into();
    world.military.armies.get_mut(&1).unwrap().province = 3;
    station_fleet(&mut world, 1, "AAA", 6, ShipKind::Transport);
    world.fill_unset_morale();
    world.force_war("AAA", "BBB", date()).unwrap();
    world
}

fn dispatch_island_expedition(mut world: World) -> (World, Simulation) {
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut world, 1, Some("BBB"));
    assert_eq!(world.naval.expeditions["AAA"].target, 4);
    assert_eq!(
        world.armies()[&1].movement.as_ref().unwrap().destination(),
        1
    );
    assert_eq!(world.fleets()[&1].movement.as_ref().unwrap().path, [1]);
    station_fleet(&mut world, 2, "BBB", 8, ShipKind::Heavy);
    sim.advance_days(&mut world, 12, Some("BBB"));
    assert_eq!(world.armies()[&1].province, 1);
    assert_eq!(world.fleets()[&1].province, 1);
    assert_eq!(world.embarked_armies(1).count(), 0);
    world
        .execute(
            Command::MoveFleet {
                country: "BBB".into(),
                fleet: 2,
                destination: 4,
            },
            sim.clock().date(),
        )
        .unwrap();
    sim.advance_days(&mut world, 3, Some("BBB"));
    assert!(!world.armies().contains_key(&1));
    assert_eq!(world.embarked_armies(1).count(), 1);
    assert_eq!(world.fleets()[&1].movement.as_ref().unwrap().path, [8]);
    (world, sim)
}

#[test]
fn ordinary_ai_waits_for_clear_seas_and_takes_the_island_after_reload() {
    use crate::compute::testing::{Mode, with_plan};
    let content = expedition_opening();
    let (world, sim) = with_plan(1, Mode::Serial, || {
        dispatch_island_expedition(content.clone())
    });
    let (parallel, parallel_sim) = with_plan(4, Mode::Candidate, || {
        dispatch_island_expedition(content.clone())
    });
    let bytes = SaveCodec::encode_json(&save(&world, &sim)).unwrap();
    assert_eq!(
        bytes,
        SaveCodec::encode_json(&save(&parallel, &parallel_sim)).unwrap()
    );
    let restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    assert_eq!(restored.world.naval.expeditions, world.naval.expeditions);
    let mut legacy: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    legacy["game"]["naval"]
        .as_object_mut()
        .unwrap()
        .remove("expeditions");
    let legacy = SaveCodec::decode_json(&serde_json::to_vec(&legacy).unwrap())
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    assert!(legacy.world.naval.expeditions.is_empty());
    assert_eq!(legacy.world.embarked_armies(1).count(), 1);

    let finish = |mut world: World, mut sim: Simulation, workers, mode| {
        with_plan(workers, mode, || {
            sim.advance_days(&mut world, 65, Some("BBB"));
            assert_eq!(world.armies()[&1].province, 4);
            assert_eq!(
                world.province(4).unwrap().controller.as_deref(),
                Some("AAA")
            );
            assert!(world.naval.expeditions.is_empty());
            assert_eq!(world.embarked_armies(1).count(), 0);
            SaveCodec::encode_json(&save(&world, &sim)).unwrap()
        })
    };
    assert_eq!(
        finish(world, sim, 1, Mode::Serial),
        finish(restored.world, restored.simulation, 4, Mode::Candidate)
    );
}

#[test]
fn lockstep_replays_a_loaded_expedition_from_the_checkpoint() {
    use crate::EventSink;
    use crate::compute::testing::{Mode, with_plan};
    use crate::lockstep::{Checkpoint, Control, Host, Seat};

    let content = expedition_opening();
    let (mut live, mut sim) = dispatch_island_expedition(content.clone());
    let seats = BTreeMap::from([(
        1,
        Seat {
            country: "BBB".into(),
            peer: Some(1),
        },
    )]);
    let mut host = Host::new(&mut live, 1, seats, true, 0).unwrap();
    let checkpoint = serde_json::to_vec(&host.checkpoint(&live, &sim).unwrap()).unwrap();
    let (mut restored, mut restored_sim, mut replica) =
        serde_json::from_slice::<Checkpoint>(&checkpoint)
            .unwrap()
            .restore(&content, 2)
            .unwrap();
    assert_eq!(restored.embarked_armies(1).count(), 1);
    assert_eq!(restored.naval.expeditions["AAA"].target, 4);

    for day in 0..65 {
        let controls = if day == 0 {
            vec![Control::Pause(false)]
        } else {
            Vec::new()
        };
        let (frame, outcome) = with_plan(1, Mode::Serial, || {
            host.seal(
                &mut live,
                &mut sim,
                controls,
                true,
                &mut EventSink::for_commit(),
            )
            .unwrap()
        });
        replica.insert(frame).unwrap();
        let replay = with_plan(4, Mode::Candidate, || {
            replica
                .apply_next(
                    &mut restored,
                    &mut restored_sim,
                    &mut EventSink::for_commit(),
                )
                .unwrap()
        });
        assert_eq!(replay, Some(outcome));
    }
    assert_eq!(
        restored.province(4).unwrap().controller.as_deref(),
        Some("AAA")
    );
    assert!(restored.naval.expeditions.is_empty());
    assert_eq!(
        SaveCodec::encode_json(&save(&live, &sim)).unwrap(),
        SaveCodec::encode_json(&save(&restored, &restored_sim)).unwrap()
    );
}

#[test]
fn ordinary_ai_reroutes_loaded_carrier_when_pickup_port_falls() {
    let mut world = expedition_opening();
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut world, 13, Some("BBB"));
    assert_eq!(world.embarked_armies(1).count(), 1);
    assert_eq!(world.fleets()[&1].province, 6);
    world.transfer_debug_province(1, "BBB", true, sim.clock().date());
    sim.advance_days(&mut world, 2, Some("BBB"));
    assert!(world.naval.expeditions["AAA"].returning);
    assert!(!world.armies().contains_key(&1));
    for _ in 0..38 {
        sim.advance_days(&mut world, 1, Some("BBB"));
        if world.armies().contains_key(&1) {
            break;
        }
    }
    assert_eq!(world.armies()[&1].province, 5);
    assert_eq!(world.embarked_armies(1).count(), 0);
    assert_eq!(
        world.province(4).unwrap().controller.as_deref(),
        Some("BBB")
    );
    assert!(world.naval.expeditions.is_empty());
}

#[test]
fn separate_peace_cancels_the_landing_without_ending_other_hostilities() {
    let mut world = expedition_opening();
    world.transfer_debug_province(5, "T00", true, date());
    world.transfer_debug_province(4, "T00", true, date());
    let war_id = world.war_between("AAA", "BBB").unwrap().id();
    world.war_state.add_participant(
        war_id,
        crate::WarSide::Defender,
        "T00".into(),
        crate::WarParticipant {
            role: crate::WarRole::Ally,
            joined_on: date(),
            overlord: None,
        },
    );
    let mut sim = Simulation::new(date());
    let humans = ["BBB", "T00"];
    for _ in 0..13 {
        assert!(sim.advance_sealed_day(&mut world, Some(&humans), None));
    }
    assert_eq!(world.embarked_armies(1).count(), 1);
    world
        .execute(
            Command::NegotiatePeace {
                war_id,
                proposer: "AAA".into(),
                target: "T00".into(),
                offer: false,
                provinces: vec![],
                ducats_loans: 0,
                annul_alliances: vec![],
                return_cores: vec![],
            },
            sim.clock().date(),
        )
        .unwrap();
    for _ in 0..37 {
        assert!(sim.advance_sealed_day(&mut world, Some(&humans), None));
    }
    assert!(world.at_war("AAA", "BBB"));
    assert!(!world.at_war("AAA", "T00"));
    assert_eq!(world.armies()[&1].province, 1);
    assert_eq!(
        world.province(4).unwrap().controller.as_deref(),
        Some("T00")
    );
    assert!(world.naval.expeditions.is_empty());
}

#[test]
fn intercepted_carrier_returns_surviving_cargo_after_transport_loss() {
    let mut world = expedition_opening();
    let army = world.military.armies.get_mut(&1).unwrap();
    army.regiments.push(army.regiments[0].clone());
    world.naval.last_id = 2;
    world
        .naval
        .fleets
        .get_mut(&1)
        .unwrap()
        .ships
        .insert(2, ShipKind::Transport.id().into());
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut world, 13, Some("BBB"));
    assert_eq!(world.transport_load(1).unwrap().loaded, 2);
    // The first transport is sunk and the demoralized survivor has to retreat.
    let carrier = world.naval.fleets.get_mut(&1).unwrap();
    carrier.condition.insert(
        1,
        crate::ShipCondition {
            hull: 1,
            morale: 1000,
        },
    );
    carrier.condition.insert(
        2,
        crate::ShipCondition {
            hull: 1000,
            morale: 0,
        },
    );
    station_fleet(&mut world, 3, "BBB", 6, ShipKind::Heavy);
    sim.advance_days(&mut world, 1, Some("BBB"));
    assert!(world.naval.expeditions["AAA"].returning);
    assert_eq!(world.transport_load(1).unwrap().capacity, 1);
    assert_eq!(world.transport_load(1).unwrap().loaded, 1);
    assert!(!world.armies().contains_key(&1));
    assert!(world.fleets()[&1].retreating);
    for _ in 0..18 {
        sim.advance_days(&mut world, 1, Some("BBB"));
        if world.armies().contains_key(&1) {
            break;
        }
    }
    assert_eq!(world.armies()[&1].province, 1);
    assert_eq!(world.armies()[&1].regiments.len(), 1);
    assert_eq!(
        world.province(4).unwrap().controller.as_deref(),
        Some("BBB")
    );
    assert!(world.naval.expeditions.is_empty());
}
