// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{
    EconomyRules, FleetMission, NavalRules, PrivateeringRules, ShipDefinition, ShipKind,
    TradeGraph, TradeNode,
    tradition::{Branch, TraditionSource},
};

fn port_world(rate: i64, influence: i64) -> (World, Simulation, u32, u32) {
    let date = day(1450, 1, 28);
    let mut w = mechanics_world_with_court(
        date,
        1,
        vec![],
        vec![
            (1, owned_province("AAA", (1, 5, 2), 0)),
            (2, owned_province("BBB", (3, 15, 2), 0)),
            (3, owned_province("AAA", (3, 5, 2), 0)),
            (4, Province::new(ProvinceKind::Sea)),
            (5, owned_province("BBB", (3, 15, 2), 0)),
        ],
        |catalog, rules| {
            let reform = rules.reforms.get_mut("base_mech").unwrap();
            reform
                .modifiers
                .push((K::NavalForcelimitFlat, ModifierValue::Flat(Money::from(2))));
            reform.factions = vec!["sailors".into(), "council".into()];
            for id in &reform.factions {
                catalog.faction_effects.insert(id.clone(), vec![]);
            }
            catalog.privateering_source = Some("raiding".into());
            catalog.political_rates.insert(
                "raiding".into(),
                [("sailors_influence".into(), Money::new(influence, 1))].into(),
            );
            catalog.tradition_modifiers.insert("navy_tradition".into());
            catalog.modifiers.insert(
                "navy_tradition".into(),
                augustus_core::script::ModifierDef {
                    id: "navy_tradition".into(),
                    values: [(K::PrivateerEfficiency, ModifierValue::Permille(rate))].into(),
                    power_values: vec![],
                    unsupported_keys: vec![],
                    invalid_keys: vec![],
                },
            );
        },
        |a, b| {
            a.dip_tech = Some(1);
            b.dip_tech = Some(1)
        },
    )
    .with_government_history([("AAA".into(), GovernmentHistory::default())].into())
    .with_economy_rules(EconomyRules {
        privateering: Some(PrivateeringRules {
            power: Money::new(15, 1),
            collection: Money::new(5, 1),
            monopoly: Money::ZERO,
            truce_threshold: Money::new(2, 1),
        }),
        ..Default::default()
    })
    .with_trade_graph(
        TradeGraph::new(
            [
                (
                    "haven".into(),
                    TradeNode {
                        members: [1, 2].into(),
                        ..Default::default()
                    },
                ),
                (
                    "strait".into(),
                    TradeNode {
                        members: [3, 5].into(),
                        outgoing: ["haven".into()].into(),
                    },
                ),
            ]
            .into(),
        )
        .unwrap(),
    )
    .with_naval_rules(NavalRules {
        ports: [(1, 4), (2, 4), (3, 4)].into(),
        sea_edges: [(4, Default::default())].into(),
        ships: [(
            ShipKind::Light.id().into(),
            ShipDefinition {
                id: ShipKind::Light.id().into(),
                kind: ShipKind::Light,
                dip_tech: 1,
                cost: Money::ZERO,
                days: 1,
                sailors: 0,
                speed: Money::ONE,
                annual_maintenance: Money::ZERO,
                hull: 10,
                cannons: 1,
                trade_power: Money::TWO,
            },
        )]
        .into(),
        ..Default::default()
    });
    for (tag, province) in [("AAA", 1), ("BBB", 2)] {
        w.execute(
            Command::BuildShip {
                country: tag.into(),
                province,
                kind: ShipKind::Light,
            },
            date,
        )
        .unwrap();
    }
    w.change_tradition(
        "AAA",
        Branch::Navy,
        50_000_000,
        TraditionSource::Script,
        date,
    )
    .unwrap();
    let mut s = Simulation::new(date);
    s.advance_days(&mut w, 2, None);
    let fleet = |tag: &str| *w.fleets().iter().find(|(_, f)| f.country == tag).unwrap().0;
    let (a, b) = (fleet("AAA"), fleet("BBB"));
    (w, s, a, b)
}
fn raid(tag: &str, fleet_id: u32, node: &str) -> Command {
    Command::AssignFleetPrivateer {
        country: tag.into(),
        fleet_id,
        node_id: node.into(),
    }
}
fn quotes(w: &World, id: u32, date: GameDate) -> Vec<augustus_core::ProtectTradeNodeQuote> {
    let QueryResponse::FleetTradeMissionQuote(rows) = w.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[2; 6],
        LedgerPolicy::Limited,
        date,
        &QueryRequest::FleetTradeMissionQuote { fleet_id: id },
    ) else {
        panic!()
    };
    rows
}
#[test]
fn privateering_splits_only_once_and_replays_the_month() {
    for (rate, influence, weight) in [(-1000, -1, 15), (0, 0, 30), (1000, 1, 45)] {
        let (mut w, mut s, a, b) = port_world(rate, influence);
        let date = s.clock().date();
        let opening = w.trade_projection();
        let quoted = quotes(&w, a, date)
            .into_iter()
            .find(|q| q.node_id == "strait")
            .unwrap()
            .privateer
            .unwrap();
        assert_eq!(quoted.added_power, Money::new(weight, 1));
        assert!(w.execute(raid("BBB", a, "strait"), date).is_err());
        assert!(w.execute(raid("AAA", a, "absent"), date).is_err());
        w.execute(raid("AAA", a, "strait"), date).unwrap();
        assert_eq!(opening.nodes, w.trade_projection().nodes);
        s.advance_days(&mut w, 1, None);
        let date = s.clock().date();
        let single = w.trade_projection();
        let flow = &single.nodes["strait"];
        assert_eq!(flow.privateer_power["AAA"], Money::new(weight, 1));
        assert_eq!(flow.powers, opening.nodes["strait"].powers);
        assert_eq!(
            single.income["AAA"] - opening.income["AAA"],
            quoted.income_delta
        );
        let mut both = w.clone();
        both.execute(raid("BBB", b, "strait"), date).unwrap();
        let mut extra = s.clone();
        extra.advance_days(&mut both, 1, None);
        let pair = both.trade_projection();
        let node = &pair.nodes["strait"];
        assert_eq!(node.privateer_power.len(), 2);
        assert!(node.privateer_income["AAA"] < flow.privateer_income["AAA"]);
        assert_eq!(
            node.local + node.incoming,
            node.outgoing
                .values()
                .chain(node.collected.values())
                .chain(node.privateer_income.values())
                .copied()
                .sum::<Money>()
                + node.unclaimed
        );
        let envelope = SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "test".into(),
            content_root: "test".into(),
            opening_date: day(1450, 1, 28),
            rules_selection: Default::default(),
            debug_tainted: false,
            game: SavedGame::capture(&w, &s, "AAA"),
        };
        let bytes = SaveCodec::encode_json(&envelope).unwrap();
        let mut replay = SaveCodec::decode_current_json(&bytes)
            .unwrap()
            .game
            .restore(&w)
            .unwrap();
        let mut broken: Value = serde_json::from_slice(&bytes).unwrap();
        let mission = &mut broken["game"]["naval"]["fleets"][a.to_string()]["mission"];
        assert_eq!(mission["kind"], "privateer");
        mission["node_id"] = json!("absent");
        let broken = SaveCodec::decode_current_json(&serde_json::to_vec(&broken).unwrap()).unwrap();
        assert!(matches!(
            broken.game.restore(&w),
            Err(augustus_core::SaveError::InvalidNaval)
        ));
        let mut idle = w.clone();
        idle.execute(
            Command::CancelFleetMission {
                country: "AAA".into(),
                fleet_id: a,
            },
            date,
        )
        .unwrap();
        assert_eq!(opening.nodes, idle.trade_projection().nodes);
        s.clone().advance_days(&mut idle, 1, None);
        let cash = |world: &World| world.country("AAA").unwrap().finances.treasury();
        let before = cash(&w);
        let forecast = w.forecast_country_monthly_budget("AAA", date).unwrap();
        s.advance_days(&mut w, 1, None);
        replay.simulation.advance_days(&mut replay.world, 1, None);
        let bill = w
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        assert_eq!(bill.trade, forecast.trade);
        assert_eq!(cash(&w) - before, bill.balance());
        assert_eq!(cash(&w), cash(&replay.world));
        assert_eq!(
            w.trade_projection().nodes,
            replay.world.trade_projection().nodes
        );
        assert_eq!(
            w.government_factions("AAA"),
            replay.world.government_factions("AAA")
        );
        assert_eq!(
            idle.government_factions("AAA").unwrap()["sailors"],
            50_000_000
        );
        assert_eq!(w.country_naval_force_limit("AAA"), Some(2));
        assert_eq!(
            w.government_factions("AAA").unwrap()["sailors"],
            match influence {
                -1 => 49_974_987,
                1 => 50_024_988,
                _ => 50_000_000,
            }
        );
    }
}

#[test]
fn privateering_switches_nodes_and_releases_the_mission_on_manual_return() {
    let (mut w, mut s, a, _) = port_world(0, 1);
    let mut disabled = w.clone().with_economy_rules(EconomyRules::default());
    assert!(
        disabled
            .execute(raid("AAA", a, "strait"), s.clock().date())
            .is_err()
    );
    w.execute(raid("AAA", a, "strait"), s.clock().date())
        .unwrap();
    s.advance_days(&mut w, 1, None);
    let date = s.clock().date();
    let old = w.trade_projection();
    let q = quotes(&w, a, date)
        .into_iter()
        .find(|q| q.node_id == "haven")
        .unwrap();
    w.execute(raid("AAA", a, "haven"), date).unwrap();
    let moved = w.trade_projection();
    assert_eq!(
        moved.income["AAA"] - old.income["AAA"],
        q.privateer.unwrap().income_delta
    );
    assert!(moved.nodes["strait"].privateer_power.is_empty());
    assert!(matches!(
        w.fleets()[&a].mission,
        Some(FleetMission::Privateer { .. })
    ));
    w.execute(
        Command::AssignFleetProtectTrade {
            country: "AAA".into(),
            fleet_id: a,
            node_id: "haven".into(),
        },
        date,
    )
    .unwrap();
    let escort = w.trade_projection();
    assert_eq!(
        escort.income["AAA"] - old.income["AAA"],
        q.projected_monthly_income_delta
    );
    assert!(escort.nodes["haven"].privateer_power.is_empty());
    w.execute(raid("AAA", a, "haven"), date).unwrap();
    w.execute(
        Command::MoveFleet {
            country: "AAA".into(),
            fleet: a,
            destination: 1,
        },
        date,
    )
    .unwrap();
    assert!(w.fleets()[&a].mission.is_none());
    assert!(
        w.trade_projection().nodes["haven"]
            .privateer_power
            .is_empty()
    );
}

#[test]
fn privateer_efficiency_changes_actual_receipts_without_a_merchant() {
    let mut paid = Vec::new();
    for rate in [-2000, -1000, 0, 1000] {
        let (mut world, mut sim, id, _) = port_world(rate, 1);
        let mut rules = world.economy_rules().clone();
        rules.base_merchants = 0;
        rules.base_modifiers.remove(&K::NavyTraditionDecay);
        let mut nodes = world.trade_graph().nodes().clone();
        nodes.get_mut("strait").unwrap().outgoing.clear();
        world = world
            .with_economy_rules(rules)
            .with_trade_graph(TradeGraph::new(nodes).unwrap());
        if rate == 1000 {
            let mut ai = world.clone();
            sim.clone().advance_days(&mut ai, 2, Some("BBB"));
            assert!(
                matches!(&ai.fleets()[&id].mission,Some(FleetMission::Privateer{node_id}) if node_id=="strait")
            );
        }
        let before = world.trade_projection();
        let date = sim.clock().date();
        let expected = quotes(&world, id, date)
            .into_iter()
            .find(|q| q.node_id == "strait")
            .unwrap()
            .privateer
            .unwrap()
            .income_delta;
        world.execute(raid("AAA", id, "strait"), date).unwrap();
        sim.advance_days(&mut world, 1, None);
        let live = world.trade_projection();
        let loot = live.nodes["strait"]
            .privateer_income
            .get("AAA")
            .copied()
            .unwrap_or_default();
        assert_eq!(loot, expected);
        assert_eq!(live.income["AAA"], before.income["AAA"] + loot);
        assert_eq!(
            world.country_monthly_budget("AAA").unwrap().trade,
            live.income["AAA"]
        );
        let mut revoked = world.clone();
        revoked
            .change_tradition(
                "AAA",
                Branch::Navy,
                -50_000_000,
                TraditionSource::Script,
                sim.clock().date(),
            )
            .unwrap();
        assert_eq!(
            revoked.trade_projection().nodes["strait"].privateer_power["AAA"],
            Money::from(3)
        );
        let mut idle = world.clone();
        idle.execute(
            Command::CancelFleetMission {
                country: "AAA".into(),
                fleet_id: id,
            },
            sim.clock().date(),
        )
        .unwrap();
        if rate == -2000 {
            // Restoring the default decay before February makes the negative bonus less severe.
            let mut decay = world.economy_rules().clone();
            decay
                .base_modifiers
                .insert(K::NavyTraditionDecay, ModifierValue::Permille(50));
            let mut falling = world.clone().with_economy_rules(decay);
            sim.clone().advance_days(&mut falling, 1, None);
            let payment = falling.trade_projection().nodes["strait"].privateer_income["AAA"];
            assert_eq!(payment, Money::new(2, 3));
            assert_eq!(
                falling
                    .country("AAA")
                    .unwrap()
                    .finances
                    .last_settlement()
                    .unwrap()
                    .trade,
                before.income["AAA"] + payment
            );
        }
        sim.clone().advance_days(&mut idle, 1, None);
        sim.advance_days(&mut world, 1, None);
        let account = |w: &World| {
            let finances = &w.country("AAA").unwrap().finances;
            (
                finances.treasury(),
                finances.last_settlement().unwrap().trade,
            )
        };
        let (cash, bill) = account(&world);
        let (reference, ordinary) = account(&idle);
        assert_eq!(cash - reference, bill - ordinary);
        assert_eq!(bill - ordinary, loot);
        paid.push(loot);
    }
    assert_eq!(paid, [0, 128, 185, 217].map(|n| Money::new(n, 3)));
}

#[test]
fn privateer_menu_limits_visibility_and_submits_for_its_seat() {
    let (mut world, simulation, id, foreign) = port_world(0, 0);
    let date = simulation.clock().date();
    let order = raid("AAA", id, "strait");
    assert!(!world.commerce_order_visible("AAA", &[0; 6], date, &order));
    assert!(!world.commerce_order_visible("BBB", &[2; 6], date, &order));
    assert!(!world.commerce_order_visible("AAA", &[2; 6], date, &raid("AAA", foreign, "strait")));
    let legal = |w: &World, player| {
        SessionRead {
            world: w,
            simulation: &simulation,
            player,
            events: None,
            status: Value::Null,
            country_name: &str::to_owned,
            province_name: &|id| id.to_string(),
        }
        .legal(
            "fleet_missions",
            &Map::from_iter([("fleet_id".into(), json!(id))]),
        )
    };
    assert!(legal(&world, None).is_err());
    assert!(legal(&world, Some("BBB")).is_err());
    for kind in ["assign_fleet_privateer", "cancel_fleet_mission"] {
        let menu = legal(&world, Some("AAA")).unwrap();
        let row = menu["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == kind)
            .unwrap();
        let args = row["args"].as_object().unwrap();
        let mut session = SessionEvents::default();
        assert!(
            session
                .execute(&mut world, &simulation, None, kind, args)
                .is_err()
        );
        session
            .execute(&mut world, &simulation, Some("AAA"), kind, args)
            .unwrap();
        assert_eq!(
            world.fleets()[&id].mission.is_some(),
            kind == "assign_fleet_privateer"
        );
    }
}

use augustus_core as game;
#[path = "../common/economic_policy.rs"]
mod economic_policy;

#[test]
fn economic_policy_privateering_posts_both_ship_power_and_efficiency() {
    let mut receipts = Vec::new();
    for key in [K::GlobalShipTradePower, K::PrivateerEfficiency] {
        let (mut w, mut sim, id, _) = port_world(0, 1);
        let mut nodes = w.trade_graph().nodes().clone();
        nodes.get_mut("strait").unwrap().outgoing.clear();
        w = economic_policy::with_policy(
            w.with_trade_graph(TradeGraph::new(nodes).unwrap()),
            &[(key, ModifierValue::Permille(500))],
        );
        let d = sim.clock().date();
        w.execute(raid("AAA", id, "strait"), d).unwrap();
        sim.advance_days(&mut w, 1, None);
        let mut control = w.clone();
        economic_policy::set(&mut w, sim.clock().date(), true);
        let loot = w.trade_projection().nodes["strait"].privateer_income["AAA"];
        assert!(loot > control.trade_projection().nodes["strait"].privateer_income["AAA"]);
        sim.clone().advance_days(&mut control, 1, None);
        sim.advance_days(&mut w, 1, None);
        let posted = |game: &World| {
            game.country("AAA")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .trade
        };
        assert!(posted(&w) > posted(&control));
        eprintln!("{key:?} {}->{}", posted(&control), posted(&w));
        receipts.push(posted(&w));
    }
    assert_eq!(receipts[0], receipts[1]);
}
