// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    CasusBelli, GameDate, HistoricalWarGoal, Leader, LeaderHistory, LeaderKind, LedgerPageKind,
    LedgerPolicy, Money, NavalRules, OpeningWarSpec, QueryRequest, QueryResponse, ShipDefinition,
    ShipKind, SightDelta, Simulation, World, WorldChangeLog,
    query::LedgerPage,
    sync::{SeatFrame, SeatSyncTarget},
};
use augustus_eu4::{content::ContentStack, world::OpeningWorld};
use augustus_net::v4::codec::{
    WireDictionary, decode_baseline, decode_delta, encode_baseline, encode_delta,
};

fn opening() -> OpeningWorld {
    let stack = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None)
        .unwrap()
        .0
}

#[test]
fn explorer_follows_visible_fleet_and_expires_over_the_wire() {
    let game = opening();
    let date = game.start_date();
    let tomorrow = date.checked_add_days(1).unwrap();
    let ship = ShipDefinition {
        id: "swift".into(),
        kind: ShipKind::Light,
        dip_tech: 0,
        cost: Money::ONE,
        days: 1,
        sailors: 1,
        speed: Money::ONE,
        annual_maintenance: Money::ZERO,
        hull: 1,
        cannons: 1,
        trade_power: Money::ZERO,
    };
    let mut host = game.state().clone().with_naval_rules(NavalRules {
        ships: [(ship.id.clone(), ship)].into(),
        ports: [(5, 6)].into(),
        goods_naval_forcelimit: [("reed".into(), Money::from(2))].into(),
        ..Default::default()
    });
    host.spawn_scenario_fleets(Money::ONE, Money::ZERO, Money::ZERO, None);
    let leader = |name: &str, kind: LeaderKind| Leader {
        is_admiral: kind.is_naval(),
        personality: None,
        commissioned: Some(date),
        country: "ENG".into(),
        fire: 1,
        shock: 2,
        maneuver: 3,
        siege: 0,
        history: Some(LeaderHistory {
            name: name.into(),
            kind,
            since: Some(date),
            until: Some(tomorrow),
            personality: None,
            court_role: None,
        }),
    };
    host.install_opening_leaders(
        vec![
            leader("Reserve", LeaderKind::Admiral),
            leader("Skipper", LeaderKind::Explorer),
        ],
        date,
    );
    let (&fleet, row) = host.fleets().first_key_value().unwrap();
    let id = row.admiral.unwrap();
    let dict = WireDictionary::new(&host).unwrap();
    let frame = |date| SeatFrame {
        date,
        humans: &["ENG"],
        events: &[],
    };
    let visible = [0, 2, 2, 2, 1, 2, 1];
    let (own, _) =
        host.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &visible, frame(date));
    assert_eq!(own.initial.tables.generals.len(), 2);
    let (base, mut cursor) =
        host.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &visible, frame(date));
    let received = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
    let mut client = host.clone();
    client
        .apply_authoritative_baseline(&host, &received)
        .unwrap();
    assert_eq!(client.generals().len(), 1);
    assert_eq!(client.generals()[&id].kind(), LeaderKind::Explorer);
    assert_eq!(client.fleets()[&fleet].admiral, Some(id));
    assert!(client.fleets()[&fleet].explorer);

    let mut forged = received;
    let mut foreign = client.generals()[&id].clone();
    foreign.country = "FRA".into();
    forged.initial.tables.generals.insert(id, Some(foreign));
    assert!(client.apply_authoritative_baseline(&host, &forged).is_err());
    let mut forged = base;
    let mut invalid = row.clone();
    invalid.explorer = false;
    forged
        .initial
        .tables
        .fleets
        .insert(fleet, Some(invalid.clone()));
    assert!(client.apply_authoritative_baseline(&host, &forged).is_err());
    invalid.admiral = Some(0);
    forged.initial.tables.fleets.insert(fleet, Some(invalid));
    assert!(encode_baseline(&dict, &forged).is_err());

    for level in [1, 2] {
        let patch = host.extract_seat_delta(
            &mut cursor,
            frame(date),
            &WorldChangeLog::default(),
            Some(&SightDelta {
                revision: u64::from(level),
                changes: vec![(5, level)],
                discovered: vec![],
            }),
        );
        let received = decode_delta(&dict, &encode_delta(&dict, &patch).unwrap()).unwrap();
        let mut incomplete = received.clone();
        incomplete.tables.generals.clear();
        assert!(
            client
                .apply_authoritative_patch(&host, &incomplete)
                .is_err()
        );
        assert_eq!(client.fleets().contains_key(&fleet), level == 1);
        assert_eq!(client.generals().contains_key(&id), level == 1);
        client.apply_authoritative_patch(&host, &received).unwrap();
        assert_eq!(client.generals().contains_key(&id), level == 2);
        assert_eq!(client.fleets().contains_key(&fleet), level == 2);
    }

    let opening = host.clone();
    let advanced = Simulation::new(date).advance_days(&mut host, 1, Some("ENG"));
    assert_eq!(advanced.days, 1);
    let patch = host.extract_seat_delta(&mut cursor, frame(tomorrow), host.change_log(), None);
    let received = decode_delta(&dict, &encode_delta(&dict, &patch).unwrap()).unwrap();
    client
        .apply_authoritative_patch(&opening, &received)
        .unwrap();
    assert!(!client.generals().contains_key(&id));
    assert_eq!(client.fleets()[&fleet].admiral, None);
    assert!(!client.fleets()[&fleet].explorer);
}

fn war_ledger_province(
    host: &World,
    viewer: &SeatSyncTarget,
    states: &[u8],
    date: GameDate,
) -> u32 {
    let QueryResponse::LedgerPage(LedgerPage::Wars(rows)) = host.execute_query(
        viewer,
        states,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::LedgerPage {
            page: LedgerPageKind::Wars,
        },
    ) else {
        panic!("expected wars ledger");
    };
    rows[0].province
}

#[test]
fn historical_war_target_survives_baseline_and_rejects_unknown_province() {
    let game = opening();
    let date = game.start_date();
    let dict = WireDictionary::new(game.state()).unwrap();
    let mut rules = game.state().diplomacy_rules().clone();
    rules.war_goals.insert_goal(
        "take_province".into(),
        Some("take_province".into()),
        [None, None],
    );
    let opening = game.state().clone().with_diplomacy_rules(rules);
    let mut client = opening.clone();
    let observer = SeatSyncTarget::Observer { focus: None };
    for province in [4, 999] {
        let goal = HistoricalWarGoal {
            name: "Harbor".into(),
            goal: "take_province".into(),
            casus_belli: "harbor_claim".into(),
            country: Some("ENG".into()),
            province: Some(province),
        };
        let war = OpeningWarSpec {
            started_on: date,
            casus_belli: CasusBelli::NoCb,
            attackers: vec![("FRA".into(), date)],
            defenders: vec![("ENG".into(), date)],
        };
        let host = opening
            .clone()
            .with_historical_wars(vec![(war, Some(goal.clone()))], vec![]);
        let (base, _) = host.extract_seat_baseline(
            observer.clone(),
            &[0, 2, 2, 2, 0, 1, 1],
            SeatFrame {
                date,
                humans: &[],
                events: &[],
            },
        );
        let received = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
        let result = client.apply_authoritative_baseline(&opening, &received);
        if province == 4 {
            result.unwrap();
            let war = client.war_between("FRA", "ENG").unwrap();
            assert_eq!(war.historical_goal(), Some(&goal));
            assert_eq!(war_ledger_province(&host, &observer, &base.states, date), 4);
        } else {
            assert!(result.is_err());
            let war = client.war_between("FRA", "ENG").unwrap();
            assert_eq!(war.historical_goal().unwrap().province, Some(4));
        }
    }
}

#[test]
fn war_targets_follow_discovery_in_snapshots_deltas_and_ledger() {
    let game = opening();
    let date = game.start_date();
    let mut rules = game.state().diplomacy_rules().clone();
    rules
        .war_goals
        .insert_goal("harbor".into(), Some("take_province".into()), [None, None]);
    let cb = CasusBelli::Conquest { province: 4 };
    let war = OpeningWarSpec {
        started_on: date,
        casus_belli: cb,
        attackers: vec![("FRA".into(), date)],
        defenders: vec![("ENG".into(), date)],
    };
    let goal = HistoricalWarGoal {
        name: "Harbor".into(),
        goal: "harbor".into(),
        casus_belli: "harbor_claim".into(),
        country: Some("ENG".into()),
        province: Some(4),
    };
    let host = game
        .state()
        .clone()
        .with_diplomacy_rules(rules)
        .with_historical_wars(vec![(war, Some(goal.clone()))], vec![]);
    let dict = WireDictionary::new(&host).unwrap();
    let frame = || SeatFrame {
        date,
        humans: &[],
        events: &[],
    };
    let seat = SeatSyncTarget::Country("FRA".into());
    let mut states = [0, 2, 2, 2, 0, 0, 0];
    let (base, mut cursor) = host.extract_seat_baseline(seat.clone(), &states, frame());
    let received = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
    let mut client = host.clone();
    client
        .apply_authoritative_baseline(&host, &received)
        .unwrap();
    let hidden = client.war_between("FRA", "ENG").unwrap();
    assert_eq!(hidden.casus_belli(), CasusBelli::NoCb);
    let redacted = hidden.historical_goal().unwrap();
    assert_eq!(redacted.country, None);
    assert_eq!(redacted.province, None);

    let observer = SeatSyncTarget::Observer { focus: None };
    let (full, _) = host.extract_seat_baseline(observer, &states, frame());
    let mut forged = received;
    forged.initial.tables.wars = full.initial.tables.wars;
    assert!(client.apply_authoritative_baseline(&host, &forged).is_err());
    for (revision, province) in [(1, 5), (2, 4)] {
        states[province as usize] = 1;
        let patch = host.extract_seat_delta(
            &mut cursor,
            frame(),
            &WorldChangeLog::default(),
            Some(&SightDelta {
                revision,
                changes: vec![(province, 1)],
                discovered: vec![province],
            }),
        );
        let received = decode_delta(&dict, &encode_delta(&dict, &patch).unwrap()).unwrap();
        client.apply_authoritative_patch(&host, &received).unwrap();
        let war = client.war_between("FRA", "ENG").unwrap();
        assert_eq!(
            war.historical_goal().unwrap().country.as_deref(),
            Some("ENG")
        );
        if province == 5 {
            assert_eq!(war.casus_belli(), CasusBelli::NoCb);
            assert_eq!(war.historical_goal().unwrap().province, None);
            assert_eq!(war_ledger_province(&host, &seat, &states, date), 0);
        } else {
            assert_eq!(war.casus_belli(), cb);
            assert_eq!(war.historical_goal(), Some(&goal));
            assert_eq!(war_ledger_province(&host, &seat, &states, date), 4);
        }
    }
}

#[test]
fn privateer_orders_round_trip_and_invalid_destinations_do_not_apply() {
    use augustus_core::{Command, FleetMission, PrivateeringRules, TradeGraph, TradeNode};
    let game = opening();
    let date = game.start_date();
    let mut economy = game.state().economy_rules().clone();
    economy.privateering = Some(PrivateeringRules {
        power: Money::ONE,
        monopoly: Money::ZERO,
        collection: Money::ONE,
        truce_threshold: Money::ONE,
    });
    let ship = ShipDefinition {
        id: "brig".into(),
        kind: ShipKind::Light,
        dip_tech: 0,
        cost: Money::ONE,
        days: 1,
        sailors: 1,
        speed: Money::ONE,
        annual_maintenance: Money::ZERO,
        hull: 1,
        cannons: 1,
        trade_power: Money::ONE,
    };
    let mut host = game
        .state()
        .clone()
        .with_economy_rules(economy)
        .with_trade_graph(
            TradeGraph::new(
                [(
                    "sound".into(),
                    TradeNode {
                        members: [5].into(),
                        ..Default::default()
                    },
                )]
                .into(),
            )
            .unwrap(),
        )
        .with_naval_rules(NavalRules {
            ships: [(ship.id.clone(), ship)].into(),
            ports: [(5, 6)].into(),
            sea_edges: [(6, Default::default())].into(),
            goods_naval_forcelimit: [("reed".into(), Money::TWO)].into(),
            ..Default::default()
        });
    host.spawn_scenario_fleets(Money::ONE, Money::ZERO, Money::ZERO, None);
    let fleet_id = *host.fleets().keys().next().unwrap();
    let opening = host.clone();
    let dict = WireDictionary::new(&host).unwrap();
    let frame = || SeatFrame {
        date,
        humans: &["ENG"],
        events: &[],
    };
    host.execute(
        Command::AssignFleetPrivateer {
            country: "ENG".into(),
            fleet_id,
            node_id: "sound".into(),
        },
        date,
    )
    .unwrap();
    let (base, mut cursor) =
        host.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &[2; 7], frame());
    let mut received = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
    let mut client = opening.clone();
    client
        .apply_authoritative_baseline(&opening, &received)
        .unwrap();
    assert_eq!(
        client.fleets()[&fleet_id].mission,
        Some(FleetMission::Privateer {
            node_id: "sound".into()
        })
    );
    received
        .initial
        .tables
        .fleets
        .get_mut(&fleet_id)
        .unwrap()
        .as_mut()
        .unwrap()
        .mission = Some(FleetMission::Privateer {
        node_id: "missing".into(),
    });
    assert!(
        client
            .apply_authoritative_baseline(&opening, &received)
            .is_err()
    );
    host.execute(
        Command::CancelFleetMission {
            country: "ENG".into(),
            fleet_id,
        },
        date,
    )
    .unwrap();
    let delta = host.extract_seat_delta(&mut cursor, frame(), host.change_log(), None);
    let patch = decode_delta(&dict, &encode_delta(&dict, &delta).unwrap()).unwrap();
    client.apply_authoritative_patch(&opening, &patch).unwrap();
    assert!(client.fleets()[&fleet_id].mission.is_none());
}
