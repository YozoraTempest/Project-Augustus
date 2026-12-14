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
    let opening = OpeningWorld::load(ROOT).unwrap();
    let first = scenario(&opening, "MINI_OPENING");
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
