// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Command, GameDate, LedgerPageKind, LedgerPolicy, MultiSeatFog, QueryRequest, QueryResponse,
    SeatViewKind, Simulation,
    lockstep::{PeerId, content_fingerprint},
    query::LedgerPage,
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
use serde_json::json;
use std::{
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
