// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    DynamicCountryKind, DynamicCountryMeta, EventKind, GameDate, Money, TradeGraph, TradeNode,
    sync::{
        AdministrationSummary, AuthoritativeDelta, CelestialSyncSeat, CelestialSyncState,
        ProvinceSyncPatch, SeatSyncTarget, SyncEvent, VisibleCoreLevel,
    },
};
use augustus_eu4::{content::ContentStack, world::OpeningWorld};
use augustus_net::v4::{
    V4Link,
    coalesce::{ClientSyncQueue, CoalescedDelta},
    codec::{self, ExtensionCatalog, WireDictionary, decode_delta, encode_delta},
    wire::{ClockState, Frame},
};
use std::{
    net::{TcpListener, TcpStream},
    time::Duration,
};

fn dictionary() -> WireDictionary {
    let stack = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let game = OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None)
        .unwrap()
        .0;
    let graph = TradeGraph::new(
        [(
            "port".into(),
            TradeNode {
                members: [2].into(),
                ..Default::default()
            },
        )]
        .into(),
    )
    .unwrap();
    WireDictionary::with_extensions(
        &game.state().clone().with_trade_graph(graph),
        ExtensionCatalog {
            regions: ["coast".into(), "isles".into()].into(),
            areas: ["bay".into()].into(),
            investments: ["dock".into(), "wharf".into()].into(),
            policies: ["harbour".into()].into(),
        },
    )
    .unwrap()
}

fn delta() -> AuthoritativeDelta {
    AuthoritativeDelta {
        target: SeatSyncTarget::Country("FRA".into()),
        date: GameDate::new(1444, 11, 11).unwrap(),
        month_ticked: false,
        visibility: vec![],
        provinces: Default::default(),
        province_progress: Default::default(),
        countries: Default::default(),
        forgotten: Default::default(),
        bankrupt_until: Default::default(),
        own: None,
        budget: None,
        monthly_power: None,
        tables: Default::default(),
        lists: Default::default(),
        events: vec![],
    }
}

fn raw(dict: &WireDictionary, d: &AuthoritativeDelta) -> Vec<u8> {
    codec::expand(&encode_delta(dict, d).unwrap(), codec::MAX_FRAME).unwrap()
}

const FLAGS: usize = 7; // country target, dictionary index, year, month, day

#[test]
fn optional_groups_preserve_legacy_lists_events_and_province_markers() {
    let dict = dictionary();
    let mut d = delta();
    let legacy = raw(&dict, &d);
    d.extensions_mut();
    assert_eq!(raw(&dict, &d), legacy);
    assert_eq!(legacy[FLAGS], 0);
    assert_eq!(&legacy[legacy.len() - 5..], &[0; 5]);

    for marker in [None, Some(false), Some(true)] {
        d.provinces.insert(
            2,
            ProvinceSyncPatch {
                trade_company_member: marker,
                ..Default::default()
            },
        );
        let bytes = raw(&dict, &d);
        let mask = u32::from_le_bytes(bytes[14..18].try_into().unwrap());
        assert_eq!(mask, if marker.is_some() { 1 << 22 } else { 0 });
        assert_eq!(
            decode_delta(&dict, &encode_delta(&dict, &d).unwrap())
                .unwrap()
                .provinces,
            d.provinces
        );
    }
    d.lists.celestial_state = Some(CelestialSyncState {
        seat: CelestialSyncSeat::Vacant,
        ..Default::default()
    });
    let late = raw(&dict, &d);
    let offset = late.len() - 1;
    let e = d.extensions_mut();
    e.company_regions.insert("coast".into(), Some(2));
    e.investments
        .insert("bay".into(), Some(["dock".into(), "wharf".into()].into()));
    e.node_policies
        .insert("port".into(), Some("harbour".into()));
    e.invalidated_provinces.extend([1, 2]);
    e.administration = Some(AdministrationSummary {
        capacity_milli: 100_000,
        used_milli: 82_500,
        state_maintenance: Money::new(125, 2),
    });
    e.core_levels
        .extend([(1, None), (2, Some(VisibleCoreLevel::Full))]);
    e.administration_version = Some(128);
    e.state_land.extend([(1, None), (2, Some(true))]);
    e.army_tradition_milli = Some(0);
    e.navy_tradition_milli = Some(50_000);
    e.action_version = Some(u64::MAX);
    e.propagation.insert("port".into(), Some(true));
    e.military_intel.extend([(1, Some(0)), (2, None)]);
    e.covert_effects
        .extend([(1, Some(GameDate::new(1500, 1, 1).unwrap())), (2, None)]);
    d.events.push(SyncEvent {
        seq: 1,
        date: d.date,
        kind: EventKind::CoreCompleted {
            country: "FRA".into(),
            province: 2,
        },
    });
    let bytes = raw(&dict, &d);
    assert_eq!(bytes[FLAGS], 1 << 6);
    assert_eq!(&bytes[FLAGS + 1..offset], &late[FLAGS + 1..offset]);
    assert_eq!(&bytes[offset..offset + 6], &[3, 1, 15, 0, 0, 0]);
    assert_eq!(
        decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap(),
        d
    );

    d.lists.dynamic_countries = Some(
        [(
            "C00".into(),
            DynamicCountryMeta {
                kind: DynamicCountryKind::ColonialNation,
                parent_tag: "FRA".into(),
                colonial_region: "coast".into(),
                color_rgb: [2, 3, 4],
                name_key: "new_port".into(),
                founded_on: d.date,
            },
        )]
        .into(),
    );
    d.provinces.get_mut(&2).unwrap().owner = Some(Some("C00".into()));
    let early = raw(&dict, &d);
    assert_eq!(early[FLAGS], (1 << 6) | (1 << 3));
    assert_eq!(&early[10..14], &((1u32 << 31) | (1 << 27)).to_le_bytes());
    assert!(early.ends_with(&bytes[offset..]));
    assert_eq!(
        decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap(),
        d
    );
    d.target = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    assert!(encode_delta(&dict, &d).is_err());
}

#[test]
fn extension_decoder_accepts_canonical_groups_only() {
    let dict = dictionary();
    let mut prefix = raw(&dict, &delta());
    prefix.pop(); // replace just the event count with extensions and the event count
    prefix[FLAGS] = 1 << 6;
    let decode = |suffix: &[u8]| {
        let bytes = [prefix.as_slice(), suffix].concat();
        decode_delta(&dict, &codec::compress(&bytes, codec::MAX_FRAME).unwrap())
    };
    let admin = [2, 4, 0, 0, 0, 1, 42];
    let action = [3, 4, 0, 0, 0, 1, 43];
    let pair = |a: &[u8], b: &[u8]| [&[2], a, b, &[0]].concat();
    let valid = pair(&admin, &action);
    let d = decode(&valid).unwrap();
    assert_eq!(d.extensions().unwrap().administration_version, Some(42));
    assert_eq!(d.extensions().unwrap().action_version, Some(43));
    assert!(decode(&pair(&action, &admin)).is_err(), "descending groups");
    assert!(decode(&pair(&admin, &admin)).is_err(), "duplicate group");
    for end in 0..valid.len() {
        assert!(decode(&valid[..end]).is_err(), "truncated at {end}");
    }
    let bad: &[(&str, &[u8])] = &[
        ("empty section", &[0, 0]),
        ("unknown G8 bit", &[1, 8, 32, 0, 0, 0, 1, 42, 0]),
        ("unknown G9 bit", &[1, 9, 8, 0, 0, 0, 1, 42, 0]),
        ("unknown group", &[1, 11, 4, 0, 0, 0, 1, 42, 0]),
        ("zero mask", &[1, 2, 0, 0, 0, 0, 0]),
        ("malformed state row", &[1, 2, 8, 0, 0, 0, 1, 42, 0]),
        ("unassigned bit", &[1, 2, 16, 0, 0, 0, 1, 42, 0]),
        ("oversized payload", &[1, 2, 4, 0, 0, 0, 127, 42, 0]),
        ("empty payload", &[1, 2, 4, 0, 0, 0, 0, 0]),
        ("payload suffix", &[1, 2, 4, 0, 0, 0, 2, 42, 0, 0]),
        ("frame suffix", &[1, 2, 4, 0, 0, 0, 1, 42, 0, 0]),
        ("overlong count", &[129, 0, 2, 4, 0, 0, 0, 1, 42, 0]),
        ("overlong group", &[1, 130, 0, 4, 0, 0, 0, 1, 42, 0]),
        ("overlong length", &[1, 2, 4, 0, 0, 0, 129, 0, 42, 0]),
        ("overlong value", &[1, 2, 4, 0, 0, 0, 2, 170, 0, 0]),
        ("empty rows", &[1, 2, 2, 0, 0, 0, 1, 0, 0]),
        ("unordered keys", &[1, 2, 2, 0, 0, 0, 5, 2, 2, 0, 1, 0, 0]),
        ("duplicate key", &[1, 2, 2, 0, 0, 0, 5, 2, 1, 0, 1, 0, 0]),
        ("unknown operation", &[1, 2, 2, 0, 0, 0, 3, 1, 1, 2, 0]),
        ("unknown province", &[1, 2, 2, 0, 0, 0, 3, 1, 99, 0, 0]),
    ];
    for (reason, suffix) in bad {
        assert!(decode(suffix).is_err(), "{reason}");
    }
    let mut bytes = raw(&dict, &d);
    bytes[FLAGS] |= 1 << 7;
    assert!(decode_delta(&dict, &codec::compress(&bytes, codec::MAX_FRAME).unwrap()).is_err());

    let mut trade = delta();
    trade
        .extensions_mut()
        .node_policies
        .insert("port".into(), Some("harbour".into()));
    let mut bytes = raw(&dict, &trade);
    let end = bytes.len() - 1;
    let node = [bytes[end - 5], bytes[end - 4]];
    bytes[end - 2..end].copy_from_slice(&node);
    assert!(decode_delta(&dict, &codec::compress(&bytes, codec::MAX_FRAME).unwrap()).is_err());
    trade
        .extensions_mut()
        .node_policies
        .insert("port".into(), Some("dock".into()));
    assert!(encode_delta(&dict, &trade).is_err());
}

#[test]
fn slow_seat_sends_only_known_removals_and_discards_revoked_details() {
    let dict = dictionary();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let link = V4Link::new(listener.accept().unwrap().0, true).unwrap();
    let clock = ClockState {
        paused: false,
        speed: 1,
    };
    let receive = |tick| {
        let Frame::StateDelta {
            server_tick, data, ..
        } = Frame::read(&client).unwrap()
        else {
            panic!("expected a state delta");
        };
        assert_eq!(server_tick, tick);
        decode_delta(&dict, &data).unwrap()
    };
    let send =
        |q: &mut ClientSyncQueue, tick, d| q.push(tick, clock, d, &dict, &link, None).unwrap();
    let mut q = ClientSyncQueue::default();
    let mut known = delta();
    known.provinces.entry(1).or_default().trade_company_member = Some(true);
    known
        .extensions_mut()
        .company_regions
        .insert("coast".into(), Some(1));
    known
        .extensions_mut()
        .core_levels
        .insert(1, Some(VisibleCoreLevel::Full));
    known.extensions_mut().state_land.insert(1, Some(true));
    assert!(!send(&mut q, 1, known.clone()));
    assert_eq!(receive(1), known);
    let mut dim = delta();
    dim.visibility.push((1, 1));
    assert!(!send(&mut q, 2, dim));
    assert_eq!(receive(2).provinces[&1].trade_company_member, Some(false));

    // Both slots occupied. Only coast and core 1 have been sent before this batch.
    let mut a = delta();
    a.extensions_mut()
        .company_regions
        .extend([("coast".into(), Some(2)), ("isles".into(), Some(1))]);
    a.extensions_mut().invalidated_provinces.extend([1, 2]);
    a.extensions_mut().state_land.insert(2, Some(true));
    a.extensions_mut()
        .core_levels
        .insert(2, Some(VisibleCoreLevel::Territorial));
    a.provinces.entry(2).or_default().trade_company_member = Some(true);
    let mut b = delta();
    b.extensions_mut()
        .company_regions
        .extend([("coast".into(), Some(3)), ("isles".into(), Some(2))]);
    b.extensions_mut().invalidated_provinces.extend([2, 3]);
    b.extensions_mut()
        .core_levels
        .insert(2, Some(VisibleCoreLevel::Full));
    b.visibility.push((2, 1));
    let mut clear = delta();
    clear
        .extensions_mut()
        .company_regions
        .extend([("coast".into(), None), ("isles".into(), None)]);
    clear.visibility.extend([(1, 0), (2, 0)]);

    let mut standalone = CoalescedDelta {
        server_tick: 3,
        clock,
        delta: a.clone(),
    };
    standalone.merge(b.clone());
    assert_eq!(
        standalone.delta.provinces[&2].trade_company_member,
        Some(false)
    );
    assert_eq!(
        standalone.delta.extensions().unwrap().invalidated_provinces,
        [1, 2, 3].into()
    );
    assert_eq!(
        standalone.delta.extensions().unwrap().company_regions["isles"],
        Some(2)
    );
    standalone.merge(clear.clone());
    assert!(
        standalone
            .delta
            .extensions()
            .unwrap()
            .company_regions
            .is_empty()
    );

    assert!(!send(&mut q, 3, a.clone()));
    assert!(!send(&mut q, 4, b));
    assert!(!send(&mut q, 5, clear));
    assert!(q.ack(1, false, &dict, &link).unwrap());
    let final_delta = receive(5);
    let mut expected = delta();
    expected.visibility.extend([(1, 0), (2, 0)]);
    expected
        .extensions_mut()
        .company_regions
        .insert("coast".into(), None);
    expected.extensions_mut().core_levels.insert(1, None);
    expected.extensions_mut().state_land.insert(1, None);
    expected.extensions_mut().invalidated_provinces.insert(3);
    assert_eq!(
        final_delta, expected,
        "hidden keys and superseded values must not reach TCP"
    );

    assert!(!send(&mut q, 6, a));
    let mut other = delta();
    other.target = SeatSyncTarget::Country("ENG".into());
    assert!(send(&mut q, 7, other));
    assert!(q.ack(2, false, &dict, &link).unwrap());
    assert_eq!(
        q.in_flight(),
        1,
        "late ACK must not release the old seat's pending rows"
    );
    q.begin(8, None);
    assert!(q.ack(8, true, &dict, &link).unwrap());
    assert!(!send(&mut q, 9, expected));
    assert!(receive(9).extensions().unwrap().company_regions.is_empty());
}

#[test]
fn current_protocol_preserves_nonzero_state_bills_and_company_only_changes() {
    assert_eq!(augustus_core::lockstep::PROTOCOL_VERSION, 78);
    assert_eq!(augustus_core::lockstep::RULES_VERSION, 77);
    let stack = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let (game, _) = OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None).unwrap();
    let mut d = delta();
    let mut budget = game.state().country_monthly_budget("FRA").unwrap();
    budget.state_maintenance = Money::new(12345, 3);
    budget.colony_maintenance = Money::new(6792, 3);
    d.budget = Some(budget);
    d.own.get_or_insert_default().merchant_journeys = Some(vec![augustus_core::MerchantJourney {
        travel: augustus_core::TimedTask::new(d.date, d.date.checked_add_days(3).unwrap()).unwrap(),
        route: augustus_core::MerchantRoute::Returning { from: "bay".into() },
    }]);
    d.provinces.entry(2).or_default().trade_company_member = Some(true);
    d.extensions_mut()
        .company_regions
        .insert("isles".into(), Some(1));
    d.extensions_mut().invalidated_provinces.insert(2);
    d.extensions_mut().administration_version = Some(1);
    d.extensions_mut()
        .core_levels
        .insert(2, Some(VisibleCoreLevel::Territorial));
    let dict = dictionary();
    assert_eq!(
        decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap(),
        d
    );
}

#[test]
fn spy_slots_survive_v4_and_pending_posts_are_replaced_on_revocation() {
    use augustus_core::{
        DiplomatPool, SpyAssignment, SpyMission,
        sync::{AuthoritativeBaseline, SpySlots},
    };
    let dict = dictionary();
    let mut order = delta();
    order.lists.diplomats = Some(Some(DiplomatPool::default()));
    order.lists.own_spy_slots = Some(SpySlots {
        actor: "FRA".into(),
        revision: 1,
        assignments: vec![(
            1,
            SpyAssignment {
                target: "ENG".into(),
                mission: SpyMission::BuildSpyNetwork,
                started_on: order.date,
            },
        )],
    });
    let base = AuthoritativeBaseline {
        states: vec![0, 2, 1],
        initial: order.clone(),
    };
    let bytes = codec::encode_baseline(&dict, &base).unwrap();
    assert_eq!(codec::decode_baseline(&dict, &bytes).unwrap(), base);
    let bytes = encode_delta(&dict, &order).unwrap();
    assert_eq!(decode_delta(&dict, &bytes).unwrap(), order);
    let mut forged = codec::expand(&bytes, codec::MAX_FRAME).unwrap();
    forged[0] = 2; // Country(FRA) -> Observer { focus: Some(FRA) }
    assert!(decode_delta(&dict, &codec::compress(&forged, codec::MAX_FRAME).unwrap()).is_err());
    let mut other = order.clone();
    other.target = SeatSyncTarget::Country("ENG".into());
    assert!(encode_delta(&dict, &other).is_err());

    let mut pending = CoalescedDelta {
        server_tick: 1,
        clock: ClockState {
            paused: true,
            speed: 1,
        },
        delta: order,
    };
    let mut revoke = delta();
    revoke.lists.diplomats = Some(None);
    revoke.lists.own_spy_slots = Some(SpySlots {
        actor: "FRA".into(),
        revision: 2,
        assignments: vec![],
    });
    pending.merge(revoke.clone());
    let bytes = encode_delta(&dict, &pending.delta).unwrap();
    assert_eq!(decode_delta(&dict, &bytes).unwrap(), revoke);
}

#[test]
fn f12_groups_send_five_alone_merge_remove_and_forget_previous_seat() {
    use augustus_core::sync::{GreatPowerBadge, GreatPowerDetail, SeatFrame};
    let dict = dictionary();
    let mut d = delta();
    let date = d.date;
    let e = d.extensions_mut();
    e.great_powers.insert(
        "FRA".into(),
        Some(GreatPowerBadge {
            generation: 2,
            rank: Some(1),
            grace: false,
        }),
    );
    e.own_great_power.insert(
        "FRA".into(),
        Some(GreatPowerDetail {
            generation: 2,
            rank: Some(1),
            score: u128::from(u64::MAX) + 1,
            expires_on: None,
        }),
    );
    e.great_powers_version = Some(3);
    let raw_bytes = raw(&dict, &d);
    let offset = raw(&dict, &delta()).len() - 1;
    assert_eq!(&raw_bytes[offset..offset + 6], &[1, 5, 7, 0, 0, 0]);
    let roundtrip =
        |d: &AuthoritativeDelta| decode_delta(&dict, &encode_delta(&dict, d).unwrap()).unwrap();
    assert_eq!(roundtrip(&d), d);
    let mut other = d.clone();
    other.target = SeatSyncTarget::Country("ENG".into());
    assert!(encode_delta(&dict, &other).is_err());
    let mut pending = CoalescedDelta {
        server_tick: 1,
        clock: ClockState {
            paused: true,
            speed: 1,
        },
        delta: d,
    };
    let mut remove = delta();
    let e = remove.extensions_mut();
    e.great_powers.insert("FRA".into(), None);
    e.own_great_power.insert("FRA".into(), None);
    e.great_powers_version = Some(4);
    e.administration_version = Some(17);
    assert_eq!(roundtrip(&remove), remove);
    pending.merge(remove);
    let e = pending.delta.extensions().unwrap();
    assert!(e.great_powers.is_empty() && e.own_great_power.is_empty());
    assert_eq!(
        (e.great_powers_version, e.administration_version),
        (Some(4), Some(17))
    );

    let stack = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let world = OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None)
        .unwrap()
        .0
        .into_world()
        .with_great_powers(Default::default(), vec![], date);
    let visible = vec![2; world.provinces().keys().next_back().copied().unwrap() as usize + 1];
    let frame = |humans| SeatFrame {
        date,
        humans,
        events: &[],
    };
    let (first, mut cursor) =
        world.extract_seat_baseline(delta().target, &visible, frame(&["FRA"]));
    let mut shadow = world.clone();
    shadow.apply_authoritative_baseline(&world, &first).unwrap();
    assert!(shadow.projected_great_power("FRA").is_some());
    let revoke = world.extract_seat_delta(&mut cursor, frame(&[]), &Default::default(), None);
    assert_eq!(revoke.extensions().unwrap().own_great_power["FRA"], None);
    shadow
        .apply_authoritative_patch(&world, &roundtrip(&revoke))
        .unwrap();
    assert!(shadow.projected_great_power("FRA").is_none());
    shadow.apply_authoritative_baseline(&world, &first).unwrap();
    let (observer, _) = world.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &visible,
        frame(&["FRA"]),
    );
    assert!(
        observer
            .initial
            .extensions()
            .unwrap()
            .own_great_power
            .is_empty()
    );
    shadow
        .apply_authoritative_baseline(&world, &observer)
        .unwrap();
    assert!(shadow.projected_great_power("FRA").is_none());
    assert_eq!(shadow.is_great_power("FRA"), Some(true));
}

#[test]
#[ignore = "requires local EU4 1.37.5 with the selected expansions"]
fn release_20_explicit_trade_and_espionage_room() {
    use augustus_core::{
        Command, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation,
        espionage::{CovertKind, CovertSelection},
        sync::SeatFrame,
    };
    use augustus_eu4::assets::dlc::{RulesSelection, assemble_rules, rule_packs};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let names = [
        "Dharma",
        "Cradle of Civilization",
        "Wealth of Nations",
        "Mandate of Heaven",
    ];
    let dlcs: Vec<_> = rule_packs(&root)
        .unwrap()
        .into_iter()
        .filter(|p| names.contains(&p.name.trim_start_matches("Expansion - ")))
        .map(|p| p.id)
        .collect();
    assert_eq!(dlcs.len(), names.len());
    let rules = assemble_rules(
        &root,
        &Default::default(),
        RulesSelection {
            dlcs,
            ..Default::default()
        },
    )
    .unwrap();
    let game = rules.opening(Some("1444.11.11"), None, None).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    use augustus_core::espionage::CovertWarGoal as Goal;
    let treaties = &w.diplomacy_rules().covert;
    assert_eq!(treaties.goals.len(), 6);
    for goal in Goal::ALL {
        let rule = &treaties.goals[goal.reason()];
        assert_eq!(rule.name, goal.war_goal());
        assert_eq!(
            rule.options,
            goal.attacker_terms()
                .iter()
                .map(|t| t.to_string())
                .collect()
        );
        assert!(rule.defender_options.contains("po_demand_provinces"));
    }
    let embargo = &treaties.goals[Goal::BlockadePorts.reason()];
    assert!(embargo.disabled.contains("po_demand_provinces"));
    assert_eq!(embargo.trade_cost_permille, 500);
    assert!(
        treaties.goals[Goal::EstablishEyalet.reason()]
            .required_for_land
            .contains("po_establish_eyalet")
    );
    assert!(
        treaties.goals[Goal::ForceTributary.reason()]
            .required_for_land
            .contains("po_subjugate_tributary_state")
    );
    assert_eq!(
        treaties.goals[Goal::SpyDiscovered.reason()].cost_permille,
        750
    );
    assert_eq!(
        treaties.goals[Goal::SpreadFaith.reason()].cost_permille,
        250
    );
    assert_eq!(
        (treaties.eyalet_permille, treaties.eyalet_cap_milli),
        (750, 60000)
    );
    assert_eq!(
        (treaties.tributary_cap_milli, treaties.enforce_milli),
        (80000, 50000)
    );
    assert_eq!(w.trade_company_rules().investments.len(), 15);
    assert!(w.trade_company_rules().enabled);
    assert_eq!(w.trading_policy_rules().policies.len(), 9);
    assert!(w.script_catalog().faith_rules.propagate_religion.is_some());
    assert!(w.covert_unlocked("FRA", "may_fabricate_claims"));
    let expected = w
        .quote_covert(
            "FRA",
            "ENG",
            CovertKind::StartNetwork,
            CovertSelection::None,
            date,
        )
        .unwrap()
        .confirmation();
    w.execute(
        Command::StartSpyNetwork {
            country: "FRA".into(),
            expected,
        },
        date,
    )
    .unwrap();
    let save = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        rules_selection: rules.selection.clone(),
        module_id: "eu4".into(),
        content_root: "eu4".into(),
        opening_date: date,
        debug_tainted: false,
        game: SavedGame::capture(&w, &Simulation::new(date), "FRA"),
    };
    let encoded = SaveCodec::encode_json(&save).unwrap();
    let loaded = SaveCodec::decode_current_json(&encoded)
        .unwrap()
        .game
        .restore(game.state())
        .unwrap()
        .world;
    assert_eq!(
        loaded.capture_trading_policies(),
        w.capture_trading_policies()
    );
    assert_eq!(
        serde_json::json!(loaded.capture_espionage()),
        serde_json::json!(w.capture_espionage())
    );
    let vis = loaded.visibility_for(Some("FRA"));
    let (base, _) = loaded.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &vis,
        SeatFrame {
            date,
            humans: &["FRA"],
            events: &[],
        },
    );
    let dict = WireDictionary::new(game.state()).unwrap();
    let bytes = codec::encode_baseline(&dict, &base).unwrap();
    let mut client = game.state().clone();
    client
        .apply_authoritative_baseline(
            game.state(),
            &codec::decode_baseline(&dict, &bytes).unwrap(),
        )
        .unwrap();
    assert_eq!(
        client.diplomacy().diplomat_pool("FRA").spy_tasks(),
        loaded.diplomacy().diplomat_pool("FRA").spy_tasks()
    );
    let private = client.capture_espionage();
    assert_eq!(private.assignments.len(), 1);
    assert!(private.networks.is_empty() && private.operations.is_empty());
}

#[test]
fn protocol_20_treaty_truce_roundtrip_and_unrelated_recipient_rejection() {
    let dict = dictionary();
    let mut d = delta();
    let truce = |tag: &str| {
        serde_json::from_value::<augustus_core::Truce>(serde_json::json!({
            "countries":["ENG","FRA"], "until":GameDate::new(1500,1,1).unwrap(),
            "trade":{"recipient":tag, "share_permille":500, "steer":true}
        }))
        .unwrap()
    };
    d.lists.truces = Some(vec![truce("FRA")]);
    assert_eq!(
        decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap(),
        d
    );
    d.lists.truces = Some(vec![truce("CAS")]);
    assert!(encode_delta(&dict, &d).is_err());
}

#[test]
fn protocol_20_preserves_each_special_term_and_its_confirmation() {
    use augustus_core::{
        Command, CovertPeaceOrder, CovertTerm as T, espionage::CovertWarGoal as Goal,
        lockstep::Proposal, query::OwnedPeaceTerms,
    };
    use augustus_net::v4::wire::Message;
    for (goal, term) in [
        (
            Goal::EnforceRebelDemands { faction: 9 },
            T::EnforceRebelDemands { faction: 9 },
        ),
        (Goal::ForceTributary, T::ForceTributary),
        (Goal::EstablishEyalet, T::EstablishEyalet),
        (Goal::SpreadFaith, T::ChangeReligion),
        (Goal::SpreadFaith, T::ChangeCulture),
        (Goal::SpreadFaith, T::ChangeRelatedCulture),
        (
            Goal::SpreadFaith,
            T::ReleaseVassal {
                subject: "CAS".into(),
            },
        ),
        (Goal::BlockadePorts, T::TransferTrade),
        (Goal::BlockadePorts, T::SteerTrade),
        (Goal::SpyDiscovered, T::ConcedeDefeat),
        (Goal::SpyDiscovered, T::RevokeCore { province: 5 }),
    ] {
        let expected = CovertPeaceOrder {
            proposer: "FRA".into(),
            target: "ENG".into(),
            war_id: 1,
            goal,
            date: delta().date,
            terms: OwnedPeaceTerms {
                covert: vec![term],
                ..Default::default()
            },
            score_milli: 12450,
            cost_milli: 9750,
            support: matches!(goal, Goal::EnforceRebelDemands { .. }).then_some(27),
            religions: [Some("a".into()), Some("b".into())],
            cultures: [None, None],
            governments: [None, None],
            capitals: [Some(1), Some(2)],
            founded: [None, None],
        };
        let proposal = Proposal {
            generation: 3,
            seat: 1,
            sequence: 20,
            command: Command::ConcludeCovertPeace {
                proposer: "FRA".into(),
                expected: Box::new(expected),
            },
        };
        let mut data = Vec::new();
        Frame::from(Message::SubmitCommand(proposal.clone()))
            .write(&mut data)
            .unwrap();
        let Frame::Control(message) = Frame::read(data.as_slice()).unwrap() else {
            panic!("expected a control frame")
        };
        let Message::SubmitCommand(decoded) = *message else {
            panic!("expected a submitted peace order")
        };
        assert_eq!(decoded, proposal);
    }
}

#[test]
fn f42_privacy_group_four_and_independent_province_bits() {
    use augustus_core::sync::{ArmyTraining, AuthorityView, GuardCapacity, RevolutionMarker};
    let dict = dictionary();
    let mut d = delta();
    let p = d.provinces.entry(2).or_default();
    p.trade_company_member = Some(false);
    p.revolution = Some(RevolutionMarker {
        center: true,
        spreading: false,
        present: true,
    });
    let e = d.extensions_mut();
    e.revolution_target.insert("FRA".into(), Some(1));
    e.authority.insert(
        "FRA".into(),
        Some(AuthorityView {
            zeal: true,
            value: 91000,
            maximum: 100000,
            professionalism: 5000,
        }),
    );
    e.revolution_progress.insert(2, Some(99000));
    e.revolution_version = Some(7);
    e.guard_capacity.insert(
        "FRA".into(),
        Some(GuardCapacity {
            cap: 3,
            serving: 1,
            queued: 1,
        }),
    );
    e.army_training.insert(
        12,
        Some(ArmyTraining {
            drilling: true,
            average: 43000,
            can_toggle: true,
        }),
    );
    e.french_events.insert(35, Some(true));
    assert!(!e.permits_target(&SeatSyncTarget::Observer {
        focus: Some("FRA".into())
    }));
    let bytes = encode_delta(&dict, &d).unwrap();
    assert_eq!(decode_delta(&dict, &bytes).unwrap(), d);
}

#[test]
fn m7_g6_wire_and_slow_seat_revoke_hidden_rows() {
    let dict = dictionary();
    let mut d = delta();
    let e = d.extensions_mut();
    e.rivals.insert("FRA".into(), Some(vec!["ENG".into()]));
    e.embargoes = e.rivals.clone();
    e.power_projection.insert(
        "ENG".into(),
        Some(augustus_core::sync::ProjectionBadge::new(50)),
    );
    e.rivalry_quote_version.insert("FRA".into(), Some(1));
    e.projection_version.insert("FRA".into(), Some(2));
    e.trade_centers.insert(2, Some(3));
    e.independent_ports.insert("FRA".into(), Some(1));
    let offset = raw(&dict, &delta()).len() - 1;
    assert_eq!(&raw(&dict, &d)[offset..offset + 6], &[1, 6, 127, 0, 0, 0]);
    assert_eq!(
        decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap(),
        d
    );
    let mut observer = d.clone();
    observer.target = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    assert!(encode_delta(&dict, &observer).is_err());
    let mut other = d.clone();
    other.target = SeatSyncTarget::Country("ENG".into());
    assert!(encode_delta(&dict, &other).is_err());
    let mut pending = CoalescedDelta {
        server_tick: 1,
        clock: ClockState {
            paused: true,
            speed: 1,
        },
        delta: d,
    };
    let mut revoke = delta();
    revoke.forgotten.insert("ENG".into());
    revoke.visibility.push((2, 0));
    revoke
        .extensions_mut()
        .projection_version
        .insert("FRA".into(), Some(3));
    pending.merge(revoke);
    let e = pending.delta.extensions().unwrap();
    assert!(
        e.rivals.is_empty()
            && e.embargoes.is_empty()
            && e.power_projection.is_empty()
            && e.trade_centers.is_empty()
    );
    assert_eq!(e.projection_version["FRA"], Some(3));
    assert_eq!(
        decode_delta(&dict, &encode_delta(&dict, &pending.delta).unwrap()).unwrap(),
        pending.delta
    );
}

#[test]
fn m7_g7_wire_private_rows_and_slow_revocation() {
    let dict = dictionary();
    let mut d = delta();
    let e = d.extensions_mut();
    e.mercenary_units.insert(5, Some(1));
    e.commanders.insert(10, Some((3, 1)));
    e.blockade_coverage.insert(2, Some(50));
    e.mercenary_reserves.insert(5, Some(1500));
    e.mercenary_quote_version.insert("FRA".into(), Some(1));
    e.assignment_version.insert("FRA".into(), Some(1));
    e.port_devastation.insert(2, Some(25));
    e.devastation_units.insert(2, Some(Money::new(3001, 3)));
    e.devastation_goods.insert(2, Some(-5));
    e.prosperous_goods.insert(2, Some(true));
    let offset = raw(&dict, &delta()).len() - 1;
    assert_eq!(&raw(&dict, &d)[offset..offset + 6], &[1, 7, 255, 3, 0, 0]);
    assert_eq!(
        decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap(),
        d
    );
    let mut obs = d.clone();
    obs.target = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    assert!(encode_delta(&dict, &obs).is_err());
    let mut pending = CoalescedDelta {
        server_tick: 1,
        clock: ClockState {
            paused: true,
            speed: 1,
        },
        delta: d,
    };
    let mut revoke = delta();
    revoke.visibility.push((2, 0));
    let e = revoke.extensions_mut();
    e.mercenary_units.insert(5, None);
    e.commanders.insert(10, None);
    e.mercenary_reserves.insert(5, None);
    e.assignment_version.insert("FRA".into(), Some(2));
    pending.merge(revoke);
    let e = pending.delta.extensions().unwrap();
    assert!(
        e.mercenary_units.is_empty()
            && e.commanders.is_empty()
            && e.mercenary_reserves.is_empty()
            && e.blockade_coverage.is_empty()
            && e.port_devastation.is_empty()
            && e.devastation_units.is_empty()
            && e.devastation_goods.is_empty()
            && e.prosperous_goods.is_empty()
    );
    assert_eq!(e.assignment_version["FRA"], Some(2));
}

#[test]
fn m7c_g8_g9_masks_privacy_and_coalescing() {
    let dict = dictionary();
    let mut d = delta();
    let e = d.extensions_mut();
    e.marriages.insert("ENG".into(), Some(vec!["FRA".into()]));
    e.throne_claims = e.marriages.clone();
    e.public_courts.insert(
        "FRA".into(),
        Some(augustus_core::sync::PublicCourt {
            ruler: 1,
            heir: 2,
            regency: false,
            traits: Default::default(),
        }),
    );
    e.court_version.insert("FRA".into(), Some(1));
    e.succession_version = e.court_version.clone();
    e.church_version = e.court_version.clone();
    e.interaction_version = e.court_version.clone();
    e.reformation_progress.insert(1, Some((2, 3)));
    let offset = raw(&dict, &delta()).len() - 1;
    let bytes = raw(&dict, &d);
    assert_eq!(&bytes[offset..offset + 6], &[2, 8, 31, 0, 0, 0]);
    assert!(bytes[offset + 6..].windows(5).any(|x| x == [9, 7, 0, 0, 0]));
    assert_eq!(
        decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap(),
        d
    );
    let mut obs = d.clone();
    obs.target = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    assert!(encode_delta(&dict, &obs).is_err());
    let mut pending = CoalescedDelta {
        server_tick: 1,
        clock: ClockState {
            paused: true,
            speed: 1,
        },
        delta: d,
    };
    let mut revoke = delta();
    let e = revoke.extensions_mut();
    e.marriages.insert("ENG".into(), None);
    e.throne_claims = e.marriages.clone();
    e.reformation_progress.insert(1, None);
    e.church_version.insert("FRA".into(), Some(3));
    pending.merge(revoke);
    let e = pending.delta.extensions().unwrap();
    assert!(
        e.marriages.is_empty() && e.throne_claims.is_empty() && e.reformation_progress.is_empty()
    );
    assert_eq!(e.church_version["FRA"], Some(3));
}

#[test]
fn m7c_both_marriage_endpoints_must_be_known() {
    use augustus_core::{CourtPerson, court::Role, sync::SeatFrame};
    let stack = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let (game, _) = OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None).unwrap();
    let date = game.start_date();
    let mut ties = game.state().diplomacy().clone();
    ties.add_historical_marriage("FRA", "ENG", date);
    let mut w = game.state().clone().with_diplomacy(ties);
    w.appoint(
        "ENG",
        Role::Ruler,
        CourtPerson {
            name: "Rex".into(),
            culture: None,
            religion: None,
            dynasty: None,
            birth_date: None,
            female: false,
            adm: 3,
            dip: 2,
            mil: 1,
        },
        Default::default(),
    );
    let project = |known: bool| {
        let mut vis = vec![0; *w.provinces().keys().next_back().unwrap() as usize + 1];
        vis[2] = 2;
        if known {
            vis[4] = 1;
        }
        w.extract_seat_baseline(
            SeatSyncTarget::Country("FRA".into()),
            &vis,
            SeatFrame {
                date,
                humans: &["FRA"],
                events: &[],
            },
        )
        .0
    };
    let mut hidden = project(false);
    let e = hidden.initial.extensions().unwrap();
    assert!(e.marriages.is_empty() && !e.public_courts.contains_key("ENG"));
    let visible = project(true);
    let e = visible.initial.extensions().unwrap();
    assert_eq!(e.marriages["ENG"], Some(vec!["FRA".into()]));
    assert!(e.public_courts.contains_key("ENG"));
    let mut client = game.state().clone();
    client
        .apply_authoritative_baseline(game.state(), &visible)
        .unwrap();
    assert!(client.projected_marriage("FRA", "ENG"));
    client
        .apply_authoritative_baseline(game.state(), &hidden)
        .unwrap();
    assert!(!client.projected_marriage("FRA", "ENG"));
    hidden.initial.extensions_mut().marriages = e.marriages.clone();
    assert!(
        client
            .apply_authoritative_baseline(game.state(), &hidden)
            .is_err()
    );
}

#[test]
fn m7d_g10_wire_mask_private_versions_and_revocation() {
    let dict = dictionary();
    let mut d = delta();
    let e = d.extensions_mut();
    e.identity_generations.insert("FRA".into(), Some(2));
    e.identity_links
        .insert("ENG".into(), Some(("FRA".into(), 2)));
    e.idea_version.insert("FRA".into(), Some(1));
    e.formation_version = e.idea_version.clone();
    let offset = raw(&dict, &delta()).len() - 1;
    let bytes = raw(&dict, &d);
    assert_eq!(&bytes[offset..offset + 6], &[1, 10, 15, 0, 0, 0]);
    assert_eq!(
        decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap(),
        d
    );
    for (index, value) in [(offset + 1, 11), (offset + 2, 31)] {
        let mut corrupt = bytes.clone();
        corrupt[index] = value;
        assert!(
            decode_delta(&dict, &codec::compress(&corrupt, codec::MAX_FRAME).unwrap()).is_err()
        );
    }
    let mut obs = d.clone();
    obs.target = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    assert!(encode_delta(&dict, &obs).is_err());
    obs.extensions_mut().idea_version.clear();
    assert!(encode_delta(&dict, &obs).is_err());
    obs.extensions_mut().formation_version.clear();
    assert!(encode_delta(&dict, &obs).is_ok());
    let mut pending = CoalescedDelta {
        server_tick: 1,
        clock: ClockState {
            paused: true,
            speed: 1,
        },
        delta: d,
    };
    let mut revoke = delta();
    let e = revoke.extensions_mut();
    e.identity_generations.insert("FRA".into(), None);
    e.identity_links.insert("ENG".into(), None);
    e.idea_version.insert("FRA".into(), Some(2));
    pending.merge(revoke);
    let e = pending.delta.extensions().unwrap();
    assert!(e.identity_generations.is_empty() && e.identity_links.is_empty());
    assert_eq!(e.idea_version["FRA"], Some(2));
}

#[test]
fn slow_peer_coalesces_until_it_catches_up_then_recovers_both_send_slots() {
    let dict = dictionary();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let link = V4Link::new(listener.accept().unwrap().0, true).unwrap();
    let clock = ClockState {
        paused: false,
        speed: 5,
    };
    let mut q = ClientSyncQueue::default();
    let send = |q: &mut ClientSyncQueue, tick: u64| {
        let mut d = delta();
        d.visibility.push((tick as u32, 1));
        assert!(!q.push(tick, clock, d, &dict, &link, None).unwrap());
    };
    let ack = |q: &mut ClientSyncQueue, tick| assert!(q.ack(tick, false, &dict, &link).unwrap());
    for tick in 1..=3 {
        send(&mut q, tick);
    }
    ack(&mut q, 1);
    ack(&mut q, 2);
    send(&mut q, 4);
    send(&mut q, 5);
    assert_eq!((q.in_flight(), q.queued_ticks()), (1, 2));
    assert!(!q.ack(2, false, &dict, &link).unwrap());
    ack(&mut q, 3);
    for tick in [1, 2, 3, 5] {
        let Frame::StateDelta {
            server_tick, data, ..
        } = Frame::read(&client).unwrap()
        else {
            panic!("missing delta")
        };
        assert_eq!(server_tick, tick);
        if tick == 5 {
            assert_eq!(
                decode_delta(&dict, &data).unwrap().visibility,
                [(4, 1), (5, 1)]
            );
        }
    }
    ack(&mut q, 5);
    send(&mut q, 6);
    send(&mut q, 7);
    assert_eq!(q.in_flight(), 2);
}

#[test]
fn war_taxes_round_trip_inside_the_existing_private_finances_row() {
    use augustus_core::{Command, sync::SeatFrame};
    let stack = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let (game, _) = OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None).unwrap();
    let mut w = game.state().clone();
    let date = game.start_date();
    let frame = || SeatFrame {
        date,
        humans: &["FRA"],
        events: &[],
    };
    let (base, mut cursor) = w.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &w.visibility_for(Some("FRA")),
        frame(),
    );
    let mut mirror = game.state().clone();
    mirror
        .apply_authoritative_baseline(game.state(), &base)
        .unwrap();
    let dict = dictionary();
    for active in [true, false] {
        w.take_change_log();
        w.execute(
            Command::SetWarTaxes {
                country: "FRA".into(),
                active,
                monthly_mil: 2,
            },
            date,
        )
        .unwrap();
        let d = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
        let received = decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap();
        mirror
            .apply_authoritative_patch(game.state(), &received)
            .unwrap();
        assert_eq!(mirror.war_taxes_enabled("FRA"), active);
    }
}

#[test]
fn sharing_wire_preserves_seat_bills_and_explicit_last_relation_removal() {
    use augustus_core::{KnowledgeSharing, sync::AuthoritativeBaseline};
    let dict = dictionary();
    let mut d = delta();
    let stack = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let (game, _) = OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None).unwrap();
    d.budget = game.state().country_monthly_budget("FRA");
    let initial = raw(&dict, &d);
    assert_eq!(initial[FLAGS] & 128, 0);
    for row in [
        Some(KnowledgeSharing {
            sender: "ENG".into(),
            started_on: d.date,
            expires_on: d.date.checked_add_months(120).unwrap(),
        }),
        None,
    ] {
        d.budget.as_mut().unwrap().knowledge_sharing_fee = if row.is_some() {
            Money::new(123456, 5)
        } else {
            Money::ZERO
        };
        d.tables.fleets.insert(
            42,
            row.as_ref().map(|_| augustus_core::Fleet {
                country: "FRA".into(),
                province: 2,
                ships: [(11, "light".into())].into(),
                mission: None,
                condition: Default::default(),
                movement: None,
                admiral: None,
                retreating: false,
                explorer: false,
                flagships: [(11, "ENG".into())].into(),
            }),
        );
        d.tables.knowledge_sharing.insert("FRA".into(), row);
        assert_ne!(raw(&dict, &d)[FLAGS] & 128, 0);
        assert_eq!(
            decode_delta(&dict, &encode_delta(&dict, &d).unwrap()).unwrap(),
            d
        );
        let full = AuthoritativeBaseline {
            states: vec![1, 2],
            initial: d.clone(),
        };
        let bytes = codec::encode_baseline(&dict, &full).unwrap();
        assert_ne!(
            codec::expand(&bytes, codec::MAX_BASELINE).unwrap()[5 + FLAGS] & 128,
            0
        );
        assert_eq!(codec::decode_baseline(&dict, &bytes).unwrap().initial, d);
    }
    d.tables.knowledge_sharing.clear();
    d.tables.fleets.clear();
    assert_eq!(raw(&dict, &d), initial);
}
