// SPDX-License-Identifier: GPL-3.0-only

mod common;

use augustus_core::*;

#[test]
fn ordinary_fleets_see_known_seas_and_only_equipped_explorers_chart_unknown_seas() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let officer = |kind: LeaderKind, until| Leader {
        is_admiral: kind.is_naval(),
        personality: None,
        commissioned: Some(date),
        country: "AAA".into(),
        fire: 1,
        shock: 1,
        maneuver: 1,
        siege: 0,
        history: Some(LeaderHistory {
            name: "Dana".into(),
            kind,
            since: Some(date),
            until,
            personality: None,
            court_role: None,
        }),
    };
    let lights = [ShipKind::Light; 3];
    let admiral = officer(LeaderKind::Admiral, None);
    let explorer = officer(LeaderKind::Explorer, None);
    let retiring = officer(LeaderKind::Explorer, date.checked_add_days(5));
    for (hire_explorer, leader, ships, days, expected) in [
        (false, None, lights, 1, 0),
        (false, Some(admiral), lights, 1, 0),
        (false, Some(explorer), lights, 3, 2),
        (false, Some(retiring), lights, 3, 0),
        (
            true,
            None,
            [ShipKind::Light, ShipKind::Galley, ShipKind::Transport],
            1,
            0,
        ),
        (
            true,
            None,
            [ShipKind::Light, ShipKind::Heavy, ShipKind::Heavy],
            3,
            2,
        ),
    ] {
        let mut country = Country::new("AAA");
        country.capital = Some(1);
        country.dip_tech = Some(1);
        country.monarch_power.dip = 100;
        let mut port = Province::new(ProvinceKind::Land);
        port.owner = Some("AAA".to_owned());
        port.controller = port.owner.clone();
        port.development.tax = Some(4);
        port.development.production = Some(4);
        port.development.manpower = Some(2);
        let rules = NavalRules {
            ports: [(1, 2)].into(),
            exploration_travel_time: Some(3),
            sea_edges: [
                (2, [(3, 1)].into()),
                (3, [(2, 1), (4, 1)].into()),
                (4, [(3, 1)].into()),
            ]
            .into(),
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
        let mut world = World::new(
            [country],
            [
                (1, port),
                (2, Province::new(ProvinceKind::Sea)),
                (3, Province::new(ProvinceKind::Sea)),
                (4, Province::new(ProvinceKind::Sea)),
            ]
            .into(),
            [1, 2, 3, 4],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_naval_rules(rules)
        .with_fleet_exploration_rules(Some(3), Some(17))
        .with_idea_rules(IdeaRules {
            national: [(
                "AAA".into(),
                NationalIdeaRules {
                    traditions: vec![IdeaEffect {
                        key: ModifierKey::MayExplore,
                        script_key: "may_explore".into(),
                        value: ModifierValue::Flat(Money::ONE),
                    }],
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        })
        .with_visibility_map(
            [(1, 2), (2, 3), (3, 4)],
            [("AAA".into(), vec![2, 3])].into(),
        )
        .with_age_rules(common::age_rules(), date);
        world.enable_lockstep_exploration();
        world.track_player_visibility(Some("AAA"));
        assert_eq!(&world.player_visibility()[3..], &[1, 0]);
        let mut sim = Simulation::new(date);
        for kind in ships {
            world
                .execute(
                    Command::BuildShip {
                        country: "AAA".into(),
                        province: 1,
                        kind,
                    },
                    date,
                )
                .unwrap();
        }
        sim.advance_days(&mut world, 3, None);
        let now = sim.clock().date();
        let fleets: Vec<_> = world.fleets().keys().copied().collect();
        let (&fleet, others) = fleets.split_first().unwrap();
        for &other in others {
            world
                .execute(
                    Command::MergeFleets {
                        country: "AAA".into(),
                        fleet,
                        other,
                    },
                    now,
                )
                .unwrap();
        }
        assert_eq!(world.fleets()[&fleet].ships.len(), 3);
        if let Some(leader) = leader {
            world.install_opening_leaders(vec![leader], now);
            assert!(matches!(
                world.quote_fleet_explorer("AAA", fleet),
                Err(CommandError::Naval(NavalError::ExplorerAssigned))
            ));
        }
        if hire_explorer {
            assert_eq!(world.quote_fleet_explorer("AAA", fleet).unwrap(), 17);
            world
                .execute(
                    Command::RecruitFleetExplorer {
                        country: "AAA".into(),
                        fleet,
                    },
                    now,
                )
                .unwrap();
            assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 83);
            let explorer = world.fleets()[&fleet].admiral.unwrap();
            assert_eq!(world.generals()[&explorer].kind(), LeaderKind::Explorer);
            assert_eq!(
                world.quote_dismiss_officer("AAA", explorer),
                Err(LeaderError::Assigned)
            );
        }
        world
            .execute(
                Command::MoveFleet {
                    country: "AAA".into(),
                    fleet,
                    destination: 3,
                },
                now,
            )
            .unwrap();
        sim.advance_days(&mut world, 1, None);
        let voyage = world.fleets()[&fleet].movement.as_ref().unwrap();
        assert_eq!(voyage.leg.progress(sim.clock().date()).total_days, days);
        sim.advance_days(&mut world, days, None);
        assert_eq!(world.fleets()[&fleet].province, 3);
        assert_eq!(&world.player_visibility()[3..], &[2, expected]);
        assert_eq!(&world.visibility_for(Some("AAA"))[3..], &[2, expected]);
        let mut fog = MultiSeatFog::default();
        let view = SeatViewKind::Country("AAA".into());
        assert!(fog.add_seat(&mut world, view.clone()));
        assert_eq!(&fog.seats()[&view].states[3..], &[2, expected]);
        world
            .execute(
                Command::MoveFleet {
                    country: "AAA".into(),
                    fleet,
                    destination: 1,
                },
                sim.clock().date(),
            )
            .unwrap();
        sim.advance_days(&mut world, 3, None);
        assert_eq!(world.fleets()[&fleet].province, 1);
        assert_eq!(
            &world.player_visibility()[3..],
            &[1, u8::from(expected > 0)]
        );
        if expected > 0 {
            let start = sim.clock().date();
            world
                .execute(
                    Command::MoveFleet {
                        country: "AAA".into(),
                        fleet,
                        destination: 3,
                    },
                    start,
                )
                .unwrap();
            sim.advance_days(&mut world, 2, None);
            assert_eq!(world.fleets()[&fleet].province, 3);
        }
    }
}

#[test]
fn special_ship_uses_one_slot_through_cancel_restore_and_delivery() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    country.dip_tech = Some(1);

    let mut port = Province::new(ProvinceKind::Land);
    port.owner = Some("AAA".into());
    port.controller = port.owner.clone();
    port.development = Development {
        tax: Some(4),
        production: Some(4),
        manpower: Some(2),
    };
    let mut world = World::new(
        [country],
        [(1, port), (2, Province::new(ProvinceKind::Sea))].into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), date)
    .with_naval_rules(NavalRules {
        coastal_supply: Some(Default::default()),
        ports: [(1, 2)].into(),
        sea_edges: [(2, Default::default())].into(),
        ships: [(
            "oars".into(),
            ShipDefinition {
                id: "oars".into(),
                kind: ShipKind::Galley,
                dip_tech: 1,
                cost: Money::from(12),
                days: 1,
                sailors: 0,
                speed: Money::ONE,
                annual_maintenance: Money::ZERO,
                hull: 10,
                cannons: 1,
                trade_power: Money::ZERO,
            },
        )]
        .into(),
        ..Default::default()
    })
    .with_economy_rules(EconomyRules {
        min_loan_size: Money::from(100),
        base_modifiers: [
            (ModifierKey::HasGeobukseon, ModifierValue::Flat(Money::ONE)),
            (
                ModifierKey::AmountOfGeobukseon,
                ModifierValue::Flat(Money::ONE),
            ),
        ]
        .into(),
        ..Default::default()
    });
    world.take_loan("AAA", date).unwrap();
    world.guard_rules_mut().special_construction.insert(
        "geobukseon".into(),
        augustus_core::revolution::guard::ConstructionTerms {
            cost: Money::ONE,
            personnel: Money::ONE,
            strength: Money::ONE,
            morale: Money::ONE,
        },
    );
    let class = SpecialShip::Geobukseon;
    let order = || Command::BuildSpecialShip {
        country: "AAA".into(),
        province: 1,
        class,
    };
    assert!(world.execute(order(), date).is_err());
    let mut catalog = world.script_catalog().clone();
    catalog.enabled_dlcs.insert("Domination".into());
    assert!(
        world
            .clone()
            .with_script_catalog(catalog.clone())
            .execute(order(), date)
            .is_err()
    );
    catalog.port_permits.insert(ModifierKey::LocalHasGeobukseon);
    world = world.with_script_catalog(catalog);
    let cash = |w: &World| w.country("AAA").unwrap().finances.treasury();
    use augustus_core::lockstep::{Checkpoint, Host, Proposal, Seat};
    let before = cash(&world);
    let content = world.clone();
    let mut sim = Simulation::new(date);
    let mut host = Host::new(
        &mut world,
        3,
        [(
            1,
            Seat {
                country: "AAA".into(),
                peer: Some(7),
            },
        )]
        .into(),
        false,
        8,
    )
    .unwrap();
    let proposal = |sequence, command| Proposal {
        generation: 3,
        seat: 1,
        sequence,
        command,
    };
    assert!(host.submit(8, proposal(1, order())).is_err());
    for n in 1..=2 {
        host.submit(7, proposal(n, order())).unwrap();
    }
    let mut sink = EventSink::for_commit();
    let (_, outcome) = host
        .seal(&mut world, &mut sim, vec![], false, &mut sink)
        .unwrap();
    assert!(outcome.receipts[0].result.is_ok());
    assert!(outcome.receipts[1].result.is_err());
    assert_eq!(world.ship_queue(1).len(), 1);
    let paid = cash(&world);
    assert!(paid < before);
    let encoded = serde_json::to_vec(&host.checkpoint(&world, &sim).unwrap()).unwrap();
    let check: Checkpoint = serde_json::from_slice(&encoded).unwrap();
    let (mut copy, mut copy_sim, mut replica) = check.restore(&content, 8).unwrap();
    let id = world.ship_queue(1)[0].id;
    assert_eq!(copy.special_ship_class(id), Some(class));
    assert_eq!(copy.special_ship_quota("AAA", class).unwrap().free(), 0);
    assert_eq!(cash(&copy), paid);
    let mut bad: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    bad["game"]["naval"]["special_ships"]["999"] = serde_json::json!("geobukseon");
    assert!(
        serde_json::from_value::<Checkpoint>(bad)
            .unwrap()
            .restore(&content, 8)
            .is_err()
    );
    host.submit(
        7,
        proposal(
            3,
            Command::CancelSpecialShip {
                country: "AAA".into(),
                province: 1,
                order_id: id,
            },
        ),
    )
    .unwrap();
    let (frame, outcome) = host
        .seal(&mut world, &mut sim, vec![], false, &mut sink)
        .unwrap();
    replica.insert(frame).unwrap();
    let replay = replica
        .apply_next(&mut copy, &mut copy_sim, &mut sink)
        .unwrap()
        .unwrap();
    assert_eq!(replay, outcome);
    assert_eq!(cash(&copy), before);
    assert!(copy.ship_queue(1).is_empty());
    assert_eq!(cash(&world), before);
    assert_eq!(world.special_ship_class(id), None);
    world.execute(order(), date).unwrap();
    let ship = world.ship_queue(1)[0].id;
    sim.advance_days(&mut world, 1, Some("AAA"));
    assert_eq!(world.special_ship_class(ship), Some(class));
    let q = world.special_ship_quota("AAA", class).unwrap();
    assert_eq!((q.serving, q.queued, q.free()), (1, 0, 0));
    assert!(world.execute(order(), sim.clock().date()).is_err());
    world
        .execute(
            Command::BuildShip {
                country: "AAA".into(),
                province: 1,
                kind: ShipKind::Galley,
            },
            sim.clock().date(),
        )
        .unwrap();
    let regular = world.ship_queue(1)[0].id;
    sim.advance_days(&mut world, 1, Some("AAA"));
    world
        .execute(
            Command::MergeFleets {
                country: "AAA".into(),
                fleet: regular,
                other: ship,
            },
            sim.clock().date(),
        )
        .unwrap();
    assert_eq!(world.special_ship_class(regular), None);
    world
        .execute(
            Command::SplitFleet {
                country: "AAA".into(),
                fleet: regular,
                ships: vec![ship],
            },
            sim.clock().date(),
        )
        .unwrap();
    let moved = *world
        .fleets()
        .iter()
        .find(|(_, f)| f.ships.contains_key(&ship))
        .unwrap()
        .0;
    assert_ne!(moved, ship);
    assert_eq!(world.special_ship_class(ship), Some(class));
    // 海上只剩一点船体，实际损耗应释放名额，不影响留港普通船。
    let mut at_sea = serde_json::to_value(SavedGame::capture(&world, &sim, "AAA")).unwrap();
    let fleet = &mut at_sea["naval"]["fleets"][moved.to_string()];
    fleet["province"] = serde_json::json!(2);
    fleet["condition"] = serde_json::json!({(ship.to_string()):{"hull":1,"morale":1000}});
    let mut loss = serde_json::from_value::<SavedGame>(at_sea)
        .unwrap()
        .restore(&content)
        .unwrap();
    loss.simulation
        .advance_days(&mut loss.world, 19, Some("AAA"));
    assert_eq!(loss.world.special_ship_class(ship), None);
    assert_eq!(
        loss.world.special_ship_quota("AAA", class).unwrap().free(),
        1
    );
    assert!(loss.world.fleets()[&regular].ships.contains_key(&regular));
}
