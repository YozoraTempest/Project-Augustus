// SPDX-License-Identifier: GPL-3.0-only

use crate::common;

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

fn harbor_world(date: GameDate, days: u32, sailors: u32) -> World {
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
    let mut rules = common::military_rules();
    rules.infantry_days = days;
    let mut world = World::new(
        [country],
        [(1, port), (2, Province::new(ProvinceKind::Sea))].into(),
        [1, 2],
        [],
        rules,
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), date)
    .with_naval_rules(NavalRules {
        sailors_per_development: 100,
        recovery_months: 12,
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
                days,
                sailors,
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
            (ModifierKey::HasSamurai, ModifierValue::Flat(Money::ONE)),
            (
                ModifierKey::AmountOfSamurai,
                ModifierValue::Flat(Money::ONE),
            ),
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
    world
}

#[test]
fn special_ship_uses_one_slot_through_cancel_restore_and_delivery() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut world = harbor_world(date, 1, 0);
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

#[test]
fn special_orders_bind_historical_prices_to_delivery_and_one_refund() {
    use augustus_core::{
        lockstep::{Checkpoint, Host, Seat},
        revolution::guard::{ConstructionTerms, RegimentClass},
    };
    use serde_json::{Value, json};
    let date = GameDate::new(1444, 11, 11).unwrap();
    let tag = "AAA";
    let class = RegimentClass::Samurai;
    let vessel = SpecialShip::Geobukseon;
    let mut world = harbor_world(date, 3, 50);
    let mut catalog = world.script_catalog().clone();
    catalog.enabled_dlcs.insert("Domination".into());
    catalog.port_permits.extend([
        ModifierKey::LocalHasGeobukseon,
        ModifierKey::LocalHasSamurai,
    ]);
    let values = [
        (ModifierKey::GlobalShipCost, ModifierValue::Permille(-250)),
        (
            ModifierKey::GlobalRegimentCost,
            ModifierValue::Permille(-250),
        ),
    ]
    .into();
    catalog.modifiers.insert(
        "contract".into(),
        script::ModifierDef {
            id: "contract".into(),
            values,
            power_values: vec![],
            invalid_keys: vec![],
            unsupported_keys: vec![],
        },
    );
    world = world
        .with_script_catalog(catalog)
        .with_initial_country_modifiers(
            [(
                tag.into(),
                vec![("contract".into(), date.checked_add_days(1))],
            )]
            .into(),
        );
    let terms = ConstructionTerms {
        cost: Money::TWO,
        personnel: Money::new(5, 1),
        strength: Money::ONE,
        morale: Money::ONE,
    };
    for key in [class.id(), vessel.id()] {
        world
            .guard_rules_mut()
            .special_construction
            .insert(key.into(), terms);
    }
    let selection = RulesSelection {
        dlcs: vec!["dlc/dlc119_domination/dlc119.zip".into()],
        mods: vec!["mod/harbor.mod".into()],
        scripts: true,
    };
    let options = campaign::CampaignOptions::parse("hard", "historical", None).unwrap();
    world.configure_campaign(options).unwrap();
    world.set_rules_selection(selection.clone());
    let mut sim = Simulation::new(date);
    let content = world.clone();
    let balances = |w: &World| {
        (
            w.country(tag).unwrap().finances.treasury(),
            w.country_manpower(tag).unwrap().available,
            w.sailors(tag).0,
        )
    };
    let opening = balances(&world);
    let land = world
        .quote_regiment(tag, 1, UnitKind::Infantry, class, date)
        .unwrap();
    let sea = world.quote_special_ship(tag, 1, vessel, date).unwrap();
    assert_eq!((land.cost, land.manpower), (Money::new(15, 1), 500));
    assert_eq!((sea.cost, sea.sailors), (Money::from(18), 25));
    world
        .execute(
            Command::StartRecruitment {
                country: tag.into(),
                province: 1,
                kind: land.kind,
                class,
                expected: Some(Box::new(land)),
            },
            date,
        )
        .unwrap();
    world
        .execute(
            Command::BuildSpecialShip {
                country: tag.into(),
                province: 1,
                class: vessel,
            },
            date,
        )
        .unwrap();
    let army = world.recruitment_queue(1)[0].id();
    let ship = world.ship_queue(1)[0].id;
    let paid = (
        opening.0 - Money::new(195, 1),
        opening.1 - 500,
        opening.2 - 25,
    );
    assert_eq!(balances(&world), paid);
    sim.advance_days(&mut world, 1, Some(tag));
    let now = sim.clock().date();
    // 折扣已失效，撤单和交付都不以今天的报价重算。
    let host = Host::new(
        &mut world,
        3,
        [(
            1,
            Seat {
                country: tag.into(),
                peer: Some(7),
            },
        )]
        .into(),
        true,
        8,
    )
    .unwrap();
    let checkpoint = serde_json::to_value(host.checkpoint(&world, &sim).unwrap()).unwrap();
    let envelope = |w: &World, s: &Simulation| SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        opening_date: date,
        rules_selection: w.rules_selection().clone(),
        debug_tainted: false,
        game: SavedGame::capture(w, s, tag),
    };
    let bytes = SaveCodec::encode_json(&envelope(&world, &sim)).unwrap();
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    // 各自修改原始载荷，保留检查点的观察者身份和外层内容选择。
    assert_eq!(saved["schema_version"], 28);
    assert_eq!(checkpoint["schema_version"], 28);
    assert_eq!(checkpoint["rules_selection"], json!(selection));
    assert!(checkpoint["game"].get("rules_selection").is_none());
    let mut mismatch = checkpoint.clone();
    mismatch["rules_selection"] = json!(RulesSelection::default());
    assert!(matches!(
        serde_json::from_value::<Checkpoint>(mismatch)
            .unwrap()
            .restore(&content, 8),
        Err(lockstep::FrameError::Save(SaveError::IncompatibleContent))
    ));
    for field in ["campaign", "revolutionary_guard", "naval"] {
        let mut missing = saved.clone();
        missing["game"].as_object_mut().unwrap().remove(field);
        assert!(SaveCodec::decode_current_json(&serde_json::to_vec(&missing).unwrap()).is_err());
    }
    for path in ["/game", "/game/naval"] {
        let mut unknown = saved.clone();
        unknown.pointer_mut(path).unwrap()["future_account"] = json!(1);
        assert!(SaveCodec::decode_current_json(&serde_json::to_vec(&unknown).unwrap()).is_err());
    }
    let reject = |save: &Value, check: &Value, change: &dyn Fn(&mut Value)| {
        let mut bad = save.clone();
        change(&mut bad["game"]);
        let saved_error = SaveCodec::decode_current_json(&serde_json::to_vec(&bad).unwrap())
            .unwrap()
            .game
            .restore(&content)
            .err()
            .unwrap();
        let mut bad = check.clone();
        change(&mut bad["game"]);
        let Err(lockstep::FrameError::Save(check_error)) =
            serde_json::from_value::<Checkpoint>(bad)
                .unwrap()
                .restore(&content, 8)
        else {
            panic!("checkpoint must reject the damaged game")
        };
        assert_eq!(saved_error.error_code(), check_error.error_code());
    };
    reject(&saved, &checkpoint, &|game| {
        let rows = game["special_bindings"].as_array_mut().unwrap();
        assert_eq!(rows.len(), 2);
        rows.push(rows[0].clone());
    });
    reject(&saved, &checkpoint, &|game| {
        game.as_object_mut().unwrap().remove("special_bindings");
    });
    reject(&saved, &checkpoint, &|game| {
        game["special_bindings"].as_array_mut().unwrap().pop();
    });
    for (path, value) in [
        ("/naval/ship_payments/1/0", json!("999")),
        ("/naval/ship_payments/1/1", json!(26)),
        ("/military/recruitments/1/0/paid_manpower", json!(750)),
        ("/military/recruitments/1/0/paid_cost", json!("4.5")),
        ("/military/recruitments/1/0/site_order", json!(15)),
        ("/revolutionary_guard/orders/1", json!("tercio")),
        ("/naval/orders/1/0/country", json!("missing")),
        ("/naval/orders", json!({})),
        ("/naval/special_ships", json!({})),
        ("/naval/ship_payments", json!({})),
        ("/special_bindings", json!([])),
    ] {
        reject(&saved, &checkpoint, &|game| {
            *game.pointer_mut(path).unwrap() = value.clone()
        });
    }
    reject(&saved, &checkpoint, &|game| {
        let naval = game["naval"].as_object_mut().unwrap();
        naval.remove("ship_payments");
        naval.remove("special_ships");
    });

    let from_save = SaveCodec::decode_current_json(&bytes)
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    let (from_check, check_sim, _) = serde_json::from_value::<Checkpoint>(checkpoint.clone())
        .unwrap()
        .restore(&content, 8)
        .unwrap();
    for (mut delivered, mut clock) in [
        (from_save.world, from_save.simulation),
        (from_check, check_sim),
    ] {
        assert_eq!(delivered.rules_selection(), &selection);
        assert_eq!(delivered.campaign_options(), options);
        assert_eq!(balances(&delivered), paid);
        assert_eq!(
            delivered.special_regiment_quota(tag, class).unwrap().queued,
            1
        );
        assert_eq!(delivered.special_ship_quota(tag, vessel).unwrap().queued, 1);
        let cancel_army = Command::CancelRecruitment {
            country: tag.into(),
            province: 1,
            order_id: army.into(),
            class,
        };
        let cancel_ship = Command::CancelSpecialShip {
            country: tag.into(),
            province: 1,
            order_id: ship,
        };
        let mut canceled = delivered.clone();
        for cmd in [cancel_army.clone(), cancel_ship.clone()] {
            canceled.execute(cmd.clone(), now).unwrap();
            assert!(canceled.execute(cmd, now).is_err());
        }
        assert_eq!(balances(&canceled), opening);
        assert_eq!(canceled.special_ship_quota(tag, vessel).unwrap().free(), 1);
        assert_eq!(
            canceled.special_regiment_quota(tag, class).unwrap().free(),
            1
        );
        assert_eq!(
            canceled
                .quote_regiment(tag, 1, UnitKind::Infantry, class, now)
                .unwrap()
                .cost,
            Money::TWO
        );
        assert_eq!(
            canceled
                .quote_special_ship(tag, 1, vessel, now)
                .unwrap()
                .cost,
            Money::from(24)
        );
        clock.advance_days(&mut delivered, 2, Some(tag));
        assert_eq!(balances(&delivered), paid);
        assert!(delivered.ship_queue(1).is_empty());
        assert!(delivered.recruitment_queue(1).is_empty());
        assert_eq!(delivered.armies()[&army].regiments[0].class, class);
        assert_eq!(delivered.special_ship_class(ship), Some(vessel));
        for q in [
            delivered.special_ship_quota(tag, vessel).unwrap(),
            delivered.special_regiment_quota(tag, class).unwrap(),
        ] {
            assert_eq!((q.serving, q.queued, q.free()), (1, 0, 0));
        }
        assert!(
            delivered
                .execute(cancel_army, clock.clock().date())
                .is_err()
        );
        assert!(
            delivered
                .execute(cancel_ship, clock.clock().date())
                .is_err()
        );
        let bytes = SaveCodec::encode_json(&envelope(&delivered, &clock)).unwrap();
        let reloaded = SaveCodec::decode_current_json(&bytes)
            .unwrap()
            .game
            .restore(&content)
            .unwrap()
            .world;
        assert_eq!(reloaded.special_ship_class(ship), Some(vessel));
        assert_eq!(reloaded.armies()[&army].regiments[0].class, class);
        let saved: Value = serde_json::from_slice(&bytes).unwrap();
        let check = serde_json::to_value(host.checkpoint(&delivered, &clock).unwrap()).unwrap();
        serde_json::from_value::<Checkpoint>(check.clone())
            .unwrap()
            .restore(&content, 8)
            .unwrap();
        assert!(saved["game"]["naval"].get("ship_payments").is_none());
        reject(&saved, &check, &|game| {
            game["naval"]
                .as_object_mut()
                .unwrap()
                .remove("special_ships");
        });
        reject(&saved, &check, &|game| {
            game["revolutionary_guard"]["regiments"][army.to_string()][0]["class"] =
                json!("regular");
        });
    }
}

#[test]
fn special_light_ship_carries_musketeers_across_restore_only_with_its_slot() {
    use ModifierKey::*;
    use augustus_core::revolution::guard::{RegimentClass::Musketeer, ShipEffects};
    let date = GameDate::new(1444, 11, 11).unwrap();
    let tag = "AAA";
    let mut w = harbor_world(date, 1, 0);
    let mut naval = w.naval_rules().clone();
    naval.ships.get_mut("oars").unwrap().kind = ShipKind::Light;
    let mut catalog = w.script_catalog().clone();
    catalog.enabled_dlcs.insert("Domination".into());
    catalog.port_permits.insert(LocalHasVocIndiamen);
    w = w
        .with_naval_rules(naval)
        .with_script_catalog(catalog)
        .with_economy_rules(EconomyRules {
            base_modifiers: [
                HasVocIndiamen,
                AmountOfVocIndiamen,
                HasMusketeer,
                AmountOfMusketeer,
            ]
            .map(|key| (key, ModifierValue::Flat(Money::ONE)))
            .into(),
            ..Default::default()
        });
    let terms = w.guard_rules().special_construction["geobukseon"];
    let class = SpecialShip::VocIndiamen;
    for key in [class.id(), Musketeer.id()] {
        w.guard_rules_mut()
            .special_construction
            .insert(key.into(), terms);
    }
    let quote = |w: &World| w.quote_regiment(tag, 1, UnitKind::Infantry, Musketeer, date);
    assert!(quote(&w).is_err());
    let effects = &mut w.guard_rules_mut().unit_effects;
    effects.land_musketeers = true;
    effects.ships.insert(
        class,
        ShipEffects {
            transport: true,
            ..Default::default()
        },
    );
    let mut content = w.clone();
    let offer = quote(&w).unwrap();
    w.execute(
        Command::StartRecruitment {
            country: tag.into(),
            province: 1,
            kind: offer.kind,
            class: Musketeer,
            expected: Some(Box::new(offer)),
        },
        date,
    )
    .unwrap();
    w.execute(
        Command::BuildSpecialShip {
            country: tag.into(),
            province: 1,
            class,
        },
        date,
    )
    .unwrap();
    let army = w.recruitment_queue(1)[0].id();
    let fleet = w.ship_queue(1)[0].id;
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 1, Some(tag));
    w.execute(
        Command::BuildShip {
            country: tag.into(),
            province: 1,
            kind: ShipKind::Light,
        },
        sim.clock().date(),
    )
    .unwrap();
    let other = w.ship_queue(1)[0].id;
    sim.advance_days(&mut w, 1, Some(tag));
    let now = sim.clock().date();
    assert!(w.quote_embark(tag, other, army).is_err());
    w.execute(
        Command::MergeFleets {
            country: tag.into(),
            fleet,
            other,
        },
        now,
    )
    .unwrap();
    w.execute(
        Command::EmbarkArmy {
            country: tag.into(),
            fleet,
            army,
        },
        now,
    )
    .unwrap();
    assert!(
        w.execute(
            Command::SplitFleet {
                country: tag.into(),
                fleet,
                ships: vec![fleet]
            },
            now
        )
        .is_err()
    );
    assert_eq!(w.transport_load(fleet).unwrap().capacity, 1);
    let saved = SavedGame::capture(&w, &sim, tag);
    let mut restored = saved.restore(&content).unwrap().world;
    assert_eq!(restored.transport_load(fleet).unwrap().loaded, 1);
    assert_eq!(
        restored
            .special_regiment_quota(tag, Musketeer)
            .unwrap()
            .free(),
        0
    );
    restored
        .execute(
            Command::LandArmy {
                country: tag.into(),
                fleet,
                army,
                destination: 1,
            },
            now,
        )
        .unwrap();
    assert_eq!(restored.armies()[&army].regiments[0].class, Musketeer);
    content.guard_rules_mut().unit_effects.ships.clear();
    assert!(SavedGame::capture(&w, &sim, tag).restore(&content).is_err());
}

#[test]
fn marine_orders_bind_the_sailor_payment_and_refund_only_the_original_pool() {
    use augustus_core::revolution::guard::RegimentClass::Marine;
    let date = GameDate::new(1444, 11, 11).unwrap();
    let tag = "AAA";
    let mut w = harbor_world(date, 2, 1);
    assert_eq!(w.sailors(tag).0, 1000);
    let terms = w.guard_rules().special_construction["geobukseon"];
    w.guard_rules_mut()
        .special_construction
        .insert(Marine.id().into(), terms);
    let quote = |w: &World| w.quote_regiment(tag, 1, UnitKind::Infantry, Marine, date);
    assert!(quote(&w).is_err());
    w = w.with_economy_rules(EconomyRules {
        base_modifiers: [(
            ModifierKey::AllowedMarineFraction,
            ModifierValue::Flat(Money::ONE),
        )]
        .into(),
        ..Default::default()
    });
    let content = w.clone();
    let pool = |w: &World| {
        (
            w.sailors(tag).0,
            w.country_manpower(tag).unwrap().available,
            w.country(tag).unwrap().finances.treasury(),
        )
    };
    let before = pool(&w);
    let q = quote(&w).unwrap();
    assert_eq!((q.sailors, q.manpower), (Some(1000), 0));
    let mut ships_first = w.clone();
    ships_first
        .execute(
            Command::BuildShip {
                country: tag.into(),
                province: 1,
                kind: ShipKind::Galley,
            },
            date,
        )
        .unwrap();
    assert_eq!(ships_first.sailors(tag).0, 999);
    assert!(quote(&ships_first).is_err());
    assert!(
        ships_first
            .execute(
                Command::StartRecruitment {
                    country: tag.into(),
                    province: 1,
                    kind: q.kind,
                    class: Marine,
                    expected: Some(Box::new(q.clone()))
                },
                date
            )
            .is_err()
    );
    assert!(ships_first.recruitment_queue(1).is_empty());
    assert_eq!(ships_first.sailors(tag).0, 999);
    assert_eq!(
        q.cost,
        w.quote_recruitment(tag, 1, UnitKind::Infantry, date)
            .unwrap()
            .cost
    );
    let cost = q.cost;
    w.execute(
        Command::StartRecruitment {
            country: tag.into(),
            province: 1,
            kind: q.kind,
            class: Marine,
            expected: Some(Box::new(q)),
        },
        date,
    )
    .unwrap();
    let id = w.recruitment_queue(1)[0].id();
    assert_eq!(pool(&w), (before.0 - 1000, before.1, before.2 - cost));
    assert!(w.quote_ship(tag, 1, ShipKind::Galley, date).is_err());
    let sim = Simulation::new(date);
    let saved = serde_json::to_value(SavedGame::capture(&w, &sim, tag)).unwrap();
    for path in [
        "/military/recruitments/1/0/paid_sailors",
        "/special_bindings/0/recruitment/paid_sailors",
        "/military/recruitments/1/0/paid_manpower",
    ] {
        let mut bad = saved.clone();
        *bad.pointer_mut(path).unwrap() = serde_json::json!(333);
        assert!(
            serde_json::from_value::<SavedGame>(bad)
                .unwrap()
                .restore(&content)
                .is_err()
        );
    }
    for path in [
        "/military/recruitments/1/0",
        "/special_bindings/0/recruitment",
    ] {
        let mut missing = saved.clone();
        missing
            .pointer_mut(path)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("paid_sailors")
            .unwrap();
        assert!(
            serde_json::from_value::<SavedGame>(missing)
                .unwrap()
                .restore(&content)
                .is_err()
        );
    }
    let mut null = saved.clone();
    null["military"]["recruitments"]["1"][0]["paid_sailors"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<SavedGame>(null).is_err());
    let mut loaded = serde_json::from_value::<SavedGame>(saved)
        .unwrap()
        .restore(&content)
        .unwrap();
    // 零余额必须随存档保留，退款也只能影响取消招募的分支。
    assert_eq!(pool(&loaded.world), (0, before.1, before.2 - cost));
    let mut cancel = loaded.world.clone();
    let refund = cancel.cancel_recruitment(tag, 1, id, date).unwrap();
    assert_eq!((refund.sailors, refund.manpower), (1000, 0));
    assert!(cancel.cancel_recruitment(tag, 1, id, date).is_err());
    assert_eq!(pool(&cancel), before);
    assert_eq!(loaded.world.sailors(tag).0, 0);
    assert!(
        loaded
            .world
            .quote_ship(tag, 1, ShipKind::Galley, date)
            .is_err()
    );
    assert!(cancel.quote_ship(tag, 1, ShipKind::Galley, date).is_ok());
    loaded
        .simulation
        .advance_days(&mut loaded.world, 2, Some(tag));
    assert_eq!(loaded.world.armies()[&id].regiments[0].class, Marine);
    assert_eq!(
        loaded
            .world
            .special_regiment_quota(tag, Marine)
            .unwrap()
            .serving,
        1
    );
    let read = SavedGame::capture(&loaded.world, &loaded.simulation, tag)
        .restore(&content)
        .unwrap();
    assert_eq!(read.world.armies()[&id].regiments[0].class, Marine);
}

#[test]
fn switching_seats_replaces_landing_orders_and_flagship_payments() {
    use augustus_core::revolution::guard::RegimentClass;
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let date = GameDate::new(1444, 11, 11).unwrap();
    let tag = "AAA";
    let mut w = harbor_world(date, 1, 0);
    let mut rules = w.naval_rules().clone();
    let mut transport = rules.ships["oars"].clone();
    transport.kind = ShipKind::Transport;
    transport.id = "ferry".into();
    rules.ships.insert(transport.id.clone(), transport);
    rules.flagship = Some(FlagshipRules {
        dip_tech: 1,
        required_sailors: 0,
        cost: Money::from(30),
        sailors: 5,
        days: 30,
    });
    let mut catalog = w.script_catalog().clone();
    catalog.enabled_dlcs.insert("Golden Century".into());
    let mut economy = w.economy_rules().clone();
    economy
        .base_modifiers
        .insert(ModifierKey::MaxFlagships, ModifierValue::Flat(Money::ONE));
    w = w
        .with_naval_rules(rules)
        .with_script_catalog(catalog)
        .with_economy_rules(economy);
    let opening = w.clone();
    w.execute(
        Command::BuildShip {
            country: tag.into(),
            province: 1,
            kind: ShipKind::Transport,
        },
        date,
    )
    .unwrap();
    let fleet = w.ship_queue(1)[0].id;
    w.execute(
        Command::StartRecruitment {
            country: tag.into(),
            province: 1,
            kind: UnitKind::Infantry,
            class: RegimentClass::Regular,
            expected: None,
        },
        date,
    )
    .unwrap();
    let army = w.recruitment_queue(1)[0].id();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 1, Some(tag));
    w.execute(
        Command::EmbarkArmy {
            country: tag.into(),
            fleet,
            army,
        },
        sim.clock().date(),
    )
    .unwrap();
    w.execute(
        Command::MoveFleet {
            country: tag.into(),
            fleet,
            destination: 2,
        },
        sim.clock().date(),
    )
    .unwrap();
    sim.advance_days(&mut w, 1, Some(tag));
    let now = sim.clock().date();
    w.execute(
        Command::LandArmy {
            country: tag.into(),
            fleet,
            army,
            destination: 1,
        },
        now,
    )
    .unwrap();
    w.execute(
        Command::BuildFlagship {
            country: tag.into(),
            province: 1,
            kind: ShipKind::Galley,
        },
        now,
    )
    .unwrap();
    let mut shadow = opening.clone();
    for controls in [true, false, true] {
        let target = if controls {
            SeatSyncTarget::Country(tag.into())
        } else {
            SeatSyncTarget::Observer {
                focus: Some(tag.into()),
            }
        };
        let (base, _) = w.extract_seat_baseline(
            target,
            &[0, 2, 2],
            SeatFrame {
                date: now,
                humans: &[tag],
                events: &[],
            },
        );
        shadow
            .apply_authoritative_baseline(&opening, &base)
            .unwrap();
        assert_eq!(
            shadow
                .embarked_armies(fleet)
                .next()
                .unwrap()
                .landing
                .is_some(),
            controls
        );
        assert_eq!(
            shadow
                .ship_queue(1)
                .first()
                .is_some_and(|q| q.flagship_payment.is_some()),
            controls
        );
    }
    sim.advance_days(&mut w, 11, Some(tag));
    assert_eq!(w.transport_load(fleet).unwrap().loaded, 1);
    sim.advance_days(&mut w, 1, Some(tag));
    assert_eq!(w.armies()[&army].province, 1);
}
