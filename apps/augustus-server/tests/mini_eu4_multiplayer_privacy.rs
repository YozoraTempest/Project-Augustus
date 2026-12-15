// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Command, DirtyDomains, EstateRules, EstateState, EstateTier, FleetMission, GameDate,
    LedgerPageKind, LedgerPolicy, Money, MultiSeatFog, NavalRules, QueryRequest, QueryResponse,
    SavedGame, SeatViewKind, ShipDefinition, ShipKind, SightDelta, Simulation, TradeGraph,
    TradeNode,
    lockstep::{PeerId, content_fingerprint},
    query::{LedgerPage, QueryError},
    sync::{SeatFrame, SeatSyncTarget},
};
use augustus_eu4::{content::ContentStack, world::OpeningWorld};
use augustus_net::{
    lobby::{Action, Capacity, HOST, Lobby, Role, Scenario, Source},
    v4::{
        AuthorityRoom, V4Link,
        codec::{self, WireDictionary},
        room::LocalUpdate,
        wire::{Control, Frame, Hello, Message},
    },
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mini_eu4");

fn scenario(opening: &OpeningWorld, bookmark: &str) -> Scenario {
    let world = opening.state();
    Scenario {
        source: Source::History,
        date: opening.start_date(),
        bookmark: Some(bookmark.into()),
        ai: false,
        content_hint: String::new(),
        scenario_rev: 1,
        content: content_fingerprint(world).unwrap(),
        countries: world
            .country_tags()
            .filter(|t| world.is_playable_country(t))
            .cloned()
            .collect(),
    }
}

fn receive(room: &mut AuthorityRoom, client: &V4Link) -> Message {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        room.poll().unwrap();
        if let Some(Frame::Control(msg)) = client.poll().unwrap() {
            return *msg;
        }
        assert!(Instant::now() < deadline, "missing lobby response");
        thread::sleep(Duration::from_millis(1));
    }
}

fn broadcast(room: &mut AuthorityRoom, client: &V4Link) {
    let Message::LobbyState(remote) = receive(room, client) else {
        panic!("expected client state")
    };
    let Some(LocalUpdate::Message(local)) = room.pop_local() else {
        panic!("expected host update")
    };
    let Message::LobbyState(host) = *local else {
        panic!("expected host state")
    };
    assert_eq!(json!(remote), json!(host));
    assert_eq!(json!(host.lobby), json!(room.lobby.state));
}

fn ready_room() -> (AuthorityRoom, V4Link, PeerId) {
    room_for(&OpeningWorld::load(ROOT).unwrap())
}

fn room_for(opening: &OpeningWorld) -> (AuthorityRoom, V4Link, PeerId) {
    let first = scenario(opening, "MINI_OPENING");
    let lobby = Lobby::new(
        first.clone(),
        Capacity::default(),
        "Host".into(),
        "Mini".into(),
    )
    .unwrap();
    let mut room = AuthorityRoom::new(lobby, opening.state(), None, Default::default()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = V4Link::new(
        TcpStream::connect(listener.local_addr().unwrap()).unwrap(),
        false,
    )
    .unwrap();
    room.attach(V4Link::new(listener.accept().unwrap().0, true).unwrap());
    client
        .send(Message::Hello(Hello {
            versions: Default::default(),
            nickname: "Guest".into(),
            role: Role::Human,
            password: None,
            admin_password: None,
            content: first.content.clone(),
        }))
        .unwrap();
    let Message::Welcome { peer, .. } = receive(&mut room, &client) else {
        panic!("expected welcome")
    };
    broadcast(&mut room, &client);
    for action in [Action::SelectCountry("FRA".into()), Action::Ready(true)] {
        room.local(Message::LobbyAction {
            rev: room.lobby.state.rev,
            action,
        })
        .unwrap();
        broadcast(&mut room, &client);
    }
    for action in [
        Action::Loaded {
            scenario_rev: first.scenario_rev,
            content: first.content,
        },
        Action::SelectCountry("ENG".into()),
        Action::Ready(true),
    ] {
        client
            .send(Message::LobbyAction {
                rev: room.lobby.state.rev,
                action,
            })
            .unwrap();
        broadcast(&mut room, &client);
    }
    assert_eq!(room.lobby.operator, Some(HOST));
    for (id, tag) in [(HOST, "FRA"), (peer, "ENG")] {
        let m = &room.lobby.state.members[&id];
        assert!(m.role == Role::Human && m.loaded && m.ready && m.seat.is_some());
        assert_eq!(m.country.as_deref(), Some(tag));
    }
    (room, client, peer)
}

#[test]
fn scenario_permissions_revisions_chat_and_reload() {
    let (mut room, client, peer) = ready_room();
    let before = json!(room.lobby.state);
    let rev = room.lobby.state.rev;
    let mut next = room.lobby.state.scenario.clone();
    let old_scenario = next.scenario_rev;
    next.bookmark = Some("MINI_SECOND".into());
    next.date = GameDate::new(1453, 5, 29).unwrap();
    let switch = |rev| Message::LobbyAction {
        rev,
        action: Action::SetScenario(Box::new(next.clone())),
    };

    client.send(switch(rev)).unwrap();
    client
        .send(Message::LobbyAction {
            rev,
            action: Action::Loaded {
                scenario_rev: old_scenario - 1,
                content: next.content.clone(),
            },
        })
        .unwrap();
    let Message::Reject(r) = receive(&mut room, &client) else {
        panic!("guest SetScenario not rejected")
    };
    assert_eq!(r.code, "forbidden");
    assert!(room.pop_local().is_none());
    assert_eq!(json!(room.lobby.state), before);

    // SetScenario checks the lobby revision. Loaded carries the scenario revision.
    assert_eq!(
        room.local(switch(rev - 1)).unwrap_err().to_string(),
        "stale_revision"
    );
    assert!(room.pop_local().is_none());
    assert_eq!(json!(room.lobby.state), before);
    let Message::Reject(r) = receive(&mut room, &client) else {
        panic!("expected stale scenario rejection")
    };
    assert_eq!(r.code, "stale_scenario");
    assert_eq!(json!(room.lobby.state), before);

    client
        .send(Message::LobbyAction {
            rev: rev - 1,
            action: Action::Chat("hello".into()),
        })
        .unwrap();
    let Message::ChatLine(line) = receive(&mut room, &client) else {
        panic!("missing guest chat")
    };
    assert_eq!((line.peer, line.text.as_str()), (peer, "hello"));
    let Some(LocalUpdate::Message(local)) = room.pop_local() else {
        panic!("missing host chat")
    };
    assert!(matches!(*local,Message::ChatLine(host) if json!(host)==json!(line)));

    assert_eq!(
        room.world().province(3).unwrap().owner.as_deref(),
        Some("FRA")
    );
    room.local(switch(rev)).unwrap();
    let Some(LocalUpdate::ScenarioRequest(request)) = room.pop_local() else {
        panic!("missing scenario request")
    };
    assert_eq!(json!(request), json!(next));
    let bookmark = request.bookmark.as_deref().unwrap();
    let (later, _) =
        OpeningWorld::load_requested(&ContentStack::single_base(ROOT), None, Some(bookmark), None)
            .unwrap();
    room.install_scenario(scenario(&later, bookmark), later.state(), None)
        .unwrap();
    broadcast(&mut room, &client);
    let state = &room.lobby.state;
    assert_eq!(state.scenario.scenario_rev, old_scenario + 1);
    assert_eq!(state.scenario.bookmark.as_deref(), Some("MINI_SECOND"));
    assert_eq!(state.scenario.date, next.date);
    assert_eq!(room.simulation().clock().date(), next.date);
    assert_eq!(
        room.world().province(3).unwrap().owner.as_deref(),
        Some("ENG")
    );
    for id in [HOST, peer] {
        let m = &state.members[&id];
        assert!(!m.ready && m.seat.is_none() && m.country.is_none());
        assert_eq!(m.loaded, id == HOST);
    }
}

#[test]
fn limited_ledger_redacts_known_foreign_army_only() {
    let (mut room, _client, _) = ready_room();
    room.start().unwrap();
    let rows = |room: &AuthorityRoom| {
        let request = QueryRequest::LedgerPage {
            page: LedgerPageKind::Army,
        };
        let Some(QueryResponse::LedgerPage(LedgerPage::Army(rows))) = room.query_local(&request)
        else {
            panic!("missing army ledger")
        };
        let row = |tag| rows.iter().find(|r| r.tag == tag).unwrap().clone();
        (row("FRA"), row("ENG"))
    };
    assert!(!room.lobby.limited_ledger);
    let (own, foreign) = rows(&room);
    assert!(own.stats.as_ref().unwrap().men > 0);
    assert!(foreign.flags.known && foreign.stats.unwrap().men > 0);
    let (mut room, client, _) = ready_room();
    room.local(Message::Control(Control::LimitedLedger(true)))
        .unwrap();
    broadcast(&mut room, &client);
    room.start().unwrap();
    let (limited, hidden) = rows(&room);
    assert_eq!(limited, own);
    assert!(hidden.flags.known && hidden.stats.is_none());
}

fn seasons() -> OpeningWorld {
    use augustus_eu4::content::{ContentLayer, LayerKind, MountSource};
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/ages/seasons.txt",
            r#"
            spring = {
                start = 1400
                absolutism = { stability = 1 }
                objectives = { orchard = { tag = FRA } garden = { tag = ENG } }
                abilities = {
                    sow = { allow = { tag = ENG } modifier = { discipline = 0.01 } }
                    reap = { allow = { tag = FRA } }
                }
            }
            summer = { start = 1500 }
        "#,
        ),
        (
            "common/defines/seasons.lua",
            "NDefines.NCountry.SPLENDOR_ABILITY_COST = 20",
        ),
        (
            "common/static_modifiers/seasons.txt",
            "base_values = { monthly_splendor = 2 max_absolutism = 60 } num_objectives_fullfilled = { monthly_splendor = 4 }",
        ),
        (
            "common/disasters/seasons.txt",
            r#"
            drought = {
                potential = { always = yes }
                can_start = { always = yes }
                can_stop = { always = no }
                progress = { modifier = { factor = 1.5 } modifier = { factor = 2 tag = ENG } }
            }
            flood = {
                potential = { tag = FRA }
                can_start = { always = yes }
                can_stop = { always = no }
                progress = { modifier = { factor = 0.5 } modifier = { factor = -1 } }
                can_end = { tag = ENG }
            }
        "#,
        ),
        (
            "decisions/seasons.txt",
            r#"
            country_decisions = {
                seed = { effect = { add_splendor = 11 add_disaster_progress = { disaster = drought value = 2.5 } enable_religion = sunlight } }
                rain = { effect = { add_splendor = 35 add_disaster_progress = { disaster = drought value = 7 } } }
            }
        "#,
        ),
    ] {
        let file = overlay.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:seasons".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

fn enact_seasons(w: &mut augustus_core::World, date: GameDate) {
    for (country, decision_id) in [("FRA", "seed"), ("ENG", "rain")] {
        w.execute(
            Command::EnactDecision {
                country: country.into(),
                decision_id: decision_id.into(),
            },
            date,
        )
        .unwrap();
    }
}

#[test]
fn age_and_disaster_updates_preserve_seat_privacy_across_resync() {
    use augustus_core::{ActiveDisaster, EventKind, SightDelta, SimulationEvent};
    use augustus_net::v4::coalesce::CoalescedDelta;
    let opening = seasons();
    let base = opening.state();
    let mut world = base.clone();
    let date = opening.start_date();
    let dict = WireDictionary::new(base).unwrap();
    let target = SeatSyncTarget::Country("FRA".into());
    let sight = world.visibility_for(Some("FRA"));
    let (initial, mut cursor) = world.extract_seat_baseline(target.clone(), &sight, frame(date));
    let mut shadow = base.clone();
    shadow.apply_authoritative_baseline(base, &initial).unwrap();
    enact_seasons(&mut world, date);

    // Supply the public changes and English private flag through the patch API.
    let (_, mut english) =
        world.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &sight, frame(date));
    let mut update = world.extract_seat_delta(&mut english, frame(date), &Default::default(), None);
    let until = date.checked_add_months(6).unwrap();
    update.lists.age_transition_started_on = Some(Some(date));
    update.lists.own_had_golden_age = Some(true);
    update
        .countries
        .entry("ENG".into())
        .or_default()
        .absolutism_milli = Some(32000);
    update
        .tables
        .golden_age_until
        .insert("ENG".into(), Some(until));
    update
        .tables
        .age_abilities
        .insert("ENG".into(), Some(["sow".into()].into()));
    update.tables.active_disasters.insert(
        "ENG".into(),
        Some(ActiveDisaster {
            id: "flood".into(),
            started_on: date,
        }),
    );
    world.apply_authoritative_patch(base, &update).unwrap();
    let events = [
        EventKind::GoldenAgeStarted {
            country: "ENG".into(),
        },
        EventKind::CulturePromoted {
            country: "ENG".into(),
            culture: "orchard".into(),
        },
        EventKind::CultureDemoted {
            country: "ENG".into(),
            culture: "orchard".into(),
        },
    ]
    .into_iter()
    .enumerate()
    .map(|(i, kind)| SimulationEvent {
        seq: i as u64 + 1,
        date,
        kind,
    })
    .collect::<Vec<_>>();
    let with_events = || SeatFrame {
        events: &events,
        ..frame(date)
    };
    let log = world.take_change_log();
    let first = world.extract_seat_delta(&mut cursor, with_events(), &log, None);
    assert_eq!(first.events, events);
    assert_eq!(first.lists.age_transition_started_on, Some(Some(date)));
    let mut slow = CoalescedDelta {
        server_tick: 1,
        clock: Default::default(),
        delta: first,
    };
    update.lists.age_transition_started_on = Some(None);
    update.lists.current_age = Some("summer".into());
    world.apply_authoritative_patch(base, &update).unwrap();
    let log = world.take_change_log();
    slow.merge(world.extract_seat_delta(&mut cursor, frame(date), &log, None));
    let delta =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &slow.delta).unwrap()).unwrap();
    assert_eq!(delta.lists.age_transition_started_on, Some(None));
    assert_eq!(delta.events, events);
    shadow.apply_authoritative_patch(base, &delta).unwrap();
    let check = |w: &augustus_core::World| {
        assert_eq!(w.ages().current_age, "summer");
        assert!(w.enabled_religions().contains("sunlight"));
        assert_eq!(w.ages().countries["FRA"].splendor, 11);
        assert_eq!(
            w.ages().countries["FRA"].completed_objectives,
            ["orchard".into()].into()
        );
        assert_eq!(w.disasters().progress["FRA"]["drought"], 2500);
        assert!(!w.disasters().progress.contains_key("ENG"));
        let eng = &w.ages().countries["ENG"];
        assert_eq!(eng.splendor, 0);
        assert!(eng.completed_objectives.is_empty() && !eng.has_had_golden_age);
        assert_eq!(eng.golden_age_until, Some(until));
        assert!(eng.abilities.contains("sow"));
        assert_eq!(w.country("ENG").unwrap().absolutism_milli, 32000);
        assert_eq!(w.disasters().active["ENG"].id, "flood");
    };
    check(&shadow);
    let (hot, _) = world.extract_seat_baseline(target.clone(), &sight, frame(date));
    let hot = codec::decode_baseline(&dict, &codec::encode_baseline(&dict, &hot).unwrap()).unwrap();
    shadow.apply_authoritative_baseline(base, &hot).unwrap();
    check(&shadow);
    let mut hidden = sight.clone();
    let changes = world
        .owned_land_provinces("ENG")
        .map(|id| {
            hidden[id as usize] = 0;
            (id, 0)
        })
        .collect();
    let loss = SightDelta {
        revision: 2,
        changes,
        discovered: vec![],
    };
    let lost =
        world.extract_seat_delta(&mut cursor, with_events(), &Default::default(), Some(&loss));
    assert!(lost.forgotten.contains("ENG") && lost.events.is_empty());
    shadow.apply_authoritative_patch(base, &lost).unwrap();
    assert!(!shadow.ages().countries.contains_key("ENG"));
    assert!(!shadow.disasters().active.contains_key("ENG"));
    assert_eq!(shadow.country("ENG").unwrap().absolutism_milli, 0);
    let (hidden, _) = world.extract_seat_baseline(target, &hidden, with_events());
    assert!(hidden.initial.events.is_empty());
    assert!(!hidden.initial.tables.age_abilities.contains_key("ENG"));
    assert!(!hidden.initial.tables.golden_age_until.contains_key("ENG"));
    assert!(!hidden.initial.tables.active_disasters.contains_key("ENG"));
    assert!(!hidden.initial.countries.contains_key("ENG"));
    assert_eq!(world.disasters().progress["ENG"]["drought"], 7000);
}

#[test]
fn room_overviews_quote_only_the_requesting_country() {
    use augustus_net::v4::wire::QueryRequestPayload;
    let mut opening = seasons();
    let date = opening.start_date();
    enact_seasons(opening.state_mut(), date);
    let (mut room, client, _) = room_for(&opening);
    room.start().unwrap();
    let mut rpc = |request_id, request: QueryRequest| -> QueryResponse {
        client
            .send(Message::QueryRequest(QueryRequestPayload {
                request_id,
                payload: serde_json::to_vec(&request).unwrap(),
            }))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            room.poll().unwrap();
            if let Some(Frame::QueryBlob {
                request_id: id,
                data,
                ..
            }) = client.poll().unwrap()
            {
                assert_eq!(id, request_id);
                return serde_json::from_slice(&codec::expand(&data, codec::MAX_FRAME).unwrap())
                    .unwrap();
            }
            assert!(Instant::now() < deadline, "missing overview reply");
            thread::sleep(Duration::from_millis(1));
        }
    };
    let QueryResponse::AgesOverview(age) = rpc(1, QueryRequest::AgesOverview) else {
        panic!("missing age")
    };
    assert_eq!(age.current_age, "spring");
    assert_eq!(age.splendor, 35);
    assert_eq!(age.monthly_splendor.base, 2);
    assert_eq!(age.monthly_splendor.objectives, 4);
    assert_eq!(age.monthly_splendor.modifiers, 0);
    assert_eq!(age.monthly_splendor.total, 6);
    assert!(age.absolutism_active && age.max_absolutism == 60);
    assert_eq!(
        age.golden_age_error.as_deref(),
        Some("age.insufficient_objectives")
    );
    assert!(
        age.abilities
            .iter()
            .any(|a| a.id == "sow" && a.can_unlock && a.error.is_none() && !a.modifiers.is_empty())
    );
    assert!(
        age.abilities.iter().any(|a| a.id == "reap"
            && !a.can_unlock
            && a.error.as_deref() == Some("age.not_allowed"))
    );
    let QueryResponse::DisastersOverview(d) = rpc(2, QueryRequest::DisastersOverview) else {
        panic!("missing disasters")
    };
    assert_eq!(d.candidates.len(), 1);
    let drought = &d.candidates[0];
    assert_eq!(drought.id, "drought");
    assert_eq!(drought.progress_milli, 7000);
    assert!(drought.can_start && !drought.can_stop);
    assert_eq!(drought.monthly_milli, 3500);
    assert_eq!(
        drought
            .contributions
            .iter()
            .map(|c| c.monthly_milli)
            .collect::<Vec<_>>(),
        [1500, 2000]
    );
    let Some(QueryResponse::AgesOverview(fra)) = room.query_local(&QueryRequest::AgesOverview)
    else {
        panic!("missing host age")
    };
    assert_eq!(fra.splendor, 11);
    assert!(
        fra.abilities
            .iter()
            .all(|a| a.error.as_deref() == Some("age.insufficient_splendor"))
    );
    let Some(QueryResponse::DisastersOverview(fra)) =
        room.query_local(&QueryRequest::DisastersOverview)
    else {
        panic!("missing host disasters")
    };
    let flood = fra.candidates.iter().find(|d| d.id == "flood").unwrap();
    assert!(flood.can_start && !flood.can_stop);
    assert_eq!(
        flood
            .contributions
            .iter()
            .map(|c| c.monthly_milli)
            .collect::<Vec<_>>(),
        [500, -1000]
    );
    assert_eq!(flood.monthly_milli, 0);
    assert!(
        fra.candidates
            .iter()
            .any(|d| d.id == "drought" && d.progress_milli == 2500 && d.monthly_milli == 1500)
    );
}

fn frame(date: GameDate) -> SeatFrame<'static> {
    SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    }
}

#[test]
fn army_enters_and_leaves_french_sight_over_the_wire() {
    let opening = OpeningWorld::load(ROOT).unwrap();
    let base = opening.state();
    let mut world = base.clone();
    let mut sim = Simulation::new(opening.start_date());
    let army = base
        .armies()
        .values()
        .find(|a| a.country == "ENG" && a.province == 5)
        .unwrap();
    let id = army.id();
    assert!(army.strength() > 0);
    let dict = WireDictionary::new(base).unwrap();
    let mut fog = MultiSeatFog::default();
    let french = SeatViewKind::Country("FRA".into());
    let english = SeatViewKind::Country("ENG".into());
    assert!(fog.add_seat(&mut world, english.clone()));
    assert!(fog.add_seat(&mut world, french.clone()));
    let initial = |tag: &str, key: &SeatViewKind| {
        let states = &fog.seats()[key].states;
        let (b, cursor) = world.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            states,
            frame(opening.start_date()),
        );
        let bytes = codec::encode_baseline(&dict, &b).unwrap();
        let decoded = codec::decode_baseline(&dict, &bytes).unwrap();
        assert_eq!(
            decoded.initial.tables.armies.contains_key(&id),
            tag == "ENG"
        );
        let mut shadow = base.clone();
        shadow.apply_authoritative_baseline(base, &decoded).unwrap();
        (shadow, cursor)
    };
    let (eng, _) = initial("ENG", &english);
    assert_eq!(eng.armies()[&id], world.armies()[&id]);
    let response = world.execute_query(
        &SeatSyncTarget::Country("ENG".into()),
        &fog.seats()[&english].states,
        LedgerPolicy::Limited,
        opening.start_date(),
        &QueryRequest::LedgerPage {
            page: LedgerPageKind::Army,
        },
    );
    let QueryResponse::LedgerPage(LedgerPage::Army(rows)) = response else {
        panic!("missing English ledger")
    };
    let own = rows.iter().find(|r| r.tag == "ENG").unwrap();
    assert_eq!(own.stats.as_ref().unwrap().men, army.strength());
    let (mut fra, mut cursor) = initial("FRA", &french);
    assert_eq!(fra.player_visibility()[4], 2);
    assert!(fra.player_visibility()[5] < 2);
    assert!(!fra.armies().contains_key(&id));
    world.take_change_log();

    for destination in [4, 5] {
        let date = sim.clock().date();
        world
            .execute(
                Command::MoveArmy {
                    country: "ENG".into(),
                    army_id: id,
                    destination,
                },
                date,
            )
            .unwrap();
        let days = world.armies()[&id]
            .movement
            .as_ref()
            .unwrap()
            .days_remaining(date);
        sim.advance_days(&mut world, days, None);
        assert_eq!(world.armies()[&id].province, destination);
        let log = world.take_change_log();
        let sight = fog.sync(&mut world, &log);
        let delta = world.extract_seat_delta(
            &mut cursor,
            frame(sim.clock().date()),
            &log,
            sight.get(&french),
        );
        let bytes = codec::encode_delta(&dict, &delta).unwrap();
        let patch = codec::decode_delta(&dict, &bytes).unwrap();
        fra.apply_authoritative_patch(base, &patch).unwrap();
        if destination == 4 {
            assert_eq!(fra.armies()[&id].province, 4);
            assert_eq!(fra.armies()[&id].country, "ENG");
        } else {
            assert_eq!(patch.tables.armies.get(&id), Some(&None));
            assert!(!fra.armies().contains_key(&id));
        }
    }
}

fn estates_opening() -> OpeningWorld {
    use augustus_eu4::content::{ContentLayer, LayerKind, MountSource};
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/estates/orchard.txt",
            r#"
            estate_growers = {
                color = { 7 18 29 }
                icon = 2
                trigger = { always = yes }
                privileges = { seed_bank }
                agendas = { plant_rows }
                land_ownership_modifier = { growers_loyalty_modifier = 0.07 }
                loyalty_modifier = {
                    desc = growers_loyalty_desc
                    trigger = { always = yes }
                    loyalty = 5
                }
                influence_modifier = {
                    desc = growers_influence_desc
                    trigger = { always = yes }
                    influence = 10
                }
            }
            estate_traders = {
                color = { 30 40 50 }
                icon = 3
                trigger = { always = yes }
                privileges = { trade_charter harbor_tax }
                agendas = { run_ledger }
            }
        "#,
        ),
        (
            "common/estate_privileges/orchard.txt",
            r#"
            seed_bank = {
                icon = privilege_military_power
                loyalty = 0.05
                influence = 0.10
                land_share = 10
                max_absolutism = 5
                cooldown_years = 5
                is_valid = { always = yes }
                can_select = { always = yes }
                can_revoke = { always = yes }
                benefits = { country_admin_power = 1 growers_loyalty_modifier = 0.02 }
                penalties = { global_ship_trade_power = 0.1 }
                modifier_by_land_ownership = { growers_influence_modifier = 0.04 }
                conditional_modifier = {
                    trigger = { always = yes }
                    modifier = { growers_loyalty_modifier = 0.01 }
                }
            }
            trade_charter = {
                icon = privilege_trade
                loyalty = 0.10
                influence = 0.05
                is_valid = { always = yes }
                can_select = { always = yes }
                can_revoke = { always = yes }
                benefits = { global_trade_power = 0.1 }
            }
            harbor_tax = {
                icon = privilege_harbor
                loyalty = 0.03
                influence = 0.04
                is_valid = { always = yes }
                can_select = { always = yes }
                can_revoke = { always = yes }
                benefits = { global_trade_power = 0.05 }
            }
        "#,
        ),
        (
            "common/estate_agendas/orchard.txt",
            r#"
            plant_rows = {
                max_days_active = 7300
                task_requirements = { has_estate_privilege = seed_bank }
            }
            run_ledger = {
                max_days_active = 1460
                task_requirements = { always = yes }
            }
        "#,
        ),
        (
            "common/estate_crown_land/orchard.txt",
            r#"
            bonus = {
                key = fall
                range_from = 0
                range_to = 50
                modifier = { max_absolutism = -5 }
            }
            bonus = {
                key = peak
                range_from = 50
                range_to = 101
                modifier = { max_absolutism = 1 }
            }
            interaction = {
                key = harvest
                cooldown_months = 60
                trigger = { crown_land_share = 10 }
            }
        "#,
        ),
    ] {
        let file = overlay.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:estates".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

fn configured_estate_rules(mut rules: EstateRules) -> EstateRules {
    rules.default_loyalty_milli = 30_000;
    rules.happy_threshold_milli = 60_000;
    rules.angry_threshold_milli = 30_000;
    rules.influence_levels_milli = [20_000, 40_000, 60_000];
    rules.influence_per_dev_permille = 500;
    rules.max_influence_from_dev_milli = 100_000;
    rules.max_concurrent_privileges = 6;
    rules.agenda_default_days = 7300;
    rules
}

fn estate_country_json(
    crown: u32,
    grower_loyalty: u32,
    trader_loyalty: u32,
    grant_charter: bool,
    cooldown: &str,
) -> Value {
    let total = 100_000 - crown;
    let mut slots = serde_json::Map::new();
    slots.insert(
        "estate_growers".into(),
        json!({
            "loyalty_milli": grower_loyalty,
            "land_share_milli": total / 2,
            "privileges": [{
                "id": "seed_bank",
                "granted_on": "1444.11.11",
                "cooldown_until": "1450.11.11",
            }],
            "loyalty_modifiers": [{
                "desc_key": "growers_holiday",
                "value_milli": 5000,
                "expires_on": "1445.11.11",
            }],
        }),
    );
    let trader_privileges = if grant_charter {
        vec![json!({
            "id": "trade_charter",
            "granted_on": "1444.11.11",
        })]
    } else {
        Vec::new()
    };
    slots.insert(
        "estate_traders".into(),
        json!({
            "loyalty_milli": trader_loyalty,
            "land_share_milli": total - total / 2,
            "privileges": trader_privileges,
        }),
    );
    json!({
        "crown_land_milli": crown,
        "slots": Value::Object(slots),
        "active_agenda": {
            "estate_id": "estate_growers",
            "agenda_id": "plant_rows",
            "started_on": "1444.11.11",
            "expires_on": "1446.11.11",
            "target_province": 2,
        },
        "pending_diet_offers": [{
            "estate_id": "estate_traders",
            "agenda_id": "run_ledger",
            "target_province": null,
        }],
        "interaction_cooldowns": { "harvest": cooldown },
    })
}

fn estate_state_value(countries: Value, rng_count: u64) -> EstateState {
    serde_json::from_value(json!({
        "countries": countries,
        "rng": {"state": 123_456_789u64, "count": rng_count},
    }))
    .unwrap()
}

fn public_estate_map(state: &augustus_core::CountryEstateState) -> BTreeMap<String, Vec<String>> {
    state
        .slots
        .iter()
        .map(|(estate_id, slot)| {
            (
                estate_id.clone(),
                slot.privileges.iter().map(|p| p.id.clone()).collect(),
            )
        })
        .collect()
}

#[test]
fn foreign_estate_loyalty_and_crown_land_are_redacted_over_the_wire() {
    let opening = estates_opening();
    let base = opening.state().clone();
    let opening_rng_state = opening.state().estates().rng_state();
    let date = opening.start_date();
    let rules = configured_estate_rules(base.estate_rules().clone());
    let state = estate_state_value(
        json!({
            "FRA": estate_country_json(30_000, 70_000, 45_000, true, "1450.11.11"),
            "ENG": estate_country_json(40_000, 50_000, 62_000, true, "1451.11.11"),
        }),
        9,
    );
    let authority = base.clone().with_estates(rules.clone(), state);
    assert_ne!(authority.estates().rng_state(), opening_rng_state);
    let sight = authority.visibility_for(Some("FRA"));
    let dict = WireDictionary::new(&base).unwrap();
    let target = SeatSyncTarget::Country("FRA".into());
    let (initial, mut cursor) =
        authority.extract_seat_baseline(target.clone(), &sight, frame(date));
    let bytes = codec::encode_baseline(&dict, &initial).unwrap();
    let decoded = codec::decode_baseline(&dict, &bytes).unwrap();
    let mut shadow = base.clone();
    shadow
        .apply_authoritative_baseline(&base, &decoded)
        .unwrap();

    let authority_fra = authority.estates().countries["FRA"].clone();
    let authority_eng = authority.estates().countries["ENG"].clone();
    assert_eq!(shadow.estates().countries.get("FRA"), Some(&authority_fra));
    assert!(authority_fra.crown_land_milli > 0 && !authority_fra.slots.is_empty());
    let shadow_eng = shadow
        .estates()
        .countries
        .get("ENG")
        .expect("known foreign public privileges");
    assert_eq!(shadow_eng.crown_land_milli, 0);
    assert!(shadow_eng.active_agenda.is_none());
    assert!(shadow_eng.pending_diet_offers.is_empty());
    assert!(shadow_eng.interaction_cooldowns.is_empty());
    assert_eq!(
        public_estate_map(shadow_eng),
        public_estate_map(&authority_eng)
    );
    for slot in shadow_eng.slots.values() {
        assert_eq!(slot.loyalty_milli, 0);
        assert_eq!(slot.land_share_milli, 0);
        assert!(slot.influence_modifiers.is_empty());
        assert!(slot.loyalty_modifiers.is_empty());
        assert!(slot.privileges.iter().all(|p| {
            p.cooldown_until.is_none()
                && p.granted_on == GameDate::new(1, 1, 1).expect("valid epoch date")
        }));
    }
    assert_eq!(shadow.estates().rng_count(), 0);
    assert_eq!(shadow.estates().rng_state(), opening_rng_state);

    // A hot baseline resets stale estate state, including the private rng.
    let mut stale = authority.clone();
    stale
        .apply_authoritative_baseline(&authority, &decoded)
        .unwrap();
    assert_eq!(stale.estates().countries.get("FRA"), Some(&authority_fra));
    assert_eq!(
        stale.estates().countries.get("ENG").map(public_estate_map),
        Some(public_estate_map(&authority_eng))
    );
    assert_eq!(stale.estates().rng_count(), 0);
    assert_eq!(stale.estates().rng_state(), opening_rng_state);

    let (focus_base, _) = authority.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &sight,
        frame(date),
    );
    let mut focused = base.clone();
    focused
        .apply_authoritative_baseline(&base, &focus_base)
        .unwrap();
    assert_eq!(focused.estates().countries.get("FRA"), Some(&authority_fra));
    assert_eq!(focused.estates().rng_count(), 0);
    assert_eq!(focused.estates().rng_state(), opening_rng_state);
    let (none_base, _) = authority.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &sight,
        frame(date),
    );
    let mut unfocused = base.clone();
    unfocused
        .apply_authoritative_baseline(&base, &none_base)
        .unwrap();
    let unfocused_fra = unfocused
        .estates()
        .countries
        .get("FRA")
        .expect("observer public FRA privileges");
    assert_eq!(
        public_estate_map(unfocused_fra),
        public_estate_map(&authority_fra)
    );
    assert_eq!(unfocused_fra.crown_land_milli, 0);
    assert!(unfocused_fra.active_agenda.is_none());

    let next = estate_state_value(
        json!({
            "FRA": estate_country_json(25_000, 65_000, 40_000, true, "1450.11.11"),
            "ENG": estate_country_json(40_000, 50_000, 62_000, false, "1451.11.11"),
        }),
        12,
    );
    let mut next_authority = base.clone().with_estates(rules, next);
    let log = next_authority.take_change_log();
    let delta = next_authority.extract_seat_delta(&mut cursor, frame(date), &log, None);
    assert_eq!(
        delta.lists.own_estates,
        Some(Some(next_authority.estates().countries["FRA"].clone()))
    );
    assert!(
        delta
            .tables
            .estate_privileges
            .keys()
            .any(|tag| tag == "ENG")
    );
    let patch = codec::decode_delta(&dict, &codec::encode_delta(&dict, &delta).unwrap()).unwrap();
    assert_eq!(patch, delta);
    shadow.apply_authoritative_patch(&base, &patch).unwrap();
    assert_eq!(
        shadow.estates().countries.get("FRA"),
        next_authority.estates().countries.get("FRA")
    );
    let next_eng = next_authority.estates().countries["ENG"].clone();
    let shadow_eng = shadow.estates().countries.get("ENG").unwrap();
    assert_eq!(public_estate_map(shadow_eng), public_estate_map(&next_eng));
    assert_eq!(shadow_eng.crown_land_milli, 0);
    assert!(shadow_eng.active_agenda.is_none());
    assert_eq!(shadow.estates().rng_count(), 0);
    assert_eq!(shadow.estates().rng_state(), opening_rng_state);

    let mut hidden = sight.clone();
    let changes = next_authority
        .owned_land_provinces("ENG")
        .map(|id| {
            hidden[id as usize] = 0;
            (id, 0)
        })
        .collect();
    let loss = SightDelta {
        revision: 2,
        changes,
        discovered: vec![],
    };
    let lost = next_authority.extract_seat_delta(
        &mut cursor,
        frame(date),
        &Default::default(),
        Some(&loss),
    );
    assert!(lost.forgotten.contains("ENG"));
    let mut lost = codec::decode_delta(&dict, &codec::encode_delta(&dict, &lost).unwrap()).unwrap();
    // Keep the forget notification without the public privilege tombstone so
    // the explicit forgotten cleanup is exercised on its own.
    lost.tables.estate_privileges.clear();
    shadow.apply_authoritative_patch(&base, &lost).unwrap();
    assert!(!shadow.estates().countries.contains_key("ENG"));
    assert_eq!(
        shadow.estates().countries.get("FRA"),
        next_authority.estates().countries.get("FRA")
    );
    assert_eq!(shadow.estates().rng_count(), 0);
    assert_eq!(shadow.estates().rng_state(), opening_rng_state);
    assert!(shadow.change_log().domains.contains(DirtyDomains::ESTATES));

    let QueryResponse::EstatesOverview(overview) = authority.execute_query(
        &target,
        &sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::EstatesOverview,
    ) else {
        panic!("missing estates overview")
    };
    assert_eq!(overview.crown_land_milli, 30_000);
    assert_eq!(overview.crown_land_bonus_key.as_deref(), Some("fall"));
    assert!(!overview.crown_land_modifiers.is_empty());
    let harvest = overview
        .interactions
        .iter()
        .find(|i| i.id == "harvest")
        .unwrap();
    assert!(!harvest.can_trigger);
    assert_eq!(
        harvest.error_code.as_deref(),
        Some("estate.interaction_on_cooldown")
    );
    assert_eq!(harvest.cooldown_until, GameDate::new(1450, 11, 11));
    let active = overview.active_agenda.as_ref().unwrap();
    assert_eq!(active.agenda_id, "plant_rows");
    assert!(active.task_requirements_met);
    assert!(
        overview
            .pending_diet_offers
            .iter()
            .any(|o| o.agenda_id == "run_ledger")
    );
    let growers = overview
        .estates
        .iter()
        .find(|e| e.estate_id == "estate_growers")
        .unwrap();
    assert_eq!(growers.loyalty_milli, 70_000);
    assert_eq!(growers.land_share_milli, 35_000);
    assert_eq!(growers.tier, EstateTier::Happy);
    assert!(growers.loyalty_equilibrium_milli > 0 && growers.loyalty_equilibrium_milli <= 100_000);
    assert!(growers.influence_milli > 0);
    let loyalty_sum: i64 = growers
        .loyalty_breakdown
        .iter()
        .map(|entry| i64::from(entry.value_milli))
        .sum();
    assert_eq!(loyalty_sum, i64::from(growers.loyalty_equilibrium_milli));
    let influence_sum: i64 = growers
        .influence_breakdown
        .iter()
        .map(|entry| i64::from(entry.value_milli))
        .sum();
    assert_eq!(influence_sum, i64::from(growers.influence_milli));
    for key in [
        "estate_base_loyalty",
        "all_estate_loyalty_equilibrium",
        "growers_loyalty_desc",
    ] {
        assert!(
            growers
                .loyalty_breakdown
                .iter()
                .any(|entry| entry.desc_key == key)
        );
    }
    for key in [
        "estate_base_influence",
        "estate_land_share",
        "all_estate_influence_modifier",
    ] {
        assert!(
            growers
                .influence_breakdown
                .iter()
                .any(|entry| entry.desc_key == key)
        );
    }
    assert!(
        growers
            .loyalty_breakdown
            .iter()
            .any(|entry| entry.desc_key == "growers_loyalty_desc" && entry.expires_on.is_none())
    );
    assert!(
        growers
            .loyalty_breakdown
            .iter()
            .any(|entry| entry.desc_key == "growers_holiday" && entry.expires_on.is_some())
    );
    let seed_bank = growers
        .granted_privileges
        .iter()
        .find(|p| p.id == "seed_bank")
        .unwrap();
    assert!(!seed_bank.can_revoke);
    assert_eq!(
        seed_bank.error_code.as_deref(),
        Some("estate.privilege_on_cooldown")
    );
    let available = growers
        .available_privileges
        .iter()
        .find(|p| p.id == "seed_bank")
        .unwrap();
    assert!(!available.can_select);
    assert_eq!(
        available.error_code.as_deref(),
        Some("estate.privilege_already_granted")
    );
    let traders = overview
        .estates
        .iter()
        .find(|e| e.estate_id == "estate_traders")
        .unwrap();
    let harbor = traders
        .available_privileges
        .iter()
        .find(|p| p.id == "harbor_tax")
        .unwrap();
    assert!(harbor.can_select && harbor.error_code.is_none());
    assert!(!harbor.modifiers.is_empty());
}

fn add_fleet(
    fleets: &mut serde_json::Map<String, Value>,
    id: u32,
    country: &str,
    province: u32,
    ship_id: u32,
    mission: Option<&str>,
) {
    let mut ships = serde_json::Map::new();
    ships.insert(ship_id.to_string(), json!("dart"));
    fleets.insert(
        id.to_string(),
        json!({
            "country": country,
            "province": province,
            "ships": Value::Object(ships),
            "movement": null,
            "mission": mission.map(|node| json!({"kind": "protect_trade", "node_id": node})),
        }),
    );
}

#[test]
fn foreign_fleet_trade_quote_is_rejected_and_hidden_patrol_is_pruned() {
    let opening = estates_opening();
    let date = opening.start_date();
    let nodes = BTreeMap::from([
        (
            "dawn".to_string(),
            TradeNode {
                members: [1, 2, 4].into(),
                outgoing: ["moss".to_string()].into(),
            },
        ),
        (
            "inland".to_string(),
            TradeNode {
                members: [3].into(),
                outgoing: Default::default(),
            },
        ),
        (
            "mist".to_string(),
            TradeNode {
                members: [5].into(),
                outgoing: Default::default(),
            },
        ),
        (
            "moss".to_string(),
            TradeNode {
                members: [6].into(),
                outgoing: Default::default(),
            },
        ),
    ]);
    let graph = TradeGraph::new(nodes).unwrap();
    let ship = ShipDefinition {
        id: "dart".into(),
        kind: ShipKind::Light,
        dip_tech: 0,
        cost: Money::ZERO,
        days: 1,
        sailors: 0,
        speed: Money::ONE,
        annual_maintenance: Money::ZERO,
        hull: 1,
        cannons: 0,
        trade_power: Money::from(2),
    };
    let naval = NavalRules {
        ships: BTreeMap::from([("dart".to_string(), ship)]),
        ports: BTreeMap::from([(1, 6), (2, 6), (4, 6), (5, 6), (6, 6)]),
        sea_edges: BTreeMap::from([(6, BTreeMap::new())]),
        ..Default::default()
    };
    let base = opening
        .state()
        .clone()
        .with_trade_graph(graph)
        .with_naval_rules(naval);
    let dict = WireDictionary::new(&base).unwrap();
    let sim = Simulation::new(date);
    let mut game = serde_json::to_value(SavedGame::capture_observing(&base, &sim)).unwrap();
    let base_id = u32::try_from(game["naval"]["last_id"].as_u64().unwrap_or(0)).unwrap_or(0);
    let fra_fleet = base_id + 1;
    let eng_visible = base_id + 2;
    let eng_hidden = base_id + 3;
    let fra_patrol = base_id + 4;
    {
        let fleets = game["naval"]["fleets"].as_object_mut().unwrap();
        add_fleet(fleets, fra_fleet, "FRA", 1, base_id + 10, None);
        add_fleet(fleets, eng_visible, "ENG", 4, base_id + 11, Some("moss"));
        add_fleet(fleets, eng_hidden, "ENG", 5, base_id + 12, Some("moss"));
        add_fleet(fleets, fra_patrol, "FRA", 2, base_id + 13, Some("dawn"));
    }
    game["naval"]["last_id"] = json!(base_id + 20);
    let saved: SavedGame = serde_json::from_value(game).unwrap();
    let authority = saved.restore_with_observer(&base).unwrap().world;
    let sight = authority.visibility_for(Some("FRA"));
    assert!(sight[4] == 2 && sight[5] < 2);
    let target = SeatSyncTarget::Country("FRA".into());
    let (initial, _) = authority.extract_seat_baseline(target.clone(), &sight, frame(date));
    assert!(initial.initial.tables.fleets.contains_key(&fra_fleet));
    assert!(initial.initial.tables.fleets.contains_key(&eng_visible));
    assert!(!initial.initial.tables.fleets.contains_key(&eng_hidden));
    let decoded =
        codec::decode_baseline(&dict, &codec::encode_baseline(&dict, &initial).unwrap()).unwrap();
    let mut shadow = base.clone();
    shadow
        .apply_authoritative_baseline(&base, &decoded)
        .unwrap();
    assert!(shadow.fleets().contains_key(&fra_fleet));
    assert_eq!(
        shadow.fleets()[&eng_visible].mission,
        Some(FleetMission::ProtectTrade {
            node_id: "moss".into()
        })
    );
    assert!(!shadow.fleets().contains_key(&eng_hidden));
    assert!(shadow.fleets().contains_key(&fra_patrol));
    assert_eq!(
        shadow.fleets()[&fra_patrol].mission,
        Some(FleetMission::ProtectTrade {
            node_id: "dawn".into()
        })
    );
    assert_eq!(shadow.estates().rng_count(), 0);

    let QueryResponse::FleetTradeMissionQuote(quotes) = authority.execute_query(
        &target,
        &sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::FleetTradeMissionQuote {
            fleet_id: fra_fleet,
        },
    ) else {
        panic!("missing own fleet quote")
    };
    let dawn = quotes
        .iter()
        .find(|q| q.node_id == "dawn")
        .expect("sea trade node quote");
    assert!(!quotes.iter().any(|q| q.node_id == "inland"));
    assert!(!quotes.iter().any(|q| q.node_id == "mist"));
    assert!(quotes.iter().any(|q| q.node_id == "moss"));
    assert!(!dawn.has_merchant);
    assert!(dawn.current_node_power > Money::ZERO);
    assert!(dawn.fleet_added_power > Money::ZERO);
    assert!(dawn.projected_share_permille > dawn.current_share_permille);
    assert!(dawn.projected_monthly_income_delta > Money::ZERO);

    // Observer seats see the unexplored sea node, proving it is a real sea
    // node that the FRA seat filtered out by explored visibility.
    let observer_target = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    let QueryResponse::FleetTradeMissionQuote(observer_quotes) = authority.execute_query(
        &observer_target,
        &sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::FleetTradeMissionQuote {
            fleet_id: fra_fleet,
        },
    ) else {
        panic!("missing observer fleet quote")
    };
    assert!(observer_quotes.iter().any(|q| q.node_id == "mist"));

    // A fleet already protecting dawn must not double count when quoted for
    // dawn, and moving it to moss must remove its dawn contribution.
    let QueryResponse::FleetTradeMissionQuote(patrol_quotes) = authority.execute_query(
        &target,
        &sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::FleetTradeMissionQuote {
            fleet_id: fra_patrol,
        },
    ) else {
        panic!("missing active patrol quote")
    };
    let patrol_dawn = patrol_quotes.iter().find(|q| q.node_id == "dawn").unwrap();
    assert_eq!(
        patrol_dawn.projected_share_permille,
        patrol_dawn.current_share_permille
    );
    assert_eq!(patrol_dawn.projected_monthly_income_delta, Money::ZERO);
    let patrol_moss = patrol_quotes.iter().find(|q| q.node_id == "moss").unwrap();
    assert!(patrol_moss.projected_monthly_income_delta < Money::ZERO);

    let foreign = authority.execute_query(
        &target,
        &sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::FleetTradeMissionQuote {
            fleet_id: eng_visible,
        },
    );
    assert_eq!(foreign, QueryResponse::Error(QueryError::UnavailableTarget));
    let missing = authority.execute_query(
        &target,
        &sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::FleetTradeMissionQuote { fleet_id: 999_999 },
    );
    assert_eq!(missing, QueryResponse::Error(QueryError::UnavailableTarget));
    let no_focus = authority.execute_query(
        &SeatSyncTarget::Observer { focus: None },
        &sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::FleetTradeMissionQuote {
            fleet_id: fra_fleet,
        },
    );
    assert_eq!(
        no_focus,
        QueryResponse::Error(QueryError::UnavailableTarget)
    );
    let eng_view = authority.visibility_for(Some("ENG"));
    let own_foreign_seat = authority.execute_query(
        &SeatSyncTarget::Country("ENG".into()),
        &eng_view,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::FleetTradeMissionQuote {
            fleet_id: eng_visible,
        },
    );
    assert!(matches!(
        own_foreign_seat,
        QueryResponse::FleetTradeMissionQuote(_)
    ));
}

#[test]
fn estate_event_burst_reaches_fast_and_backlogged_seats_without_resync() {
    use augustus_core::{EventKind, SimulationEvent};
    use augustus_net::v4::coalesce::ClientSyncQueue;
    let opening = OpeningWorld::load(ROOT).unwrap();
    let world = opening.state();
    let date = opening.start_date();
    let dict = WireDictionary::new(world).unwrap();
    let (_, mut cursor) = world.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &world.visibility_for(Some("FRA")),
        frame(date),
    );
    let mut burst = world.extract_seat_delta(&mut cursor, frame(date), &Default::default(), None);
    burst.events = (1..=620)
        .map(|seq| SimulationEvent {
            date,
            seq,
            kind: EventKind::EstatePrivilegeGranted {
                country: "FRA".into(),
                estate_id: "guild".into(),
                privilege_id: format!("charter_{seq}"),
            },
        })
        .collect();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = V4Link::new(
        TcpStream::connect(listener.local_addr().unwrap()).unwrap(),
        false,
    )
    .unwrap();
    let server = V4Link::new(listener.accept().unwrap().0, true).unwrap();
    let clock = augustus_net::v4::wire::ClockState {
        paused: false,
        speed: 5,
    };
    for backlogged in [false, true] {
        let mut queue = ClientSyncQueue::default();
        if backlogged {
            queue.begin(1, None);
            let prior =
                world.extract_seat_delta(&mut cursor, frame(date), &Default::default(), None);
            assert!(!queue.push(2, clock, prior, &dict, &server, None).unwrap());
        }
        assert!(
            !queue
                .push(3, clock, burst.clone(), &dict, &server, None)
                .unwrap()
        );
        if backlogged {
            assert!(queue.ack(1, true, &dict, &server).unwrap());
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(Frame::StateDelta { data, .. }) = client.poll().unwrap() {
                assert_eq!(
                    codec::decode_delta(&dict, &data).unwrap().events,
                    burst.events
                );
                break;
            }
            assert!(Instant::now() < deadline, "missing event burst");
            thread::sleep(Duration::from_millis(1));
        }
    }
    for event in &mut burst.events {
        if let EventKind::EstatePrivilegeGranted { privilege_id, .. } = &mut event.kind {
            privilege_id.push_str(&"x".repeat(512));
        }
    }
    let mut queue = ClientSyncQueue::default();
    assert!(queue.push(4, clock, burst, &dict, &server, None).unwrap());
}
