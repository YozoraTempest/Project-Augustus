// SPDX-License-Identifier: GPL-3.0-only

use crate::common;

use augustus_core::{
    espionage::CovertWarGoal,
    query::{OwnedPeaceTerms, QueryError},
    sync::SeatSyncTarget,
    *,
};

fn coast(start: GameDate, adm: u32) -> World {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.monarch_power.adm = adm;
    a.dip_tech = Some(1);
    let mut b = Country::new("BBB");
    b.capital = Some(4);
    b.dip_tech = Some(1);
    let mut c = Country::new("CCC");
    c.capital = Some(6);
    let mut provinces: std::collections::BTreeMap<_, _> = [
        (1, "AAA"),
        (2, "AAA"),
        (3, "BBB"),
        (4, "BBB"),
        (6, "CCC"),
        (7, "CCC"),
    ]
    .into_iter()
    .map(|(id, tag)| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = Some(if tag == "BBB" { "AAA" } else { tag }.into());
        p.development.tax = Some(5);
        p.development.production = Some(12);
        p.development.manpower = Some(2);
        (id, p)
    })
    .collect();
    provinces.insert(5, Province::new(ProvinceKind::Sea));
    let graph = TradeGraph::new(
        [
            (
                "home".into(),
                TradeNode {
                    members: [1, 3, 6].into(),
                    ..Default::default()
                },
            ),
            (
                "outer".into(),
                TradeNode {
                    members: [2, 4, 7].into(),
                    outgoing: ["home".into()].into(),
                },
            ),
        ]
        .into(),
    )
    .unwrap();
    let light = ShipKind::Light.id().to_owned();
    World::new(
        [a, b, c],
        provinces,
        1..=7,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), start)
    .with_trade_graph(graph)
    .with_economy_rules(EconomyRules {
        privateering: Some(PrivateeringRules {
            power: Money::ONE,
            monopoly: Money::ZERO,
            collection: Money::ONE,
            truce_threshold: Money::new(2, 1),
        }),
        merchant_power: Money::from(3),
        home_merchant_income_bonus: Money::new(5, 1),
        ..Default::default()
    })
    .with_naval_rules(NavalRules {
        ports: [(1, 5), (2, 5), (4, 5)].into(),
        sea_edges: [(5, Default::default())].into(),
        ships: [(
            light.clone(),
            ShipDefinition {
                id: light,
                kind: ShipKind::Light,
                dip_tech: 1,
                cost: Money::ZERO,
                days: 1,
                sailors: 0,
                speed: Money::ONE,
                annual_maintenance: Money::ZERO,
                hull: 10,
                cannons: 1,
                trade_power: Money::from(2),
            },
        )]
        .into(),
        ..Default::default()
    })
    .with_opening_wars(
        vec![OpeningWarSpec {
            started_on: start,
            casus_belli: CasusBelli::Covert(CovertWarGoal::BlockadePorts),
            attackers: vec![("AAA".into(), start)],
            defenders: vec![("BBB".into(), start)],
        }],
        vec![],
    )
}
fn peace(world: &mut World, start: GameDate) {
    let war = world.war_between("AAA", "BBB").unwrap().id();
    let (peace, expected) = world
        .covert_peace_order(
            war,
            "AAA",
            "BBB",
            OwnedPeaceTerms {
                covert: vec![CovertTerm::SteerTrade],
                ..Default::default()
            },
            start,
        )
        .unwrap();
    assert!(peace.accepted);
    world
        .execute(
            Command::ConcludeCovertPeace {
                proposer: "AAA".into(),
                expected: Box::new(expected),
            },
            start,
        )
        .unwrap();
    assert!(
        world
            .truce_between("AAA", "BBB")
            .unwrap()
            .trade_obligation()
            .unwrap()
            .steer
    );
}

#[test]
fn patrol_reassignment_quotes_income_and_power_with_merchant_and_trade_treaty() {
    let start = GameDate::new(1450, 1, 2).unwrap();
    let mut world = coast(start, MonarchPowerPool::default().adm);
    peace(&mut world, start);
    for node in ["home", "outer"] {
        world
            .execute(
                Command::SetMerchant {
                    country: "AAA".into(),
                    node: node.into(),
                    assignment: Some(MerchantAssignment::Collect),
                },
                start,
            )
            .unwrap();
    }
    world
        .execute(
            Command::BuildShip {
                country: "AAA".into(),
                province: 1,
                kind: ShipKind::Light,
            },
            start,
        )
        .unwrap();
    world
        .execute(
            Command::BuildShip {
                country: "BBB".into(),
                province: 4,
                kind: ShipKind::Light,
            },
            start,
        )
        .unwrap();
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, 2, None);
    let fleet_id = *world.fleets().keys().next().unwrap();
    let defeated = *world
        .fleets()
        .iter()
        .find(|(_, f)| f.country == "BBB")
        .unwrap()
        .0;
    let raid = |tag: &str, id| Command::AssignFleetPrivateer {
        country: tag.into(),
        fleet_id: id,
        node_id: "outer".into(),
    };
    assert!(matches!(
        world.execute(raid("BBB", defeated), simulation.clock().date()),
        Err(CommandError::Naval(NavalError::PrivateeringUnavailable))
    ));
    world
        .clone()
        .execute(raid("AAA", fleet_id), simulation.clock().date())
        .unwrap();
    let assign = |node: &str| Command::AssignFleetProtectTrade {
        country: "AAA".into(),
        fleet_id,
        node_id: node.into(),
    };
    world
        .execute(assign("outer"), simulation.clock().date())
        .unwrap();
    simulation.advance_days(&mut world, 1, None);
    assert_eq!(world.fleets()[&fleet_id].province, 5);

    let date = simulation.clock().date();
    let request = QueryRequest::FleetTradeMissionQuote { fleet_id };
    let query = |world: &World, tag: &str, visibility: &[u8]| {
        world.execute_query(
            &SeatSyncTarget::Country(tag.into()),
            visibility,
            LedgerPolicy::Limited,
            date,
            &request,
        )
    };
    let QueryResponse::FleetTradeMissionQuote(quotes) = query(&world, "AAA", &[2; 8]) else {
        panic!("missing fleet quote");
    };
    let QueryResponse::FleetTradeMissionQuote(visible) = query(&world, "AAA", &[0, 1, 0, 0, 0, 0])
    else {
        panic!("missing explored node quote");
    };
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].node_id, "home");
    assert!(matches!(
        query(&world, "BBB", &[2; 8]),
        QueryResponse::Error(QueryError::UnavailableTarget)
    ));

    let home = &visible[0];
    let current = world.trade_projection();
    assert!(home.has_merchant);
    assert_eq!(home.current_node_power, current.nodes["home"].powers["AAA"]);
    let outer = quotes.iter().find(|q| q.node_id == "outer").unwrap();
    assert!(outer.fleet_added_power > Money::ZERO);
    assert_eq!(outer.projected_share_permille, outer.current_share_permille);
    assert_eq!(outer.projected_monthly_income_delta, Money::ZERO);

    world.execute(assign("home"), date).unwrap();
    let moved = world.trade_projection();
    assert!(moved.nodes["outer"].powers["AAA"] < current.nodes["outer"].powers["AAA"]);
    assert_eq!(
        home.fleet_added_power,
        moved.nodes["home"].powers["AAA"] - home.current_node_power
    );
    assert!(home.projected_share_permille > home.current_share_permille);
    let income_delta = moved.income["AAA"] - current.income["AAA"];
    assert_ne!(income_delta, Money::ZERO);
    assert_eq!(home.projected_monthly_income_delta, income_delta);
}

fn paid_coast(start: GameDate) -> World {
    let w = coast(start, 200);
    let mut economy = w.economy_rules().clone();
    economy.infrastructure = Some(InfrastructureRules {
        development_per_level: 15u32.try_into().unwrap(),
        adm_cost: 50,
        effects: [(ModifierKey::LocalTaxModifier, ModifierValue::Permille(100))].into(),
    });
    w.with_economy_rules(economy)
}

fn patrol(w: &mut World, sim: &mut Simulation) {
    w.execute(
        Command::BuildShip {
            country: "AAA".into(),
            province: 1,
            kind: ShipKind::Light,
        },
        sim.clock().date(),
    )
    .unwrap();
    sim.advance_days(w, 2, Some("AAA"));
    let fleet_id = *w.fleets().keys().next().unwrap();
    w.execute(
        Command::AssignFleetPrivateer {
            country: "AAA".into(),
            fleet_id,
            node_id: "outer".into(),
        },
        sim.clock().date(),
    )
    .unwrap();
    sim.advance_days(w, 1, Some("AAA"));
    assert_eq!(
        w.active_privateer_missions("AAA").next(),
        Some((fleet_id, "outer"))
    );
}

#[test]
fn paid_levels_and_wartime_state_survive_save_and_checkpoint_together() {
    use lockstep::{Checkpoint, Host};
    let start = GameDate::new(1450, 1, 2).unwrap();
    let initial = paid_coast(start);
    let mut w = initial.clone();
    let mut sim = Simulation::new(start);
    let order = Command::ChangeInfrastructure {
        country: "AAA".into(),
        expected: w.quote_infrastructure("AAA", 1, true).unwrap(),
    };
    w.execute(order.clone(), start).unwrap();
    w.execute(
        Command::SetWarTaxes {
            country: "AAA".into(),
            active: true,
            monthly_mil: 2,
        },
        start,
    )
    .unwrap();
    peace(&mut w, start);
    patrol(&mut w, &mut sim);
    let host = Host::local(&mut w, 1, Some("AAA")).unwrap();
    let save = SaveEnvelope {
        schema_version: 28,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: start,
        rules_selection: w.rules_selection().clone(),
        debug_tainted: false,
        game: SavedGame::capture(&w, &sim, "AAA"),
    };
    let bytes = SaveCodec::encode_json(&save).unwrap();
    let loaded = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&initial)
        .unwrap();
    let cp = serde_json::to_value(host.checkpoint(&w, &sim).unwrap()).unwrap();
    let restore = |data| {
        serde_json::from_value::<Checkpoint>(data)
            .unwrap()
            .restore(&initial, 8)
    };
    let (resumed, _, _) = restore(cp.clone()).unwrap();
    for mut world in [loaded.world, resumed] {
        assert_eq!(world.infrastructure("AAA", 1).unwrap().levels, 1);
        assert!(world.war_taxes_enabled("AAA") && !world.war_taxes_active("AAA"));
        assert_eq!(
            world.truce_between("AAA", "BBB"),
            w.truce_between("AAA", "BBB")
        );
        assert_eq!(
            world.active_privateer_missions("AAA").next(),
            w.active_privateer_missions("AAA").next()
        );
        assert!(world.execute(order.clone(), sim.clock().date()).is_err());
        assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 150);
    }
    let mut missing = cp.clone();
    missing["game"]
        .as_object_mut()
        .unwrap()
        .remove("required_state")
        .unwrap();
    assert!(restore(missing).is_err());
    let mut bad = cp;
    bad["game"]["infrastructure_payments"]["1"]["charges"][0]["paid"] = serde_json::json!(49);
    assert!(restore(bad).is_err());
}

#[test]
fn member_patrol_splits_boosted_power_once_then_stops_on_exit() {
    let date = GameDate::new(1450, 1, 2).unwrap();
    let world = coast(date, 200);
    let mut rules = world.economy_rules().clone();
    rules.league_member.insert(
        ModifierKey::GlobalShipTradePower,
        ModifierValue::Permille(200),
    );
    let mut ties = world.diplomacy().clone();
    assert!(ties.add_opening_trade_league_member("CCC", "AAA"));
    let mut world = world.with_economy_rules(rules).with_diplomacy(ties);
    world
        .execute(
            Command::BuildShip {
                country: "AAA".into(),
                province: 1,
                kind: ShipKind::Light,
            },
            date,
        )
        .unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut world, 2, None);
    let fleet_id = *world.fleets().keys().next().unwrap();
    let power = |w: &World| w.trade_projection().nodes["home"].powers.clone();
    let start = power(&world);
    let mut without = world.clone();
    assert!(without.leave_trade_league("AAA"));
    let solo = power(&without);
    for w in [&mut world, &mut without] {
        w.execute(
            Command::AssignFleetProtectTrade {
                country: "AAA".into(),
                fleet_id,
                node_id: "home".into(),
            },
            sim.clock().date(),
        )
        .unwrap();
    }
    sim.clone().advance_days(&mut world, 1, None);
    sim.advance_days(&mut without, 1, None);
    let patrolled = power(&world);
    for country in ["AAA", "CCC"] {
        assert_eq!(patrolled[country] - start[country], Money::new(12, 1));
    }
    assert_eq!(power(&without)["AAA"] - solo["AAA"], Money::from(2));
    assert!(world.leave_trade_league("AAA"));
    assert_eq!(power(&world), power(&without));
}
