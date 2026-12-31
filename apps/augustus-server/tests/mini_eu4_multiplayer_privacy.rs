// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Command, CountryPapacySlot, DirtyDomains, EstateRules, EstateState, EstateTier, EventKind,
    FleetMission, GameDate, HreReformTrack, HreState, LedgerPageKind, LedgerPolicy, Money,
    MultiSeatFog, NavalRules, PapacyState, QueryRequest, QueryResponse, RandomStream, SavedGame,
    SeatViewKind, ShipDefinition, ShipKind, SightDelta, Simulation, SimulationEvent, TradeGraph,
    TradeNode, World, WorldChangeLog,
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
use std::sync::LazyLock;
use std::{
    collections::{BTreeMap, BTreeSet},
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

static BASE: LazyLock<OpeningWorld> = LazyLock::new(|| OpeningWorld::load(ROOT).unwrap());

fn ready_room() -> (AuthorityRoom, V4Link, PeerId) {
    room_for(&BASE)
}

fn room_for(opening: &OpeningWorld) -> (AuthorityRoom, V4Link, PeerId) {
    let (room, client, peer, _) = resumable_room(opening);
    (room, client, peer)
}

fn resumable_room(
    opening: &OpeningWorld,
) -> (AuthorityRoom, V4Link, PeerId, augustus_net::v4::wire::Token) {
    resumable_world(opening, opening.state(), opening.start_date())
}

fn resumable_world(
    opening: &OpeningWorld,
    world: &World,
    date: GameDate,
) -> (AuthorityRoom, V4Link, PeerId, augustus_net::v4::wire::Token) {
    let mut first = scenario(opening, "MINI_OPENING");
    first.content = content_fingerprint(world).unwrap();
    first.date = date;
    let lobby = Lobby::new(
        first.clone(),
        Capacity::default(),
        "Host".into(),
        "Mini".into(),
    )
    .unwrap();
    let mut room = AuthorityRoom::new(lobby, world, None, Default::default()).unwrap();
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
    let Message::Welcome { peer, token } = receive(&mut room, &client) else {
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
    (room, client, peer, token)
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
    // 向完整世界写入英格兰补丁时，校验器还需看见留在世界中的法国部队。
    world.track_player_visibility(Some("FRA"));
    let sight = world.player_visibility().to_vec();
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

fn room_query(
    room: &mut AuthorityRoom,
    client: &V4Link,
    request_id: u64,
    request: QueryRequest,
) -> QueryResponse {
    use augustus_net::v4::wire::QueryRequestPayload;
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
}

const EDUCATION: &str = "fund_new_centers_of_education_decree";

static CELESTIAL_OPENING: LazyLock<OpeningWorld> = LazyLock::new(celestial_opening);

fn celestial_opening() -> OpeningWorld {
    celestial_with(&[])
}

fn celestial_with(extra: &[(&str, &str)]) -> OpeningWorld {
    use augustus_eu4::content::{ContentLayer, LayerKind, MountSource};
    let overlay = tempfile::tempdir().unwrap();
    for (file, text) in [
        (
            "history/countries/ENG - Ember.txt",
            "capital = 4 technology_group = belt government = monarchy add_government_reform = court",
        ),
        (
            "history/diplomacy/celestial_empire.txt",
            "1444.1.1 = { celestial_emperor = ENG }",
        ),
        (
            "common/governments/order.txt",
            "monarchy = { basic_reform = throne reform_levels = { tier = { reforms = { court } } } }",
        ),
        (
            "common/government_reforms/tiers.txt",
            "throne = { basic_reform = yes monarchy = yes } court = { has_meritocracy = yes }",
        ),
        ("common/advisortypes/court.txt", "clerk = { monarch_power = ADM }"),
        ("common/static_modifiers/zz_court.txt", "base_values = { advisor_pool = 1 }"),
        ("common/defines/advisors.lua","NDefines.NEconomy.ADVISOR_COST = 0.1"),
        (
            "common/defines/mandate.lua",
            "NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = 57
             NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_TRIBUTARY_DEV = 12
             NDefines.NCountry.PS_STRENGTHEN_GOVERNMENT = 999
             NDefines.NCountry.STRENGTHEN_GOVERNMENT_MERITOCRACY = 8",
        ),
        (
            "common/decrees/order.txt",
            "fund_new_centers_of_education_decree = { cost = 12 duration = 40 modifier = { technology_cost = -0.01 } }
             human_partner = { potential = { FRA = { ai = no } } }
             ai_partner = { potential = { FRA = { ai = yes } } }",
        ),
    ].into_iter().chain(extra.iter().copied()) {
        let path = overlay.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: LayerKind::Dlc,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

#[test]
fn remote_emperor_receives_quotes_without_hidden_tributary_income() {
    let opening = &CELESTIAL_OPENING;
    let mut dip = augustus_core::DiplomacyState::default();
    assert!(dip.add_opening_tributary("ENG", "FRA"));
    let mut world = opening.state().clone().with_diplomacy(dip);
    let mut sim = Simulation::new(opening.start_date());
    sim.advance_days(&mut world, 20, None);
    let date = sim.clock().date();
    let read = |world: World, ids| {
        let state = world.with_visibility_map([], [("ENG".into(), ids)].into());
        let (mut room, client, _, _) = resumable_world(opening, &state, date);
        room.start().unwrap();
        let QueryResponse::Celestial(view) =
            room_query(&mut room, &client, 1, QueryRequest::Celestial)
        else {
            panic!("missing controlled view")
        };
        assert_eq!(
            view.private.as_ref().unwrap().meritocracy,
            state.meritocracy("ENG")
        );
        assert_eq!(
            view.private.as_ref().unwrap().decrees[EDUCATION],
            Ok(state
                .quote_celestial_decree("ENG", EDUCATION, date)
                .unwrap())
        );
        view
    };
    let visible = read(world.clone(), vec![1, 2, 3]);
    let partial = read(world.clone(), vec![1]);
    assert_eq!(visible.seat, partial.seat);
    let income = visible.private.unwrap().mandate_income.unwrap();
    assert!(income.last.is_some() && income.next.is_some());
    let ended = read(world.with_diplomacy(Default::default()), vec![1]);
    let revised = ended.private.unwrap().mandate_income.unwrap();
    assert!(
        partial.private.unwrap().mandate_income.is_none()
            && revised.last.is_none()
            && revised.next.is_some()
    );
}

#[test]
fn advisor_hiring_requires_the_controlling_country_seat_even_while_paused() {
    use augustus_core::lockstep::Proposal;
    let opening = &CELESTIAL_OPENING;
    let date = opening.start_date();
    let mut w = opening.state().clone();
    for country in ["ENG", "FRA"] {
        w.take_loan(country, date).unwrap();
    }
    let (mut room, client, peer, _) = resumable_world(opening, &w, date);
    room.start().unwrap();
    let Message::Launch {
        generation,
        sequence,
    } = receive(&mut room, &client)
    else {
        panic!("missing launch")
    };
    let seat = room.lobby.state.members[&peer].seat.unwrap();
    let read = |r: &mut AuthorityRoom, id| {
        let QueryResponse::Advisors(rows) = room_query(r, &client, id, QueryRequest::Advisors)
        else {
            panic!("missing advisor view")
        };
        assert_eq!(rows.len(), 1);
        rows.into_iter().next().unwrap()
    };
    let own = read(&mut room, 1);
    assert_eq!(own.country, "ENG");
    assert!(own.can_hire && own.hiring > Money::ZERO);
    let Some(QueryResponse::Advisors(host)) = room.query_local(&QueryRequest::Advisors) else {
        panic!("missing host view")
    };
    let foreign = host.into_iter().next().unwrap();
    assert!(foreign.can_hire && foreign.country == "FRA");
    let submit = |expected: augustus_core::AdvisorQuote| {
        client
            .send(Message::SubmitCommand(Proposal {
                generation,
                sequence: sequence + 1,
                seat,
                command: Command::HireAdvisor {
                    country: expected.country.clone(),
                    expected,
                },
            }))
            .unwrap();
    };
    let cash = |r: &AuthorityRoom, tag: &str| r.world().country(tag).unwrap().finances.treasury();
    submit(foreign);
    assert_eq!(read(&mut room, 2), own);
    assert_eq!(
        cash(&room, "FRA"),
        w.country("FRA").unwrap().finances.treasury()
    );
    let initial = cash(&room, "ENG");
    room.local(Message::Control(Control::TakeOver(peer)))
        .unwrap();
    submit(own.clone());
    assert_eq!(
        room_query(&mut room, &client, 3, QueryRequest::Advisors),
        QueryResponse::Error(QueryError::NoCountry)
    );
    assert_eq!(cash(&room, "ENG"), initial);
    room.local(Message::Control(Control::Return(peer))).unwrap();
    assert_eq!(read(&mut room, 4), own);
    submit(own.clone());
    let active = read(&mut room, 5);
    assert!(active.employed);
    assert_eq!(cash(&room, "ENG"), initial - own.hiring);
    submit(own.clone());
    assert_eq!(read(&mut room, 6), active);
    assert_eq!(cash(&room, "ENG"), initial - own.hiring);
    client
        .send(Message::SubmitCommand(Proposal {
            generation,
            sequence: sequence + 2,
            seat,
            command: Command::DismissAdvisor {
                country: "ENG".into(),
                expected: active,
            },
        }))
        .unwrap();
    let replacement = read(&mut room, 7);
    assert!(!replacement.employed);
    assert_ne!(replacement.id, own.id);
    assert_eq!(cash(&room, "ENG"), initial - own.hiring);
}

#[test]
fn paused_ai_takeover_withdraws_decree_quotes_until_control_returns() {
    let id = EDUCATION;
    let opening = &CELESTIAL_OPENING;
    let world = opening
        .state()
        .clone()
        .with_visibility_map([], [("ENG".into(), vec![1, 2, 3])].into());
    let (mut room, client, peer, _) = resumable_world(opening, &world, opening.start_date());
    room.start().unwrap();
    let Message::Launch {
        generation,
        sequence,
    } = receive(&mut room, &client)
    else {
        panic!("missing launch");
    };
    assert!(matches!(
        room_query(&mut room, &client, 101, QueryRequest::Advisors),
        QueryResponse::Advisors(_)
    ));
    let check_tributary = |room: &mut AuthorityRoom, request, controlled| {
        let inbox = room_query(room, &client, request, QueryRequest::TributaryInbox);
        let actions = room_query(
            room,
            &client,
            request + 1,
            QueryRequest::MacroDiplomacy {
                action: augustus_core::DiplomaticAction::OfferTributary,
            },
        );
        if controlled {
            assert!(matches!(inbox, QueryResponse::TributaryInbox(_)));
            assert!(matches!(actions, QueryResponse::MacroDiplomacy(_)));
        } else {
            assert_eq!(inbox, QueryResponse::Error(QueryError::NoCountry));
            assert_eq!(actions, QueryResponse::Error(QueryError::UnavailableTarget));
        }
        let QueryResponse::DiplomacyTarget(view) = room_query(
            room,
            &client,
            request + 2,
            QueryRequest::DiplomacyTarget {
                target: "FRA".into(),
            },
        ) else {
            panic!("known target")
        };
        assert_eq!(view.tributary_trust_delta, controlled.then_some(0));
        assert_eq!(
            view.actions
                .iter()
                .any(|q| q.action == augustus_core::DiplomaticAction::OfferTributary),
            controlled
        );
    };
    check_tributary(&mut room, 110, true);
    let before = room_query(&mut room, &client, 1, QueryRequest::Celestial);
    let QueryResponse::Celestial(view) = &before else {
        panic!("missing controlled view")
    };
    let expected = room
        .world()
        .quote_celestial_decree("ENG", id, opening.start_date())
        .unwrap();
    let private = view.private.as_ref().unwrap();
    assert!(
        private.decrees.contains_key("human_partner")
            && !private.decrees.contains_key("ai_partner"),
        "{:?}",
        private.decrees
    );
    assert!(private.shortfall.is_none());
    assert_eq!(private.decrees[id], Ok(expected.clone()));
    let proposal = augustus_core::lockstep::Proposal {
        generation,
        sequence: sequence + 1,
        seat: room.lobby.state.members[&peer].seat.unwrap(),
        command: Command::EnactCelestialDecree {
            country: "ENG".into(),
            expected,
        },
    };
    assert!(
        matches!(room.query_local(&QueryRequest::Celestial), Some(QueryResponse::Celestial(v)) if v.private.is_none())
    );
    let geography = room_query(&mut room, &client, 2, QueryRequest::AgesOverview);
    room.local(Message::Control(Control::TakeOver(peer)))
        .unwrap();
    client
        .send(Message::SubmitCommand(proposal.clone()))
        .unwrap();
    check_tributary(&mut room, 120, false);
    assert_eq!(
        room_query(&mut room, &client, 102, QueryRequest::Advisors),
        QueryResponse::Error(QueryError::NoCountry)
    );
    assert_eq!(
        room_query(&mut room, &client, 3, QueryRequest::Celestial),
        QueryResponse::Error(QueryError::NoCountry)
    );
    assert_eq!(
        room_query(&mut room, &client, 4, QueryRequest::AgesOverview),
        geography
    );
    room.local(Message::Control(Control::Return(peer))).unwrap();
    assert_eq!(room.simulation().clock().date(), opening.start_date());
    check_tributary(&mut room, 130, true);
    assert!(matches!(
        room_query(&mut room, &client, 103, QueryRequest::Advisors),
        QueryResponse::Advisors(_)
    ));
    assert_eq!(
        room_query(&mut room, &client, 5, QueryRequest::Celestial),
        before
    );
    client.send(Message::SubmitCommand(proposal)).unwrap();
    let paid = room_query(&mut room, &client, 6, QueryRequest::Celestial);
    let QueryResponse::Celestial(active) = &paid else {
        panic!("missing decree")
    };
    let private = active.private.as_ref().unwrap();
    let shortage = private.shortfall.as_ref().unwrap();
    assert_eq!(shortage.cost, 999);
    assert_eq!(
        shortage.military_power,
        room.world().country("ENG").unwrap().monarch_power.mil
    );
    assert!(private.decrees[id].is_err());
    assert!(
        matches!(room.query_local(&QueryRequest::Celestial), Some(QueryResponse::Celestial(v)) if v.private.is_none())
    );
    room.local(Message::Control(Control::TakeOver(peer)))
        .unwrap();
    assert_eq!(
        room_query(&mut room, &client, 7, QueryRequest::Celestial),
        QueryResponse::Error(QueryError::NoCountry)
    );
    room.local(Message::Control(Control::Return(peer))).unwrap();
    assert_eq!(
        room_query(&mut room, &client, 8, QueryRequest::Celestial),
        paid
    );
    assert_eq!(room.simulation().clock().date(), opening.start_date());
}

#[test]
fn room_overviews_quote_only_the_requesting_country() {
    let mut opening = seasons();
    let date = opening.start_date();
    enact_seasons(opening.state_mut(), date);
    let (mut room, client, _) = room_for(&opening);
    room.start().unwrap();
    let QueryResponse::AgesOverview(age) =
        room_query(&mut room, &client, 1, QueryRequest::AgesOverview)
    else {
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
    let QueryResponse::DisastersOverview(d) =
        room_query(&mut room, &client, 2, QueryRequest::DisastersOverview)
    else {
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
    let opening = &BASE;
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

static ESTATES_OPENING: LazyLock<OpeningWorld> = LazyLock::new(estates_opening);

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
fn diet_offers_follow_current_trade_income_across_worlds_and_foreign_grants() {
    use augustus_core::script::{CompareOp, Factor, Metric, ScopeRef, TriggerExpr as T};

    let opening = &ESTATES_OPENING;
    let date = opening.start_date();
    let node = TradeNode {
        members: [1, 2, 5].into(),
        ..Default::default()
    };
    let graph = TradeGraph::new([("bay".into(), node)].into()).unwrap();
    let base = opening.state().clone().with_trade_graph(graph);
    let budget = base.country_monthly_budget("FRA").unwrap();
    assert!(budget.trade > Money::ZERO);
    assert_ne!(
        budget.total_income(),
        base.country_monthly_budget("ENG").unwrap().total_income()
    );
    assert_eq!(budget.trade, base.trade_projection().income["FRA"]);
    let threshold = i64::try_from((budget.total_income() * Money::from(1000)).trunc()).unwrap();

    let mut rules = configured_estate_rules(base.estate_rules().clone());
    rules
        .crown_land
        .interactions
        .push(augustus_core::CrownLandInteractionDef {
            id: "summon_the_diet".into(),
            cooldown_months: 12,
            trigger: T::Always(true),
            effect: vec![],
            ai_will_do: Default::default(),
        });
    let ledger = rules.agendas.get_mut("run_ledger").unwrap();
    ledger.can_select = T::Compare(Metric::YearsOfIncome, CompareOp::Ge, 0);
    ledger.selection_weight.modifiers.push(Factor {
        trigger: T::Scope(
            ScopeRef::CountryTag("FRA".into()),
            Box::new(T::Compare(Metric::MonthlyIncome, CompareOp::Ne, threshold)),
        ),
        factor_milli: 0,
    });
    let world = base.with_estates(rules, EstateState::default());
    let summon = |world: &mut World, country: &str| {
        world
            .execute(
                Command::TriggerCrownLandInteraction {
                    country: country.into(),
                    interaction_id: "summon_the_diet".into(),
                },
                date,
            )
            .unwrap();
        world.estates().countries[country]
            .pending_diet_offers
            .iter()
            .map(|offer| offer.agenda_id.clone())
            .collect::<Vec<_>>()
    };

    let mut isolated = world.clone().with_trade_graph(TradeGraph::default());
    assert_eq!(summon(&mut isolated, "FRA"), ["plant_rows"]);
    assert_eq!(
        summon(&mut world.clone(), "FRA"),
        ["plant_rows", "run_ledger"]
    );

    let mut changed = world;
    assert_eq!(summon(&mut changed, "ENG"), ["plant_rows", "run_ledger"]);
    changed
        .execute(
            Command::GrantEstatePrivilege {
                country: "ENG".into(),
                estate_id: "estate_traders".into(),
                privilege_id: "trade_charter".into(),
            },
            date,
        )
        .unwrap();
    assert!(changed.country_monthly_budget("FRA").unwrap().trade < budget.trade);
    assert_eq!(summon(&mut changed, "FRA"), ["plant_rows"]);
}

#[test]
fn foreign_estate_loyalty_and_crown_land_are_redacted_over_the_wire() {
    let opening = &ESTATES_OPENING;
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
    let opening = &ESTATES_OPENING;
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
        add_fleet(fleets, fra_patrol, "FRA", 6, base_id + 13, Some("dawn"));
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
    let opening = &BASE;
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

fn hre_papacy_opening() -> OpeningWorld {
    use augustus_eu4::content::{ContentLayer, LayerKind, MountSource};
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/country_tags/hre.txt",
            r#"MNG = "countries/Ming.txt""#,
        ),
        ("common/countries/Ming.txt", "color = { 180 40 40 }"),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt religion = catholic elector = yes mercantilism = 15",
        ),
        (
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt religion = catholic elector = yes",
        ),
        (
            "history/countries/MNG - Ming.txt",
            "capital = 6 technology_group = belt religion = catholic",
        ),
        (
            "history/provinces/6 - Moss.txt",
            "owner = MNG controller = MNG add_core = MNG base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
        ),
        ("history/diplomacy/hre.txt", "1444.1.1 = { emperor = FRA }"),
        (
            "common/defines/hre.lua",
            r#"
            NDefines.NDiplomacy.DESIRED_NUM_OF_ELECTORS = 7
            NDefines.NDiplomacy.MAX_FREE_CITIES = 12
            NDefines.NCountry.MAX_PROVINCES_FOR_FREE_CITY = 1
            NDefines.NDiplomacy.HRE_PRINCE_AUTHORITY_THRESHOLD = 25
            NDefines.NDiplomacy.IMPERIAL_AUTHORITY_FROM_PRINCES = 75
            NDefines.NDiplomacy.HRE_FOREIGN_CONTROL_PENALTY = -5
            NDefines.NDiplomacy.HRE_HERETIC_PENALTY = -10
            NDefines.NDiplomacy.LACK_OF_ELECTORS_HIT = -100
            NDefines.NDiplomacy.IMPERIAL_CITY_IA = 0.005
            NDefines.NDiplomacy.EMPEROR_VOTE_DAYS = 60
            NDefines.NDiplomacy.IMPERIAL_REFORM_COST = 50
            NDefines.NDiplomacy.IMPERIAL_REFORM_AUTHORITY_ACCEPTANCE = 1
            NDefines.NReligion.MIN_CARDINALS = 7
            NDefines.NReligion.MAX_CARDINALS = 49
            NDefines.NReligion.MAX_CARDINALS_PER_COUNTRY = 7
            NDefines.NReligion.MINIMUM_DEVELOPMENT_ALLOWED = 10
            NDefines.NReligion.COUNTRY_DEVELOPMENT_DIVIDER = 200
            NDefines.NReligion.INVEST_PAPAL_INFLUENCE = 10
            NDefines.NReligion.MAX_PAPAL_INFLUENCE = 200
            NDefines.NReligion.YEARLY_PAPAL_INFLUENCE_CATHOLIC = 0.5
            NDefines.NReligion.YEARLY_PAPAL_INFLUENCE_PER_CARDINAL = 0.5
            NDefines.NReligion.YEARLY_POPE_INVESTED_INFLUENCE_PER_CARDINAL = 0.1
            NDefines.NReligion.REFORM_DESIRE_PER_YEAR = 0.002
            NDefines.NReligion.PAPAL_TITHE_PERCENTAGE = 0.1
            NDefines.NReligion.BUY_INDULGENCE_COST = 0.5
            NDefines.NReligion.BUY_INDULGENCE_COST_EXCOMMUNICATE_MULTIPLIER = 2
            NDefines.NReligion.BUY_INDULGENCE_DURATION = 5
            NDefines.NReligion.BUY_INDULGENCE_TREASURY_CONTRIBUTION = 0.5
            NDefines.NReligion.EXCOMMUNICATE_ACTION_MONTHS = 36
            NDefines.NReligion.CRUSADE_TIMEOUT_YEARS = 30
            NDefines.NReligion.MIN_PAPAL_INFLUENCE_TO_PREVENT_EXCOMMUNICATION = 50
            NDefines.NReligion.MAX_CHRISTIAN_RELIGIOUS_CENTERS = 3
            NDefines.NReligion.PICK_GOLDEN_BULL_COST = 400
            "#,
        ),
        (
            "common/religions/hre.txt",
            r#"
            christian = {
                catholic = {
                    icon = 1
                    hre_religion = yes
                    papacy = {
                        papal_tag = PAP
                        election_cost = 5
                        seat_of_papacy = 2
                        blessing = { cost = 50 effect = { add_prestige = 1 } }
                        grant = { cost = 100 effect = { add_stability = 1 } }
                        council = { cost = 25 curia_treasury_cost = 5 effect = { add_legitimacy = 1 } }
                    }
                }
                protestant = { icon = 2 hre_heretic_religion = yes date = 1517.10.31 }
            }
            "#,
        ),
        (
            "common/imperial_reforms/hre.txt",
            r#"
            oak = { empire = hre gui_container = nodlc }
            elm = { empire = hre gui_container = nodlc required_reform = oak }
            fir = { empire = hre gui_container = right_branch }
            "#,
        ),
        (
            "common/golden_bulls/hre.txt",
            r#"
            peace = {
                potential = { always = yes }
                trigger = { always = yes }
                modifier = { stability_cost_modifier = -0.1 }
                mechanics = { concord }
            }
            concord = { trigger = { is_emperor = yes } modifier = { prestige = 1 } }
            "#,
        ),
    ] {
        let file = overlay.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:hre".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

fn restored_world(
    base: &World,
    date: GameDate,
    hre: HreState,
    papacy: PapacyState,
    provinces: &[(u32, bool)],
    mercantilism: &[(&str, u32)],
    rng_counts: (u64, u64),
) -> World {
    let custom = base
        .clone()
        .with_hre(base.hre_rules().clone(), hre)
        .with_papacy(base.papacy_rules().clone(), papacy);
    let sim = Simulation::new(date);
    let mut game = serde_json::to_value(SavedGame::capture_observing(&custom, &sim)).unwrap();
    for &(id, hre) in provinces {
        game["provinces"][id.to_string()]["hre"] = json!(hre);
    }
    for &(tag, milli) in mercantilism {
        let country = game["countries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|country| country["tag"] == tag)
            .unwrap();
        country["mercantilism_milli"] = json!(milli);
    }
    let fra = game["countries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|country| country["tag"] == "FRA")
        .unwrap();
    fra["finances"]["treasury"] = serde_json::to_value(Money::from(100_000)).unwrap();
    game["papacy"]["rng"] = json!({"state": 123_456_789u64, "count": rng_counts.0});
    game["monarch_rng"] = json!({"state": 987_654_321u64, "count": rng_counts.1});
    let saved: SavedGame = serde_json::from_value(game).unwrap();
    saved.restore_with_observer(base).unwrap().world
}

fn hre_fixture(date: GameDate) -> HreState {
    HreState {
        emperor: Some("FRA".into()),
        authority_milli: 30_000,
        reform_track: HreReformTrack::Standard,
        enacted_reforms: vec!["oak".into()],
        electors: ["FRA".to_owned(), "ENG".to_owned(), "MNG".to_owned()].into(),
        elector_votes: BTreeMap::from([
            ("FRA".to_owned(), "MNG".to_owned()),
            ("ENG".to_owned(), "FRA".to_owned()),
            ("MNG".to_owned(), "MNG".to_owned()),
        ]),
        vote_cooldowns: BTreeMap::from([
            ("FRA".to_owned(), date.checked_add_days(60).unwrap_or(date)),
            ("ENG".to_owned(), date.checked_add_days(90).unwrap_or(date)),
        ]),
        free_cities: ["ENG".to_owned(), "MNG".to_owned()].into(),
        dominant_religion: "catholic".into(),
        heretic_religion: "protestant".into(),
        religion_locked: true,
        internal_peace: true,
        catholic_league: ["FRA".to_owned(), "MNG".to_owned()].into(),
        protestant_league: ["ENG".to_owned(), "MNG".to_owned()].into(),
        ..Default::default()
    }
}

fn papacy_fixture(date: GameDate) -> PapacyState {
    let mut papacy = PapacyState::default();
    papacy.papal_tag = "PAP".into();
    papacy.controller = Some("FRA".into());
    papacy.curia_treasury = Money::from(500);
    papacy.reform_desire_milli = 20_000;
    papacy.reform_desire_scale_permille = 750;
    papacy.active_golden_bull = Some("peace".into());
    papacy.cardinal_provinces = [2, 5, 6].into();
    papacy.countries = BTreeMap::from([
        (
            "FRA".into(),
            CountryPapacySlot {
                influence_milli: 111_111,
                invested_influence: 20,
                bought_indulgence_until: date.checked_add_months(12),
            },
        ),
        (
            "ENG".into(),
            CountryPapacySlot {
                influence_milli: 77_777,
                invested_influence: 30,
                bought_indulgence_until: date.checked_add_months(24),
            },
        ),
        (
            "MNG".into(),
            CountryPapacySlot {
                influence_milli: 55_555,
                invested_influence: 40,
                bought_indulgence_until: date.checked_add_months(36),
            },
        ),
    ]);
    papacy.excommunicated = BTreeMap::from([("ENG".into(), date), ("MNG".into(), date)]);
    papacy.reformation_centers = BTreeMap::from([
        (2, "protestant".into()),
        (5, "protestant".into()),
        (6, "protestant".into()),
    ]);
    papacy
}

#[test]
fn foreign_papal_influence_and_unexplored_hre_provinces_are_redacted_over_wire() {
    use augustus_core::monthly_imperial_authority_milli;
    let opening = hre_papacy_opening();
    let base = opening.state().clone();
    let date = opening.start_date();
    let authority = restored_world(
        &base,
        date,
        hre_fixture(date),
        papacy_fixture(date),
        &[(2, true), (5, true), (6, true)],
        &[("FRA", 25_000)],
        (19, 23),
    );
    assert_eq!(authority.papacy().rng_count(), 19);
    assert_eq!(authority.papacy().rng_state(), 123_456_789);
    assert_eq!(authority.monarch_rng_count(), 23);
    assert_eq!(authority.monarch_rng_state(), 987_654_321);
    assert_eq!(authority.papacy().reform_desire_scale_permille, 750);
    assert_eq!(
        authority.country("FRA").unwrap().finances.treasury(),
        Money::from(100_000)
    );
    assert!(
        authority.province(2).unwrap().hre
            && authority.province(5).unwrap().hre
            && authority.province(6).unwrap().hre
    );
    let dict = WireDictionary::new(&base).unwrap();

    let visible = |sight: &[u8], id: u32| sight.get(id as usize).copied().unwrap_or(0) > 0;
    let mut fra_sight = vec![2u8; 7];
    fra_sight[0] = 0;
    fra_sight[5] = 0;
    fra_sight[6] = 0;
    let eng_sight = fra_sight.clone();
    let mut mng_sight = vec![0u8; 7];
    mng_sight[6] = 2;

    for (seat, sight) in [
        ("FRA", fra_sight.as_slice()),
        ("ENG", eng_sight.as_slice()),
        ("MNG", mng_sight.as_slice()),
    ] {
        let known_tags: BTreeSet<&str> = if seat == "MNG" {
            ["MNG"].into()
        } else {
            ["ENG", "FRA"].into()
        };
        let known = |tag: &str| known_tags.contains(tag) || tag == seat;
        let expected_electors: BTreeSet<String> = authority
            .hre()
            .electors
            .iter()
            .filter(|tag| known(tag))
            .cloned()
            .collect();
        let expected_votes: BTreeMap<String, String> = authority
            .hre()
            .elector_votes
            .iter()
            .filter(|(elector, candidate)| known(elector) && known(candidate))
            .map(|(elector, candidate)| (elector.clone(), candidate.clone()))
            .collect();
        let expected_free_cities: BTreeSet<String> = authority
            .hre()
            .free_cities
            .iter()
            .filter(|tag| known(tag))
            .cloned()
            .collect();
        let expected_catholic: BTreeSet<String> = authority
            .hre()
            .catholic_league
            .iter()
            .filter(|tag| known(tag))
            .cloned()
            .collect();
        let expected_protestant: BTreeSet<String> = authority
            .hre()
            .protestant_league
            .iter()
            .filter(|tag| known(tag))
            .cloned()
            .collect();
        let expected_members: BTreeSet<String> = authority
            .hre_members()
            .into_iter()
            .filter(|tag| known(tag))
            .map(str::to_owned)
            .collect();
        let target = SeatSyncTarget::Country(seat.into());
        let (baseline, mut cursor) =
            authority.extract_seat_baseline(target.clone(), sight, frame(date));
        let decoded =
            codec::decode_baseline(&dict, &codec::encode_baseline(&dict, &baseline).unwrap())
                .unwrap();
        let mut shadow = base.clone();
        shadow
            .apply_authoritative_baseline(&base, &decoded)
            .unwrap();
        assert_eq!(shadow.papacy().rng_count(), 0);
        assert_eq!(shadow.monarch_rng_count(), 0);
        assert_eq!(shadow.papacy().rng_state(), RandomStream::default().state());
        assert_eq!(shadow.monarch_rng_state(), RandomStream::default().state());
        let own_slot = authority.papacy().countries.get(seat).unwrap();
        let shadow_own = shadow.papacy().countries.get(seat).unwrap();
        assert_eq!(shadow_own, own_slot);
        assert!(shadow_own.influence_milli > 0 && shadow_own.bought_indulgence_until.is_some());
        for (tag, slot) in &shadow.papacy().countries {
            if tag != seat {
                assert_eq!(slot.influence_milli, 0);
                assert!(slot.bought_indulgence_until.is_none());
            }
        }
        if seat == "MNG" {
            assert!(!shadow.papacy().countries.contains_key("FRA"));
            assert!(!shadow.papacy().countries.contains_key("ENG"));
        } else {
            assert!(!shadow.papacy().countries.contains_key("MNG"));
            assert!(!shadow.papacy().excommunicated.contains_key("MNG"));
            assert_eq!(shadow.papacy().excommunicated.get("ENG"), Some(&date));
        }
        let expected_cooldowns: BTreeMap<String, GameDate> = authority
            .hre()
            .vote_cooldowns
            .get(seat)
            .map(|until| (seat.to_owned(), *until))
            .into_iter()
            .collect();
        assert_eq!(shadow.hre().emperor, authority.hre().emperor);
        assert_eq!(
            shadow.hre().authority_milli,
            authority.hre().authority_milli
        );
        assert_eq!(shadow.hre().electors, expected_electors);
        assert_eq!(shadow.hre().elector_votes, expected_votes);
        assert_eq!(shadow.hre().vote_cooldowns, expected_cooldowns);
        assert_eq!(
            shadow.hre().enacted_reforms,
            authority.hre().enacted_reforms
        );
        assert_eq!(shadow.hre().free_cities, expected_free_cities);
        assert_eq!(shadow.hre().catholic_league, expected_catholic);
        assert_eq!(shadow.hre().protestant_league, expected_protestant);
        assert!(shadow.hre().vote_cooldowns.keys().all(|tag| tag == seat));
        if seat != "MNG" {
            assert!(!shadow.hre().electors.contains("MNG"));
            assert!(!shadow.hre().free_cities.contains("MNG"));
            assert!(
                !shadow
                    .hre()
                    .elector_votes
                    .values()
                    .any(|candidate| candidate == "MNG")
            );
            assert!(!shadow.hre().catholic_league.contains("MNG"));
            assert!(!shadow.hre().protestant_league.contains("MNG"));
        }
        if visible(sight, 2) {
            assert!(shadow.province(2).unwrap().hre);
        }
        if visible(sight, 6) {
            assert!(shadow.province(6).unwrap().hre);
        } else {
            assert!(!shadow.province(6).unwrap().hre);
        }
        let initial = &decoded.initial;
        let hre_state = initial.lists.hre_state.as_ref().unwrap();
        assert_eq!(hre_state.electors, expected_electors);
        assert_eq!(hre_state.elector_votes, expected_votes);
        assert_eq!(hre_state.free_cities, expected_free_cities);
        assert_eq!(hre_state.catholic_league, expected_catholic);
        assert_eq!(hre_state.protestant_league, expected_protestant);
        assert_eq!(
            hre_state.vote_cooldowns.keys().cloned().collect::<Vec<_>>(),
            authority
                .hre()
                .vote_cooldowns
                .get(seat)
                .map(|_| vec![seat.to_owned()])
                .unwrap_or_default()
        );
        let papacy_state = initial.lists.papacy_state.as_ref().unwrap();
        assert_eq!(papacy_state.reform_desire_scale_permille, 750);
        assert_eq!(shadow.papacy().reform_desire_scale_permille, 750);
        assert_eq!(
            papacy_state.own.as_ref().unwrap().influence_milli,
            own_slot.influence_milli
        );
        if seat == "MNG" {
            assert_eq!(
                papacy_state
                    .excommunicated
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>(),
                ["MNG".to_owned()]
            );
            assert_eq!(
                papacy_state.invested_by_country,
                BTreeMap::from([("MNG".to_owned(), 40)])
            );
            assert_eq!(papacy_state.cardinal_provinces, [6].into());
            assert_eq!(
                papacy_state.reformation_centers,
                BTreeMap::from([(6, "protestant".to_owned())])
            );
        } else {
            assert_eq!(
                papacy_state
                    .excommunicated
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>(),
                ["ENG".to_owned()]
            );
            assert_eq!(
                papacy_state.invested_by_country,
                BTreeMap::from([("ENG".to_owned(), 30), ("FRA".to_owned(), 20)])
            );
            assert_eq!(papacy_state.cardinal_provinces, [2].into());
            assert_eq!(
                papacy_state.reformation_centers,
                BTreeMap::from([(2, "protestant".to_owned())])
            );
        }
        let QueryResponse::HreOverview(scoped_hre) = authority.execute_query(
            &target,
            sight,
            LedgerPolicy::Standard,
            date,
            &QueryRequest::HreOverview,
        ) else {
            panic!("missing hre overview")
        };
        assert_eq!(
            scoped_hre
                .electors
                .iter()
                .map(|elector| elector.elector.clone())
                .collect::<BTreeSet<_>>(),
            expected_electors
        );
        assert_eq!(
            scoped_hre
                .members
                .iter()
                .map(|member| member.tag.clone())
                .collect::<BTreeSet<_>>(),
            expected_members
        );
        // 同步保留可见的历史名单，概览只标示当日合格的自由市。
        // 此处两名登记国同时为选帝侯，均不享受自由市收益。
        assert!(scoped_hre.free_cities.is_empty());
        assert!(scoped_hre.members.iter().all(|m| !m.is_free_city));
        let scoped_votes: BTreeMap<String, String> = scoped_hre
            .electors
            .iter()
            .filter_map(|elector| {
                elector
                    .vote
                    .clone()
                    .map(|candidate| (elector.elector.clone(), candidate))
            })
            .collect();
        assert_eq!(scoped_votes, expected_votes);
        for elector in &scoped_hre.electors {
            assert_eq!(elector.vote.is_some(), elector.vote_score.is_some());
            if let Some(candidate) = &elector.vote {
                assert!(known(candidate));
            }
        }
        if seat == "FRA" {
            let QueryResponse::PapacyOverview(overview) = authority.execute_query(
                &target,
                sight,
                LedgerPolicy::Standard,
                date,
                &QueryRequest::PapacyOverview,
            ) else {
                panic!("missing papacy overview")
            };
            assert_eq!(overview.own_influence_milli, 111_111);
            assert_eq!(overview.own_invested, 20);
            assert!(overview.own_is_catholic);
            assert_eq!(overview.papacy_factor_permille, 1000);
            assert!(overview.own_election_chance_permille > 0);
            assert_eq!(overview.invest_cost, 10_000);
            assert!(overview.can_invest);
            assert!(!overview.own_influence_breakdown.is_empty());
            assert!(!overview.can_buy_indulgence);
            assert_eq!(
                overview.buy_indulgence_error_code.as_deref(),
                Some("papacy.action_not_allowed")
            );
            assert!(overview.monthly_tithe > Money::ZERO);
            assert_eq!(overview.actions.len(), 3);
            assert_eq!(overview.golden_bulls.len(), 2);
            assert!(
                overview
                    .golden_bulls
                    .iter()
                    .any(|bull| bull.id == "peace" && !bull.mechanics.is_empty())
            );
            let cardinals: Vec<_> = overview
                .cardinals
                .iter()
                .map(|cardinal| cardinal.country.as_str())
                .collect();
            assert!(cardinals.contains(&"FRA") && cardinals.contains(&"ENG"));
            assert!(!cardinals.contains(&"MNG"));
            assert!(!overview.excommunicated.contains(&"MNG".to_owned()));
            assert!(overview.excommunicated.contains(&"ENG".to_owned()));
            let serialized = serde_json::to_string(&overview).unwrap();
            assert!(serialized.contains("111111"));
            assert!(!serialized.contains("77777") && !serialized.contains("55555"));
            let hre_overview = &scoped_hre;
            assert_eq!(hre_overview.emperor.as_deref(), Some("FRA"));
            assert_eq!(hre_overview.authority_milli, 30_000);
            assert_eq!(
                hre_overview.monthly_authority_milli,
                monthly_imperial_authority_milli(&authority).0
            );
            assert!(!hre_overview.authority_breakdown.is_empty());
            assert_eq!(hre_overview.electors.len(), 2);
            let own = hre_overview
                .electors
                .iter()
                .find(|elector| elector.elector == "FRA")
                .unwrap();
            assert!(own.is_own);
            assert_eq!(
                own.vote_cooldown_until,
                Some(date.checked_add_days(60).unwrap())
            );
            assert!(own.vote.is_none() && own.vote_score.is_none());
            let own_score = own.own_score.as_ref().unwrap();
            assert_eq!(
                own_score.score,
                own_score
                    .breakdown
                    .iter()
                    .map(|entry| entry.value)
                    .sum::<i32>()
            );
            let foreign = hre_overview
                .electors
                .iter()
                .find(|elector| elector.elector == "ENG")
                .unwrap();
            assert!(!foreign.is_own && foreign.vote_cooldown_until.is_none());
            assert_eq!(foreign.vote.as_deref(), Some("FRA"));
            assert!(foreign.vote_score.is_some());
            assert!(
                hre_overview
                    .reforms
                    .iter()
                    .any(|reform| reform.id == "oak" && reform.enacted)
            );
            assert!(hre_overview.reforms.iter().any(
                |reform| reform.id == "elm" && reform.required_reform.as_deref() == Some("oak")
            ));
            assert!(
                hre_overview
                    .members
                    .iter()
                    .any(|member| member.tag == "FRA" && member.is_emperor)
            );
            assert!(
                hre_overview
                    .members
                    .iter()
                    .any(|member| member.tag == "ENG")
            );
            assert!(
                !hre_overview
                    .members
                    .iter()
                    .any(|member| member.tag == "MNG")
            );
            assert!(
                !hre_overview
                    .electors
                    .iter()
                    .any(|elector| elector.elector == "MNG")
            );
            assert!(hre_overview.free_cities.is_empty());
            assert!(!hre_overview.can_dismantle && hre_overview.dismantle_error_code.is_some());
        }

        if seat == "FRA" {
            let mut hidden = fra_sight.clone();
            let changes: Vec<_> = authority
                .owned_land_provinces("ENG")
                .filter_map(|id| {
                    let slot = hidden.get_mut(id as usize)?;
                    (*slot > 0).then(|| {
                        *slot = 0;
                        (id, 0)
                    })
                })
                .collect();
            assert!(!changes.is_empty());
            let loss = SightDelta {
                revision: 2,
                changes,
                discovered: vec![],
            };
            let lost = authority.extract_seat_delta(
                &mut cursor,
                frame(date),
                &Default::default(),
                Some(&loss),
            );
            assert!(lost.forgotten.contains("ENG"));
            let mut lost =
                codec::decode_delta(&dict, &codec::encode_delta(&dict, &lost).unwrap()).unwrap();
            lost.lists.papacy_state = None;
            lost.lists.hre_state = None;
            shadow.apply_authoritative_patch(&base, &lost).unwrap();
            assert!(!shadow.papacy().countries.contains_key("ENG"));
            assert_eq!(
                shadow.papacy().countries.get("FRA"),
                authority.papacy().countries.get("FRA")
            );
            assert!(shadow.change_log().domains.contains(DirtyDomains::PAPACY));
        }
    }

    let observer = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    let (observer_base, _) =
        authority.extract_seat_baseline(observer.clone(), &fra_sight, frame(date));
    let observer_hre_state = observer_base.initial.lists.hre_state.as_ref().unwrap();
    assert!(
        observer_hre_state.electors.contains("MNG")
            && observer_hre_state.free_cities.contains("MNG")
            && observer_hre_state
                .elector_votes
                .get("FRA")
                .map(String::as_str)
                == Some("MNG")
    );
    let observer_papacy_state = observer_base.initial.lists.papacy_state.as_ref().unwrap();
    assert_eq!(observer_papacy_state.cardinal_provinces, [2].into());
    let QueryResponse::HreOverview(observer_hre) = authority.execute_query(
        &observer,
        &fra_sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::HreOverview,
    ) else {
        panic!("missing observer hre overview")
    };
    assert!(
        observer_hre
            .electors
            .iter()
            .any(|elector| elector.elector == "MNG")
    );
    assert!(
        observer_hre
            .members
            .iter()
            .any(|member| member.tag == "MNG")
    );
    assert!(observer_hre.free_cities.is_empty());
    // 免去选帝侯后，独立的一省自由市只对本国和观察者可见。
    let mut offices = authority.hre().clone();
    offices.electors.remove("MNG");
    offices.elector_votes.remove("MNG");
    let city = authority
        .clone()
        .with_hre(authority.hre_rules().clone(), offices);
    for (target, sight, visible) in [
        (&observer, &fra_sight, true),
        (&SeatSyncTarget::Country("MNG".into()), &mng_sight, true),
        (&SeatSyncTarget::Country("FRA".into()), &fra_sight, false),
    ] {
        let QueryResponse::HreOverview(view) = city.execute_query(
            target,
            sight,
            LedgerPolicy::Standard,
            date,
            &QueryRequest::HreOverview,
        ) else {
            panic!("missing city overview")
        };
        assert_eq!(view.free_cities.contains(&"MNG".to_owned()), visible);
        assert_eq!(
            view.members
                .iter()
                .any(|m| m.tag == "MNG" && m.is_free_city),
            visible
        );
    }
    assert_eq!(
        observer_hre
            .electors
            .iter()
            .find(|elector| elector.elector == "FRA")
            .and_then(|elector| elector.vote.as_deref()),
        Some("MNG")
    );
    let QueryResponse::PapacyOverview(observer_papacy) = authority.execute_query(
        &observer,
        &fra_sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::PapacyOverview,
    ) else {
        panic!("missing observer papacy overview")
    };
    let fra_target = SeatSyncTarget::Country("FRA".into());
    let QueryResponse::PapacyOverview(fra_overview) = authority.execute_query(
        &fra_target,
        &fra_sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::PapacyOverview,
    ) else {
        panic!("missing FRA papacy overview")
    };
    assert!(
        observer_papacy
            .cardinals
            .iter()
            .any(|cardinal| cardinal.country == "MNG")
    );
    assert!(observer_papacy.monthly_tithe > fra_overview.monthly_tithe);
    assert!(fra_overview.monthly_tithe > Money::ZERO);
    assert!(!fra_overview.can_buy_indulgence);

    let mut expired_papacy = papacy_fixture(date);
    expired_papacy
        .countries
        .get_mut("FRA")
        .unwrap()
        .bought_indulgence_until = None;
    let open_authority = restored_world(
        &base,
        date,
        hre_fixture(date),
        expired_papacy,
        &[(2, true), (5, true), (6, true)],
        &[("FRA", 25_000)],
        (19, 23),
    );
    let QueryResponse::PapacyOverview(open_overview) = open_authority.execute_query(
        &fra_target,
        &fra_sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::PapacyOverview,
    ) else {
        panic!("missing open indulgence overview")
    };
    assert!(open_overview.buy_indulgence_cost > Money::ZERO);
    assert!(open_overview.can_buy_indulgence);
    assert!(open_overview.buy_indulgence_error_code.is_none());
}

#[test]
fn hre_and_papacy_sync_deltas_roundtrip_and_coalesce_within_two_list_bits() {
    use augustus_core::sync::{AuthoritativeDelta, ListPatch};
    use augustus_net::v4::coalesce::CoalescedDelta;
    let opening = hre_papacy_opening();
    let base = opening.state().clone();
    let date = opening.start_date();
    let dict = WireDictionary::new(&base).unwrap();
    let mut sight = vec![2u8; 7];
    sight[0] = 0;
    let target = SeatSyncTarget::Country("FRA".into());
    let (baseline, mut cursor) = base.extract_seat_baseline(target.clone(), &sight, frame(date));
    let mut shadow = base.clone();
    shadow
        .apply_authoritative_baseline(&base, &baseline)
        .unwrap();

    let hre1 = hre_fixture(date);
    let papacy1 = papacy_fixture(date);
    let mut hre2 = hre1.clone();
    hre2.authority_milli = 40_000;
    hre2.enacted_reforms = vec!["oak".into(), "elm".into()];
    hre2.internal_peace = true;
    let mut papacy2 = papacy1.clone();
    papacy2.reform_desire_milli = 30_000;
    papacy2.reform_desire_scale_permille = 1250;
    papacy2.active_golden_bull = Some("concord".into());
    papacy2.countries.get_mut("FRA").unwrap().influence_milli = 120_000;
    let first = restored_world(
        &base,
        date,
        hre1,
        papacy1,
        &[(1, true)],
        &[("FRA", 25_000)],
        (5, 7),
    );
    let second = restored_world(
        &base,
        date,
        hre2,
        papacy2,
        &[(1, false), (6, true)],
        &[("FRA", 30_000)],
        (9, 11),
    );
    let events: Vec<SimulationEvent> = [
        EventKind::MonarchDied {
            country: "FRA".into(),
            old_ruler: "ENG".into(),
            new_ruler: "FRA".into(),
        },
        EventKind::EmperorElected {
            previous: Some("ENG".into()),
            emperor: "FRA".into(),
        },
        EventKind::ImperialReformEnacted {
            emperor: "FRA".into(),
            reform_id: "oak".into(),
        },
        EventKind::HreMembershipChanged {
            country: "ENG".into(),
            joined: true,
        },
        EventKind::HreDismantled {
            dismantler: "ENG".into(),
        },
        EventKind::ElectorateChanged {
            target: "ENG".into(),
            granted: true,
        },
        EventKind::FreeCityChanged {
            target: "ENG".into(),
            granted: false,
        },
        EventKind::CuriaControllerChanged {
            previous: Some("FRA".into()),
            controller: "ENG".into(),
        },
        EventKind::PapalActionUsed {
            country: "FRA".into(),
            action_id: "blessing".into(),
        },
        EventKind::GoldenBullPicked {
            controller: "FRA".into(),
            bull_id: "peace".into(),
        },
        EventKind::ExcommunicationChanged {
            target: "ENG".into(),
            excommunicated: true,
        },
        EventKind::ReformationStarted {
            religion: "protestant".into(),
            origin_province: 6,
        },
    ]
    .into_iter()
    .enumerate()
    .map(|(index, kind)| SimulationEvent {
        seq: index as u64 + 1,
        date,
        kind,
    })
    .collect();
    let log = WorldChangeLog {
        month_ticked: true,
        ..Default::default()
    };
    let events1 = SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &events[..6],
    };
    let delta1 = first.extract_seat_delta(&mut cursor, events1, &log, None);
    let events2 = SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &events[6..],
    };
    let delta2 = second.extract_seat_delta(&mut cursor, events2, &log, None);
    let mut coalesced = CoalescedDelta {
        server_tick: 1,
        clock: Default::default(),
        delta: delta1,
    };
    coalesced.merge(delta2);
    let decoded = codec::decode_delta(
        &dict,
        &codec::encode_delta(&dict, &coalesced.delta).unwrap(),
    )
    .unwrap();
    assert_eq!(decoded.events, events);
    let hre_state = decoded.lists.hre_state.as_ref().unwrap();
    assert_eq!(hre_state.authority_milli, 40_000);
    assert_eq!(
        hre_state.enacted_reforms,
        ["oak".to_owned(), "elm".to_owned()]
    );
    assert!(hre_state.internal_peace);
    assert_eq!(
        hre_state.vote_cooldowns.keys().cloned().collect::<Vec<_>>(),
        ["FRA".to_owned()]
    );
    let papacy_state = decoded.lists.papacy_state.as_ref().unwrap();
    assert_eq!(papacy_state.reform_desire_milli, 30_000);
    assert_eq!(papacy_state.reform_desire_scale_permille, 1250);
    assert_eq!(papacy_state.active_golden_bull.as_deref(), Some("concord"));
    assert_eq!(papacy_state.own.as_ref().unwrap().influence_milli, 120_000);
    assert_eq!(
        decoded.provinces.get(&1).and_then(|patch| patch.hre),
        Some(false)
    );
    assert_eq!(
        decoded.provinces.get(&6).and_then(|patch| patch.hre),
        Some(true)
    );
    assert_eq!(
        decoded
            .countries
            .get("FRA")
            .and_then(|patch| patch.mercantilism_milli),
        Some(30_000)
    );
    shadow.take_change_log();
    shadow.apply_authoritative_patch(&base, &decoded).unwrap();
    assert_eq!(shadow.papacy().rng_count(), 0);
    assert_eq!(shadow.papacy().rng_state(), RandomStream::default().state());
    assert_eq!(shadow.monarch_rng_count(), 0);
    assert_eq!(shadow.monarch_rng_state(), RandomStream::default().state());
    assert_eq!(shadow.papacy().reform_desire_scale_permille, 1250);
    assert_eq!(shadow.papacy().countries["FRA"].influence_milli, 120_000);
    assert_eq!(shadow.papacy().countries["ENG"].influence_milli, 0);
    assert!(
        shadow.papacy().countries["ENG"]
            .bought_indulgence_until
            .is_none()
    );
    assert!(!shadow.province(1).unwrap().hre);
    assert!(shadow.province(6).unwrap().hre);
    assert_eq!(shadow.country("FRA").unwrap().mercantilism_milli, 30_000);
    assert_eq!(shadow.hre().authority_milli, 40_000);
    assert_eq!(
        shadow.hre().enacted_reforms,
        ["oak".to_owned(), "elm".to_owned()]
    );
    assert_eq!(
        shadow
            .hre()
            .vote_cooldowns
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        ["FRA".to_owned()]
    );
    let domains = shadow.change_log().domains;
    assert!(
        domains.contains(DirtyDomains::HRE | DirtyDomains::MAP_CONTROL | DirtyDomains::MODIFIERS)
    );
    assert!(domains.contains(DirtyDomains::TRADE | DirtyDomains::PROVINCE_ECO));

    let minimal = AuthoritativeDelta {
        target,
        date,
        month_ticked: false,
        visibility: vec![],
        provinces: BTreeMap::new(),
        province_progress: BTreeMap::new(),
        countries: BTreeMap::new(),
        forgotten: Default::default(),
        bankrupt_until: BTreeMap::new(),
        own: None,
        budget: None,
        monthly_power: None,
        tables: Default::default(),
        lists: ListPatch {
            hre_state: Some(hre_state.clone()),
            papacy_state: Some(papacy_state.clone()),
            ..Default::default()
        },
        events: vec![],
    };
    let raw = codec::expand(
        &codec::encode_delta(&dict, &minimal).unwrap(),
        codec::MAX_FRAME,
    )
    .unwrap();
    // 空增量以八字节列表掩码和零事件数结尾。表的数量不影响列表与事件的协议契约。
    let empty = AuthoritativeDelta {
        lists: ListPatch::default(),
        ..minimal.clone()
    };
    let empty_wire = codec::expand(
        &codec::encode_delta(&dict, &empty).unwrap(),
        codec::MAX_FRAME,
    )
    .unwrap();
    let mask_offset = empty_wire.len() - 9;
    assert_eq!(&empty_wire[mask_offset..], &[0; 9]);
    let mask = u64::from_le_bytes(raw[mask_offset..mask_offset + 8].try_into().unwrap());
    assert_eq!(mask, (1 << 25) | (1 << 26));
    assert_eq!(mask & !((1 << 25) | (1 << 26)), 0);
    let roundtrip =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &minimal).unwrap()).unwrap();
    assert_eq!(roundtrip.lists, minimal.lists);

    for (index, event) in events.iter().enumerate() {
        let event_delta = AuthoritativeDelta {
            lists: ListPatch::default(),
            events: vec![event.clone()],
            ..minimal.clone()
        };
        let raw = codec::expand(
            &codec::encode_delta(&dict, &event_delta).unwrap(),
            codec::MAX_FRAME,
        )
        .unwrap();
        let mut offset = mask_offset;
        assert_eq!(&raw[offset..offset + 8], &[0; 8]);
        offset += 8;
        assert_eq!(raw[offset], 1);
        offset += 1;
        assert_eq!(raw[offset], event.seq as u8);
        offset += 1;
        offset += 4;
        assert_eq!(raw[offset], 40 + index as u8);
    }
}

#[test]
fn foreign_annexations_and_unexplored_dynamic_nations_are_redacted() {
    use augustus_core::{AnnexationProgress, DynamicCountryKind, DynamicCountryMeta};
    let opening = &BASE;
    let base = opening.state();
    let date = opening.start_date();
    let dict = WireDictionary::new(base).unwrap();
    let mut sight = vec![2; *base.provinces().keys().next_back().unwrap() as usize + 1];
    let (mut setup, _) = base.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &sight,
        frame(date),
    );
    for (tag, id, overlord) in [("C00", 5, "FRA"), ("C01", 6, "ENG")] {
        let p = setup.initial.provinces.get_mut(&id).unwrap();
        p.owner = Some(Some(tag.into()));
        p.controller = p.owner.clone();
        let c = setup.initial.countries.entry(tag.into()).or_default();
        c.capital = Some(Some(id));
        c.absolutism_milli = Some(0);
        c.government = Some(None);
        setup
            .initial
            .lists
            .dynamic_countries
            .get_or_insert_default()
            .insert(
                tag.into(),
                DynamicCountryMeta {
                    kind: DynamicCountryKind::ColonialNation,
                    parent_tag: "ENG".into(),
                    colonial_region: format!("region_{tag}"),
                    color_rgb: [1, 2, 3],
                    name_key: format!("name_{tag}"),
                    founded_on: date,
                },
            );
        setup
            .initial
            .lists
            .own_annexations
            .get_or_insert_default()
            .insert(
                tag.into(),
                AnnexationProgress {
                    overlord: overlord.into(),
                    started_on: date,
                    progress_dip_milli: 1200,
                    total_dip_milli: 5000,
                    paused: false,
                },
            );
    }
    // This unit remains visible even when the last known C00 province is lost.
    let army = setup
        .initial
        .tables
        .armies
        .values_mut()
        .flatten()
        .next()
        .unwrap();
    army.country = "C00".into();
    army.province = 2;
    let army_id = army.id();
    let mut authority = base.clone();
    authority
        .apply_authoritative_baseline(base, &setup)
        .unwrap();
    sight[6] = 0;
    let target = SeatSyncTarget::Country("FRA".into());
    let (hot, _) = authority.extract_seat_baseline(target.clone(), &sight, frame(date));
    let hot = codec::decode_baseline(&dict, &codec::encode_baseline(&dict, &hot).unwrap()).unwrap();
    assert!(hot.initial.countries.contains_key("ENG"));
    let progress = hot.initial.lists.own_annexations.as_ref().unwrap();
    assert_eq!(progress["C00"].progress_dip_milli, 1200);
    assert!(!progress.contains_key("C01"));
    assert!(!hot.initial.provinces.contains_key(&6));
    assert!(
        !hot.initial
            .lists
            .dynamic_countries
            .as_ref()
            .unwrap()
            .contains_key("C01")
    );
    let mut diplomacy = authority.diplomacy().clone();
    diplomacy.add_alliance("FRA", "ENG");
    let allied = authority.clone().with_diplomacy(diplomacy);
    for (seat, expected) in [
        (target.clone(), vec!["C00"]),
        (SeatSyncTarget::Country("ENG".into()), vec!["C01"]),
        (SeatSyncTarget::Country("C00".into()), vec!["C00"]),
        (SeatSyncTarget::Observer { focus: None }, vec!["C00", "C01"]),
    ] {
        let (view, _) = allied.extract_seat_baseline(seat.clone(), &sight, frame(date));
        let projected = view.initial.lists.own_annexations.unwrap();
        assert_eq!(
            projected.keys().map(String::as_str).collect::<Vec<_>>(),
            expected,
            "seat {seat:?}"
        );
    }
    let (start, mut cursor) = base.extract_seat_baseline(target, &sight, frame(date));
    let mut shadow = base.clone();
    shadow.apply_authoritative_baseline(base, &start).unwrap();
    let log = WorldChangeLog {
        month_ticked: true,
        ..Default::default()
    };
    let events = [
        EventKind::AnnexationStarted {
            overlord: "FRA".into(),
            subject: "C00".into(),
            total_dip_milli: 5000,
        },
        EventKind::AnnexationStarted {
            overlord: "ENG".into(),
            subject: "C01".into(),
            total_dip_milli: 5000,
        },
        EventKind::AnnexationCancelled {
            overlord: "ENG".into(),
            subject: "C01".into(),
            reason: augustus_core::AnnexationCancelReason::Manual,
        },
        EventKind::AnnexationCompleted {
            overlord: "ENG".into(),
            subject: "C01".into(),
            provinces: 1,
        },
        EventKind::ColonialNationFormed {
            overlord: "ENG".into(),
            colony: "C01".into(),
            region: "region_C01".into(),
            capital: 6,
            provinces: 1,
        },
    ];
    let history: Vec<_> = events
        .iter()
        .enumerate()
        .map(|(i, kind)| SimulationEvent {
            date,
            seq: i as u64 + 1,
            kind: kind.clone(),
        })
        .collect();
    let delta = authority.extract_seat_delta(
        &mut cursor,
        SeatFrame {
            events: &history,
            ..frame(date)
        },
        &log,
        None,
    );
    let delta = codec::decode_delta(&dict, &codec::encode_delta(&dict, &delta).unwrap()).unwrap();
    assert_eq!(
        delta.events.iter().map(|e| &e.kind).collect::<Vec<_>>(),
        [&events[0], &events[3], &events[4]]
    );
    let incremental = delta.lists.own_annexations.as_ref().unwrap();
    assert_eq!(incremental["C00"], progress["C00"]);
    assert!(!incremental.contains_key("C01"));
    let mut missing = delta.clone();
    missing.lists.dynamic_countries = None;
    assert!(shadow.apply_authoritative_patch(base, &missing).is_err());
    assert!(shadow.country("C00").is_none());
    shadow.apply_authoritative_patch(base, &delta).unwrap();
    let meta = authority
        .country("C00")
        .unwrap()
        .dynamic_meta
        .as_ref()
        .unwrap();
    assert_eq!(
        shadow.country("C00").unwrap().dynamic_meta.as_ref(),
        Some(meta)
    );
    assert_eq!(shadow.province_owner(5).unwrap().tag(), "C00");
    let loss = SightDelta {
        revision: 2,
        changes: vec![(5, 0)],
        discovered: vec![],
    };
    let lost =
        authority.extract_seat_delta(&mut cursor, frame(date), &Default::default(), Some(&loss));
    assert_eq!(shadow.armies()[&army_id].country, "C00");
    shadow.apply_authoritative_patch(base, &lost).unwrap();
    assert_eq!(shadow.armies()[&army_id].province, 2);
    let hide_unit = SightDelta {
        revision: 3,
        changes: vec![(2, 0)],
        discovered: vec![],
    };
    let hidden = authority.extract_seat_delta(
        &mut cursor,
        frame(date),
        &Default::default(),
        Some(&hide_unit),
    );
    shadow.apply_authoritative_patch(base, &hidden).unwrap();
    assert!(!shadow.armies().contains_key(&army_id));
    let stub = shadow.country("C00").unwrap();
    assert_eq!(stub.dynamic_meta.as_ref(), Some(meta));
    assert_eq!(stub.capital, None);
    shadow.apply_authoritative_baseline(base, &hot).unwrap();
    let restored = shadow.country("C00").unwrap();
    assert_eq!(restored.capital, Some(5));
    assert_eq!(restored.dynamic_meta.as_ref(), Some(meta));
    assert!(shadow.country("C01").is_none());
    assert_eq!(shadow.diplomacy().annexations(), progress);

    // A backlogged batch may lose a tag after sending it or before its first delivery.
    use augustus_net::v4::coalesce::ClientSyncQueue;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let _receiver = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let link = V4Link::new(listener.accept().unwrap().0, true).unwrap();
    for registered in [true, false] {
        let mut queue = ClientSyncQueue::default();
        let clock = Default::default();
        if registered {
            assert!(
                !queue
                    .push(1, clock, delta.clone(), &dict, &link, None)
                    .unwrap()
            );
            assert!(
                !queue
                    .push(2, clock, hidden.clone(), &dict, &link, None)
                    .unwrap()
            );
        } else {
            queue.begin(2, None);
        }
        assert!(
            !queue
                .push(3, clock, delta.clone(), &dict, &link, None)
                .unwrap()
        );
        assert_eq!(
            queue
                .push(4, clock, lost.clone(), &dict, &link, None)
                .unwrap(),
            !registered
        );
    }
}

fn government_sync_rules() -> augustus_core::GovernmentRules {
    let mut rules: augustus_core::GovernmentRules = serde_json::from_value(json!({
        "governments": {
            "monarchy": {
                "id": "monarchy",
                "basic_reform": "crown_mechanic",
                "tiers": [
                    {"name": "crown", "reforms": ["alpha_reform", "beta_reform"]},
                    {"name": "council", "reforms": ["gamma_reform"]}
                ],
                "exclusive_groups": [["alpha_reform", "beta_reform"]],
                "legacy_reforms": ["legacy_a"],
                "reform_tiers": {
                    "alpha_reform": 0,
                    "beta_reform": 0,
                    "gamma_reform": 1
                }
            }
        },
        "reforms": {
            "crown_mechanic": {
                "id": "crown_mechanic",
                "flags": {"basic_reform": true, "monarchy": true},
                "government_abilities": ["crown_mechanics"]
            },
            "alpha_reform": {"id": "alpha_reform", "flags": {"monarchy": true}},
            "beta_reform": {"id": "beta_reform", "flags": {"monarchy": true}},
            "gamma_reform": {"id": "gamma_reform", "flags": {"monarchy": true}},
            "legacy_a": {"id": "legacy_a", "flags": {"legacy_government": true}}
        },
        "ranks": {
            "2": {"rank": 2},
            "3": {"rank": 3}
        }
    }))
    .unwrap();
    rules.mechanics.insert(
        "crown_mechanics".into(),
        serde_json::from_value(json!({
            "id": "crown_mechanics",
            "declared_available": true,
            "available": {"always": true},
            "powers": [
                {
                    "id": "authority",
                    "min": -100_000,
                    "max": 150_000,
                    "default": 0,
                    "base_monthly_growth": 0
                },
                {
                    "id": "focus",
                    "max": 100_000,
                    "default": 50_000,
                    "base_monthly_growth": 250_000
                }
            ],
            "interactions": [
                {
                    "id": "spend_authority",
                    "cost_type": "authority",
                    "cost": 10_000,
                    "cooldown_years": 5,
                    "cooldown_token": "shared_focus",
                    "trigger": {"always": true},
                    "effect": [{"add_stability": 1}]
                },
                {
                    "id": "free_action",
                    "cooldown_years": 0,
                    "trigger": {"always": true},
                    "effect": [{"add_stability": 1}]
                }
            ]
        }))
        .unwrap(),
    );
    rules
}

fn government_sync_world() -> (World, GameDate) {
    government_sync_world_with(&[])
}

fn government_sync_world_with(
    states: &[(&str, augustus_core::GovernmentMechanicState)],
) -> (World, GameDate) {
    use augustus_core::{
        GovernmentHistory, GovernmentProgressRules, GovernmentPublic, SAVE_SCHEMA_VERSION,
        SaveCodec, SaveEnvelope, SavedGame, Simulation,
    };
    let opening = &BASE;
    let base = opening
        .state()
        .clone()
        .with_government_rules(government_sync_rules())
        .with_government_progress_rules(GovernmentProgressRules::default());
    let date = opening.start_date();
    let simulation = Simulation::new(date);
    let bytes = SaveCodec::encode_json(&SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: date,
        game: SavedGame::capture(&base, &simulation, "FRA"),
    })
    .unwrap();
    let mut value: Value = serde_json::from_slice(&bytes).unwrap();
    for (tag, progress, slots) in [
        ("FRA", 100_000, vec!["alpha_reform", "000000"]),
        ("ENG", 54_321, vec!["beta_reform", "000000"]),
    ] {
        let country = value["game"]["countries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|country| country["tag"] == tag)
            .unwrap();
        country["reform_progress_milli"] = json!(progress);
        country["government"] = json!({
            "kind": "monarchy",
            "base_rank": 2,
            "slots": slots
                .into_iter()
                .map(|id| if id == "000000" { Value::Null } else { json!(id) })
                .collect::<Vec<_>>(),
            "legacy": null,
        });
    }
    value["game"]["government_history"] = json!({
        "FRA": {
            "ever": ["crown_mechanic", "alpha_reform"],
            "unlocked": ["gamma_reform"],
            "opened": ["crown"],
            "remainder": 777
        },
        "ENG": {
            "ever": ["crown_mechanic", "beta_reform"],
            "unlocked": ["gamma_reform"],
            "opened": ["crown"],
            "remainder": 111
        }
    });
    for (tag, state) in states {
        let country = value["game"]["countries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|country| country["tag"].as_str() == Some(*tag))
            .unwrap();
        country["government_mechanics"] = json!(state);
    }
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    let world = envelope.game.restore(&base).unwrap().world;
    assert_eq!(
        world.government("FRA"),
        Some(&GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: 2,
            slots: vec![Some("alpha_reform".into()), None],
            legacy: None,
        })
    );
    assert_eq!(
        world.government_history("FRA"),
        Some(&GovernmentHistory {
            ever: ["crown_mechanic", "alpha_reform"]
                .into_iter()
                .map(String::from)
                .collect(),
            unlocked: ["gamma_reform"].into_iter().map(String::from).collect(),
            opened: ["crown"].into_iter().map(String::from).collect(),
            remainder: 777,
        })
    );
    (world, date)
}

fn sight(states: &[(u32, u8)]) -> Vec<u8> {
    let mut out = vec![0; 7];
    for &(id, value) in states {
        out[id as usize] = value;
    }
    out
}

#[test]
fn government_public_and_private_fields_follow_seat_visibility() {
    use augustus_core::{
        GovernmentHistory, GovernmentMechanicState, GovernmentPublic, SightDelta,
        sync::{CountryOwnPatch, CountryPublicPatch},
    };
    use augustus_net::v4::codec;
    let (opening, date) = government_sync_world();
    let base = opening.clone();
    let dict = WireDictionary::new(&base).unwrap();
    let fra_sight = sight(&[(1, 2), (2, 2), (3, 2), (4, 0)]);
    let all_sight = vec![2; 7];

    let (fra_baseline, mut fra_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &fra_sight,
        frame(date),
    );
    let fra_wire = codec::encode_baseline(&dict, &fra_baseline).unwrap();
    let fra_decoded = codec::decode_baseline(&dict, &fra_wire).unwrap();
    assert_eq!(
        fra_decoded
            .initial
            .own
            .as_ref()
            .unwrap()
            .reform_progress_milli,
        Some(100_000)
    );
    assert_eq!(
        fra_decoded
            .initial
            .own
            .as_ref()
            .unwrap()
            .government_mechanics,
        Some(GovernmentMechanicState::default())
    );
    assert_eq!(
        fra_decoded.initial.lists.own_government_history,
        Some(Some(GovernmentHistory {
            ever: ["crown_mechanic", "alpha_reform"]
                .into_iter()
                .map(String::from)
                .collect(),
            unlocked: ["gamma_reform"].into_iter().map(String::from).collect(),
            opened: ["crown"].into_iter().map(String::from).collect(),
            remainder: 777,
        }))
    );
    assert!(
        fra_decoded
            .initial
            .countries
            .get("FRA")
            .unwrap()
            .government
            .is_some()
    );
    assert!(!fra_decoded.initial.countries.contains_key("ENG"));
    let mut fra_shadow = base.clone();
    fra_shadow
        .apply_authoritative_baseline(&base, &fra_decoded)
        .unwrap();
    assert_eq!(
        fra_shadow.country("FRA").unwrap().reform_progress_milli,
        100_000
    );
    assert_eq!(
        fra_shadow.government_history("FRA"),
        base.government_history("FRA")
    );
    assert!(fra_shadow.country("ENG").unwrap().government.is_none());
    assert_eq!(fra_shadow.country("ENG").unwrap().reform_progress_milli, 0);
    assert!(fra_shadow.government_history("ENG").is_none());
    assert_eq!(
        fra_shadow.government("FRA"),
        Some(&GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: 2,
            slots: vec![Some("alpha_reform".into()), None],
            legacy: None,
        })
    );

    let (eng_baseline, _eng_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &all_sight,
        frame(date),
    );
    let eng_decoded = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &eng_baseline).unwrap(),
    )
    .unwrap();
    let mut eng_shadow = base.clone();
    eng_shadow
        .apply_authoritative_baseline(&base, &eng_decoded)
        .unwrap();
    assert_eq!(
        eng_shadow.country("ENG").unwrap().reform_progress_milli,
        54_321
    );
    assert_eq!(
        eng_shadow.government_history("ENG"),
        base.government_history("ENG")
    );
    assert!(eng_shadow.country("FRA").unwrap().government.is_some());
    assert_eq!(eng_shadow.country("FRA").unwrap().reform_progress_milli, 0);
    assert!(eng_shadow.government_history("FRA").is_none());

    let (observer_baseline, _observer_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(date),
    );
    let observer_decoded = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &observer_baseline).unwrap(),
    )
    .unwrap();
    assert!(observer_decoded.initial.own.is_none());
    assert!(
        observer_decoded
            .initial
            .lists
            .own_government_history
            .is_none()
    );
    assert!(
        observer_decoded.initial.countries["FRA"]
            .government
            .is_some()
    );
    assert!(
        observer_decoded.initial.countries["ENG"]
            .government
            .is_some()
    );
    let mut observer_shadow = base.clone();
    observer_shadow
        .apply_authoritative_baseline(&base, &observer_decoded)
        .unwrap();
    assert_eq!(
        observer_shadow
            .country("FRA")
            .unwrap()
            .reform_progress_milli,
        0
    );
    assert_eq!(
        observer_shadow
            .country("ENG")
            .unwrap()
            .reform_progress_milli,
        0
    );
    assert!(observer_shadow.government_history("FRA").is_none());
    assert!(observer_shadow.government_history("ENG").is_none());
    assert!(observer_shadow.country("FRA").unwrap().government.is_some());
    assert!(observer_shadow.country("ENG").unwrap().government.is_some());

    // Discovery in the same frame is valid only with explicit public fields.
    let reveal = SightDelta {
        revision: 2,
        changes: vec![(4, 2)],
        discovered: vec![],
    };
    let discovery = base.extract_seat_delta(
        &mut fra_cursor,
        frame(date),
        &Default::default(),
        Some(&reveal),
    );
    assert!(discovery.countries["ENG"].government.is_some());
    let discovery =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &discovery).unwrap()).unwrap();
    let mut corrupt = discovery.clone();
    corrupt.visibility.clear();
    corrupt.provinces.remove(&4);
    let revision = fra_shadow.change_log().revision;
    assert!(
        fra_shadow
            .apply_authoritative_patch(&base, &corrupt)
            .is_err()
    );
    assert_eq!(fra_shadow.change_log().revision, revision);
    assert!(fra_shadow.country("ENG").unwrap().government.is_none());
    fra_shadow
        .apply_authoritative_patch(&base, &discovery)
        .unwrap();
    assert_eq!(
        fra_shadow.country("ENG").unwrap().government,
        base.country("ENG").unwrap().government
    );
    assert_eq!(fra_shadow.country("ENG").unwrap().reform_progress_milli, 0);
    assert!(fra_shadow.government_history("ENG").is_none());

    let log = Default::default();
    let loss = SightDelta {
        revision: 3,
        changes: vec![(4, 0)],
        discovered: vec![],
    };
    let lost = base.extract_seat_delta(&mut fra_cursor, frame(date), &log, Some(&loss));
    assert!(lost.forgotten.contains("ENG"));
    assert!(!lost.countries.contains_key("ENG"));
    let lost = codec::decode_delta(&dict, &codec::encode_delta(&dict, &lost).unwrap()).unwrap();
    fra_shadow.apply_authoritative_patch(&base, &lost).unwrap();
    assert!(fra_shadow.country("ENG").unwrap().government.is_none());
    assert_eq!(fra_shadow.country("ENG").unwrap().reform_progress_milli, 0);
    assert!(fra_shadow.government_history("ENG").is_none());
    let regain = SightDelta {
        revision: 4,
        changes: vec![(4, 2)],
        discovered: vec![],
    };
    let regained = base.extract_seat_delta(&mut fra_cursor, frame(date), &log, Some(&regain));
    assert!(regained.countries["ENG"].government.is_some());
    let regained =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &regained).unwrap()).unwrap();
    fra_shadow
        .apply_authoritative_patch(&base, &regained)
        .unwrap();
    assert_eq!(
        fra_shadow.country("ENG").unwrap().government,
        base.country("ENG").unwrap().government
    );
    assert_eq!(fra_shadow.country("ENG").unwrap().reform_progress_milli, 0);
    assert!(fra_shadow.government_history("ENG").is_none());

    // Explicit clear and zero balance survive the wire; omitting the clear
    // while leaving history or balance behind is rejected before commit.
    let fra_government = base.country("FRA").unwrap().government.clone();
    let clear = augustus_core::sync::AuthoritativeDelta {
        target: SeatSyncTarget::Country("FRA".into()),
        date,
        month_ticked: false,
        visibility: vec![],
        provinces: Default::default(),
        province_progress: Default::default(),
        countries: BTreeMap::from([(
            "FRA".into(),
            CountryPublicPatch {
                government: Some(None),
                ..Default::default()
            },
        )]),
        forgotten: Default::default(),
        bankrupt_until: Default::default(),
        own: Some(CountryOwnPatch {
            reform_progress_milli: Some(0),
            ..Default::default()
        }),
        budget: None,
        monthly_power: None,
        tables: Default::default(),
        lists: augustus_core::sync::ListPatch {
            own_government_history: Some(None),
            ..Default::default()
        },
        events: vec![],
    };
    assert!(fra_government.is_some());
    let clear_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &clear).unwrap()).unwrap();
    let mut bad_clear = clear_wire.clone();
    bad_clear.lists.own_government_history = None;
    let revision = fra_shadow.change_log().revision;
    assert!(
        fra_shadow
            .apply_authoritative_patch(&base, &bad_clear)
            .is_err()
    );
    assert_eq!(fra_shadow.change_log().revision, revision);
    assert!(fra_shadow.country("FRA").unwrap().government.is_some());
    assert_eq!(
        fra_shadow.country("FRA").unwrap().reform_progress_milli,
        100_000
    );
    fra_shadow
        .apply_authoritative_patch(&base, &clear_wire)
        .unwrap();
    assert!(fra_shadow.country("FRA").unwrap().government.is_none());
    assert_eq!(fra_shadow.country("FRA").unwrap().reform_progress_milli, 0);
    assert!(fra_shadow.government_history("FRA").is_none());

    // A seat change replaces the view and rejects a patch bound to the old target.
    fra_shadow
        .apply_authoritative_baseline(&base, &eng_decoded)
        .unwrap();
    assert!(fra_shadow.government_history("FRA").is_none());
    assert_eq!(
        fra_shadow.government_history("ENG"),
        base.government_history("ENG")
    );
    let mut wrong_target = clear_wire.clone();
    wrong_target.target = SeatSyncTarget::Country("FRA".into());
    let revision = fra_shadow.change_log().revision;
    assert!(
        fra_shadow
            .apply_authoritative_patch(&base, &wrong_target)
            .is_err()
    );
    assert_eq!(fra_shadow.change_log().revision, revision);
}

#[test]
fn dynamic_country_registration_requires_explicit_government_public_state() {
    use augustus_core::sync::AuthoritativeBaseline;
    use augustus_core::{DynamicCountryKind, DynamicCountryMeta, GovernmentPublic};
    use augustus_net::v4::codec;
    let (base, date) = government_sync_world();
    let dict = WireDictionary::new(&base).unwrap();
    let sight = vec![2; 7];
    let (mut setup, _) = base.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &sight,
        frame(date),
    );
    let province = setup.initial.provinces.get_mut(&6).unwrap();
    province.owner = Some(Some("C00".into()));
    province.controller = province.owner.clone();
    let country = setup.initial.countries.entry("C00".into()).or_default();
    country.capital = Some(Some(6));
    country.absolutism_milli = Some(0);
    country.government = Some(Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 2,
        slots: vec![Some("alpha_reform".into()), None],
        legacy: None,
    }));
    setup
        .initial
        .lists
        .dynamic_countries
        .get_or_insert_default()
        .insert(
            "C00".into(),
            DynamicCountryMeta {
                kind: DynamicCountryKind::ColonialNation,
                parent_tag: "ENG".into(),
                colonial_region: "region_c00".into(),
                color_rgb: [1, 2, 3],
                name_key: "name_c00".into(),
                founded_on: date,
            },
        );
    let wire =
        codec::decode_baseline(&dict, &codec::encode_baseline(&dict, &setup).unwrap()).unwrap();
    let mut malformed = wire.initial.clone();
    malformed.countries.get_mut("C00").unwrap().government = None;
    let mut shadow = base.clone();
    assert!(
        shadow
            .apply_authoritative_baseline(
                &base,
                &AuthoritativeBaseline {
                    states: wire.states.clone(),
                    initial: malformed,
                }
            )
            .is_err()
    );
    assert!(shadow.country("C00").is_none());
    shadow.apply_authoritative_baseline(&base, &wire).unwrap();
    assert_eq!(
        shadow.country("C00").unwrap().government,
        Some(GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: 2,
            slots: vec![Some("alpha_reform".into()), None],
            legacy: None,
        })
    );
}

#[test]
fn government_reform_delta_is_private_and_coalesces_without_double_progress() {
    use augustus_core::{EventKind, GovernmentReformAction, SimulationEvent};
    use augustus_net::v4::{coalesce::CoalescedDelta, codec};
    let (opening, date) = government_sync_world();
    let mut world = opening.clone();
    let dict = WireDictionary::new(&world).unwrap();
    let all_sight = vec![2; 7];
    let fra_sight = sight(&[(1, 2), (2, 2), (3, 2), (4, 2)]);
    let (fra_baseline, mut fra_cursor) = world.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &fra_sight,
        frame(date),
    );
    let (eng_baseline, mut eng_cursor) = world.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &all_sight,
        frame(date),
    );
    let (observer_baseline, mut observer_cursor) = world.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(date),
    );
    let mut fra_shadow = opening.clone();
    fra_shadow
        .apply_authoritative_baseline(&opening, &fra_baseline)
        .unwrap();
    let mut eng_shadow = opening.clone();
    eng_shadow
        .apply_authoritative_baseline(&opening, &eng_baseline)
        .unwrap();
    let mut observer_shadow = opening.clone();
    observer_shadow
        .apply_authoritative_baseline(&opening, &observer_baseline)
        .unwrap();
    let quote = world.quote_government_reform("FRA", "gamma_reform", date, None);
    assert!(quote.available, "{:?}", quote.reason);
    assert_eq!(quote.action, Some(GovernmentReformAction::Advance));
    assert_eq!(quote.cost_milli, Some(100_000));
    world
        .execute(
            Command::EnactGovernmentReform {
                country: "FRA".into(),
                reform_id: "gamma_reform".into(),
                expected_government: quote.expected_government.clone(),
                expected_current: quote.expected_current.clone(),
                expected_cost_milli: quote.expected_cost_milli,
            },
            date,
        )
        .unwrap();
    assert_eq!(world.country("FRA").unwrap().reform_progress_milli, 0);
    let events = [SimulationEvent {
        date,
        seq: 1,
        kind: EventKind::GovernmentReformChanged {
            country: "FRA".into(),
            tier_id: "council".into(),
            previous: None,
            current: Some("gamma_reform".into()),
        },
    }];
    let log = world.take_change_log();
    let frame = || SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &events,
    };
    let fra_delta = world.extract_seat_delta(&mut fra_cursor, frame(), &log, None);
    let fra_delta =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &fra_delta).unwrap()).unwrap();
    assert_eq!(
        fra_delta.own.as_ref().unwrap().reform_progress_milli,
        Some(0)
    );
    assert_eq!(
        fra_delta.lists.own_government_history,
        Some(Some(world.government_history("FRA").unwrap().clone()))
    );
    assert_eq!(fra_delta.events, events);
    assert_eq!(
        fra_delta.countries["FRA"].government,
        Some(world.country("FRA").unwrap().government.clone())
    );
    let mut coalesced = CoalescedDelta {
        server_tick: 1,
        clock: Default::default(),
        delta: fra_delta.clone(),
    };
    coalesced.merge(fra_delta.clone());
    assert_eq!(
        coalesced.delta.own.as_ref().unwrap().reform_progress_milli,
        Some(0)
    );
    fra_shadow
        .apply_authoritative_patch(&opening, &fra_delta)
        .unwrap();
    assert_eq!(fra_shadow.country("FRA").unwrap().reform_progress_milli, 0);
    assert_eq!(
        fra_shadow.government_history("FRA"),
        world.government_history("FRA")
    );
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government,
        world.country("FRA").unwrap().government
    );

    let eng_delta = world.extract_seat_delta(&mut eng_cursor, frame(), &log, None);
    let observer_delta = world.extract_seat_delta(&mut observer_cursor, frame(), &log, None);
    let eng_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &eng_delta).unwrap()).unwrap();
    let observer_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &observer_delta).unwrap()).unwrap();
    assert!(eng_wire.events.is_empty());
    assert!(observer_wire.events.is_empty());
    assert!(eng_wire.own.is_none());
    assert!(observer_wire.own.is_none());
    assert!(observer_wire.lists.own_government_history.is_none());
    assert!(eng_wire.lists.own_government_history.is_none());
    assert_eq!(
        eng_wire.countries["FRA"].government,
        Some(world.country("FRA").unwrap().government.clone())
    );
    assert_eq!(
        observer_wire.countries["FRA"].government,
        Some(world.country("FRA").unwrap().government.clone())
    );
    eng_shadow
        .apply_authoritative_patch(&opening, &eng_wire)
        .unwrap();
    observer_shadow
        .apply_authoritative_patch(&opening, &observer_wire)
        .unwrap();
    assert_eq!(
        eng_shadow.country("FRA").unwrap().government,
        world.country("FRA").unwrap().government
    );
    assert_eq!(eng_shadow.country("FRA").unwrap().reform_progress_milli, 0);
    assert!(eng_shadow.government_history("FRA").is_none());
    assert_eq!(
        observer_shadow.country("FRA").unwrap().government,
        world.country("FRA").unwrap().government
    );
    assert_eq!(
        observer_shadow
            .country("FRA")
            .unwrap()
            .reform_progress_milli,
        0
    );
    assert!(observer_shadow.government_history("FRA").is_none());

    let mut leaked = observer_wire.clone();
    leaked.lists.own_government_history = Some(world.government_history("FRA").cloned());
    let revision = observer_shadow.change_log().revision;
    assert!(
        observer_shadow
            .apply_authoritative_patch(&opening, &leaked)
            .is_err()
    );
    assert_eq!(observer_shadow.change_log().revision, revision);
    let mut foreign_patch = eng_wire.clone();
    foreign_patch.target = SeatSyncTarget::Country("FRA".into());
    assert!(
        eng_shadow
            .apply_authoritative_patch(&opening, &foreign_patch)
            .is_err()
    );

    // Cross-view coalescing is refused instead of mixing two private views.
    let mut cross = CoalescedDelta {
        server_tick: 1,
        clock: Default::default(),
        delta: fra_delta.clone(),
    };
    let before = cross.delta.clone();
    cross.merge(eng_wire.clone());
    assert_eq!(cross.delta, before);
}

fn sync_mechanic_state(
    serial: u64,
    value_milli: i64,
    remainder_micro: i16,
    frozen: bool,
    cooldown: Option<GameDate>,
) -> augustus_core::GovernmentMechanicState {
    let mut state = augustus_core::GovernmentMechanicState::default();
    if value_milli != 0 || remainder_micro != 0 || frozen {
        state.powers.insert(
            "crown_mechanics".into(),
            BTreeMap::from([(
                "authority".into(),
                augustus_core::PowerBalance::new(value_milli, remainder_micro, frozen),
            )]),
        );
    }
    if let Some(ready_on) = cooldown {
        state.cooldowns.insert("shared_focus".into(), ready_on);
    }
    state.interaction_serial = serial;
    state
}

fn fra_mechanic_state(date: GameDate) -> augustus_core::GovernmentMechanicState {
    let mut state = sync_mechanic_state(
        7,
        12_345,
        500,
        false,
        Some(date.checked_add_months(12).unwrap()),
    );
    state
        .powers
        .get_mut("crown_mechanics")
        .unwrap()
        .insert("focus".into(), augustus_core::PowerBalance::new(0, 0, true));
    state
}

#[test]
fn mechanic_state_baselines_follow_seat_visibility_and_redact_foreign_balances() {
    use augustus_net::v4::codec;
    let date = GameDate::new(1444, 11, 11).unwrap();
    let fra_state = fra_mechanic_state(date);
    let eng_state = sync_mechanic_state(3, 7_777, 100, false, None);
    let (base, date) =
        government_sync_world_with(&[("FRA", fra_state.clone()), ("ENG", eng_state.clone())]);
    assert_eq!(
        base.country("FRA").unwrap().government_mechanics(),
        &fra_state
    );
    assert_eq!(
        base.country("ENG").unwrap().government_mechanics(),
        &eng_state
    );
    let dict = WireDictionary::new(&base).unwrap();
    let fra_sight = sight(&[(1, 2), (2, 2), (3, 2), (4, 0)]);
    let all_sight = vec![2; 7];

    // 本国席位：只收到本国私有行；未知的 ENG 连公开层也不出现。
    let (fra_baseline, mut fra_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &fra_sight,
        frame(date),
    );
    let fra_wire = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &fra_baseline).unwrap(),
    )
    .unwrap();
    assert_eq!(
        fra_wire.initial.own.as_ref().unwrap().government_mechanics,
        Some(fra_state.clone())
    );
    assert!(fra_wire.initial.countries["FRA"].government.is_some());
    assert!(!fra_wire.initial.countries.contains_key("ENG"));
    assert_eq!(
        fra_wire.initial.lists.own_government_history,
        Some(base.government_history("FRA").cloned())
    );
    let mut fra_shadow = base.clone();
    fra_shadow
        .apply_authoritative_baseline(&base, &fra_wire)
        .unwrap();
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        &fra_state
    );
    assert!(
        fra_shadow
            .country("ENG")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert!(fra_shadow.country("ENG").unwrap().government.is_none());

    // 另一已知席位：公开政府可见，但私有余额、冻结与序号不进入该席位影子。
    let (eng_baseline, _eng_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &all_sight,
        frame(date),
    );
    let eng_wire = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &eng_baseline).unwrap(),
    )
    .unwrap();
    assert_eq!(
        eng_wire.initial.own.as_ref().unwrap().government_mechanics,
        Some(eng_state.clone())
    );
    assert!(eng_wire.initial.countries["FRA"].government.is_some());
    assert!(eng_wire.initial.countries["ENG"].government.is_some());
    let mut eng_shadow = base.clone();
    eng_shadow
        .apply_authoritative_baseline(&base, &eng_wire)
        .unwrap();
    assert_eq!(
        eng_shadow.country("ENG").unwrap().government_mechanics(),
        &eng_state
    );
    assert!(
        eng_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert!(eng_shadow.government_history("FRA").is_none());

    // 聚焦观察者只读拿到焦点国私有行；已知他国公开层可见但无私有副本。
    let (focus_baseline, _focus_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &all_sight,
        frame(date),
    );
    let focus_wire = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &focus_baseline).unwrap(),
    )
    .unwrap();
    assert_eq!(
        focus_wire
            .initial
            .own
            .as_ref()
            .unwrap()
            .government_mechanics,
        Some(fra_state.clone())
    );
    assert!(focus_wire.initial.countries["ENG"].government.is_some());
    let mut focus_shadow = base.clone();
    focus_shadow
        .apply_authoritative_baseline(&base, &focus_wire)
        .unwrap();
    assert_eq!(
        focus_shadow.country("FRA").unwrap().government_mechanics(),
        &fra_state
    );
    assert!(
        focus_shadow
            .country("ENG")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert!(focus_shadow.government_history("ENG").is_none());

    // 无焦点观察者没有私有行；热基线清空旧影子中的私有余额。
    let (observer_baseline, _observer_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(date),
    );
    let observer_wire = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &observer_baseline).unwrap(),
    )
    .unwrap();
    assert!(observer_wire.initial.own.is_none());
    assert!(observer_wire.initial.lists.own_government_history.is_none());
    assert!(observer_wire.initial.countries["FRA"].government.is_some());
    assert!(observer_wire.initial.countries["ENG"].government.is_some());
    let mut observer_shadow = base.clone();
    observer_shadow
        .apply_authoritative_baseline(&base, &observer_wire)
        .unwrap();
    for tag in ["FRA", "ENG"] {
        assert!(
            observer_shadow
                .country(tag)
                .unwrap()
                .government_mechanics()
                .is_empty(),
            "observer leaked {tag} private mechanics"
        );
        assert!(observer_shadow.government_history(tag).is_none());
    }

    // 席位内发现/遗忘/重发现不带走私有行。
    let reveal = SightDelta {
        revision: 2,
        changes: vec![(4, 2)],
        discovered: vec![],
    };
    let discovery = base.extract_seat_delta(
        &mut fra_cursor,
        frame(date),
        &Default::default(),
        Some(&reveal),
    );
    let discovery_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &discovery).unwrap()).unwrap();
    assert!(discovery_wire.own.is_none());
    assert!(discovery_wire.countries["ENG"].government.is_some());
    fra_shadow
        .apply_authoritative_patch(&base, &discovery_wire)
        .unwrap();
    assert!(
        fra_shadow
            .country("ENG")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert!(fra_shadow.government_history("ENG").is_none());

    let loss = SightDelta {
        revision: 3,
        changes: vec![(4, 0)],
        discovered: vec![],
    };
    let lost = base.extract_seat_delta(
        &mut fra_cursor,
        frame(date),
        &Default::default(),
        Some(&loss),
    );
    assert!(lost.forgotten.contains("ENG"));
    let lost_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &lost).unwrap()).unwrap();
    fra_shadow
        .apply_authoritative_patch(&base, &lost_wire)
        .unwrap();
    assert!(fra_shadow.country("ENG").unwrap().government.is_none());
    assert!(
        fra_shadow
            .country("ENG")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert!(fra_shadow.government_history("ENG").is_none());
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        &fra_state
    );

    let regain = SightDelta {
        revision: 4,
        changes: vec![(4, 2)],
        discovered: vec![],
    };
    let regained = base.extract_seat_delta(
        &mut fra_cursor,
        frame(date),
        &Default::default(),
        Some(&regain),
    );
    assert!(regained.countries["ENG"].government.is_some());
    let regained_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &regained).unwrap()).unwrap();
    assert!(regained_wire.own.is_none());
    fra_shadow
        .apply_authoritative_patch(&base, &regained_wire)
        .unwrap();
    assert!(fra_shadow.country("ENG").unwrap().government.is_some());
    assert!(
        fra_shadow
            .country("ENG")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );

    // 换席后旧私有行清空，新席拿到自己的行；绑定旧目标的补丁被拒绝。
    fra_shadow
        .apply_authoritative_baseline(&base, &eng_wire)
        .unwrap();
    assert_eq!(
        fra_shadow.country("ENG").unwrap().government_mechanics(),
        &eng_state
    );
    assert!(
        fra_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert!(fra_shadow.government_history("FRA").is_none());
    let revision = fra_shadow.change_log().revision;
    assert!(
        fra_shadow
            .apply_authoritative_patch(&base, &fra_baseline.initial)
            .is_err()
    );
    assert_eq!(fra_shadow.change_log().revision, revision);
    assert_eq!(
        fra_shadow.country("ENG").unwrap().government_mechanics(),
        &eng_state
    );
}

#[test]
fn mechanic_state_patches_enforce_authorization_and_serial_monotonicity() {
    use augustus_core::{
        DynamicCountryKind, DynamicCountryMeta, EventKind, GovernmentPublic, SimulationEvent,
        sync::{CountryOwnPatch, CountryPublicPatch, ProvinceSyncPatch},
    };
    use augustus_net::v4::codec;
    let date = GameDate::new(1444, 11, 11).unwrap();
    let fra_state = fra_mechanic_state(date);
    let eng_state = sync_mechanic_state(3, 7_777, 100, false, None);
    let (base, date) =
        government_sync_world_with(&[("FRA", fra_state.clone()), ("ENG", eng_state.clone())]);
    let dict = WireDictionary::new(&base).unwrap();
    let all_sight = vec![2; 7];
    let (fra_baseline, mut fra_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        frame(date),
    );
    let mut fra_shadow = base.clone();
    fra_shadow
        .apply_authoritative_baseline(&base, &fra_baseline)
        .unwrap();
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        &fra_state
    );

    // 基线必须携带本国私有行；缺失时拒绝且不影响影子与 revision。
    let mut missing_baseline = fra_baseline.clone();
    missing_baseline
        .initial
        .own
        .as_mut()
        .unwrap()
        .government_mechanics = None;
    let mut untouched = base.clone();
    let revision = untouched.change_log().revision;
    assert!(
        untouched
            .apply_authoritative_baseline(&base, &missing_baseline)
            .is_err()
    );
    assert_eq!(untouched.change_log().revision, revision);
    assert_eq!(
        untouched.country("FRA").unwrap().government_mechanics(),
        &fra_state
    );

    // 一帧内合法变更：余额、冻结、冷却与序号整体替换。
    let changed_state = sync_mechanic_state(
        8,
        6_000,
        250,
        true,
        Some(date.checked_add_months(24).unwrap()),
    );
    let (changed_world, _) =
        government_sync_world_with(&[("FRA", changed_state.clone()), ("ENG", eng_state.clone())]);
    let changed_delta =
        changed_world.extract_seat_delta(&mut fra_cursor, frame(date), &Default::default(), None);
    assert_eq!(
        changed_delta.own.as_ref().unwrap().government_mechanics,
        Some(changed_state.clone())
    );
    assert!(
        changed_delta
            .countries
            .values()
            .all(|patch| patch.government.is_none())
    );
    let changed_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &changed_delta).unwrap()).unwrap();
    fra_shadow.take_change_log();
    fra_shadow
        .apply_authoritative_patch(&base, &changed_wire)
        .unwrap();
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        &changed_state
    );
    let domains = fra_shadow.take_change_log().domains;
    assert!(domains.contains(
        DirtyDomains::GOVERNMENT_MECHANICS | DirtyDomains::SCRIPT | DirtyDomains::MODIFIERS
    ));
    assert!(
        !domains.contains(DirtyDomains::GOVERNMENT),
        "private mechanics must not mark A government domain"
    );

    // 序号倒退：拒绝且影子、revision 不变。
    let mut regressed = changed_wire.clone();
    regressed
        .own
        .as_mut()
        .unwrap()
        .government_mechanics
        .as_mut()
        .unwrap()
        .interaction_serial = 6;
    let revision = fra_shadow.change_log().revision;
    assert!(
        fra_shadow
            .apply_authoritative_patch(&base, &regressed)
            .is_err()
    );
    assert_eq!(fra_shadow.change_log().revision, revision);
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        &changed_state
    );

    // 非法状态（未知机制）：解码可过但校验拒绝。
    let mut invalid = changed_wire.clone();
    {
        let state = invalid
            .own
            .as_mut()
            .unwrap()
            .government_mechanics
            .as_mut()
            .unwrap();
        state.interaction_serial = 9;
        state.powers.insert(
            "ghost_mechanics".into(),
            BTreeMap::from([(
                "authority".into(),
                augustus_core::PowerBalance::new(1, 0, false),
            )]),
        );
    }
    assert!(
        fra_shadow
            .apply_authoritative_patch(&base, &invalid)
            .is_err()
    );
    assert_eq!(fra_shadow.change_log().revision, revision);

    // 遗忘冲突：本国不得出现在遗忘集。
    let mut forgotten_conflict = changed_wire.clone();
    forgotten_conflict.forgotten.insert("FRA".into());
    assert!(
        fra_shadow
            .apply_authoritative_patch(&base, &forgotten_conflict)
            .is_err()
    );
    assert_eq!(fra_shadow.change_log().revision, revision);

    // 非本国私有动作事件：拒绝；同一状态换成本国事件可应用。
    let mut foreign_event = changed_wire.clone();
    foreign_event.events = vec![SimulationEvent {
        seq: 1,
        date,
        kind: EventKind::GovernmentReformChanged {
            country: "ENG".into(),
            tier_id: "council".into(),
            previous: None,
            current: Some("gamma_reform".into()),
        },
    }];
    assert!(
        fra_shadow
            .apply_authoritative_patch(&base, &foreign_event)
            .is_err()
    );
    assert_eq!(fra_shadow.change_log().revision, revision);
    let mut own_event = changed_wire.clone();
    own_event.events = vec![SimulationEvent {
        seq: 1,
        date,
        kind: EventKind::GovernmentReformChanged {
            country: "FRA".into(),
            tier_id: "council".into(),
            previous: None,
            current: Some("gamma_reform".into()),
        },
    }];
    {
        let state = own_event
            .own
            .as_mut()
            .unwrap()
            .government_mechanics
            .as_mut()
            .unwrap();
        state.interaction_serial = 9;
        state
            .powers
            .get_mut("crown_mechanics")
            .unwrap()
            .get_mut("authority")
            .unwrap()
            .value_milli = 5_000;
    }
    fra_shadow
        .apply_authoritative_patch(&base, &own_event)
        .unwrap();
    assert_eq!(
        fra_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .power("crown_mechanics", "authority")
            .unwrap()
            .value_milli,
        5_000
    );

    // 无 own 目标携带私有补丁被拒绝。
    let (observer_baseline, _) = base.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(date),
    );
    let observer_wire = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &observer_baseline).unwrap(),
    )
    .unwrap();
    let mut observer_shadow = base.clone();
    observer_shadow
        .apply_authoritative_baseline(&base, &observer_wire)
        .unwrap();
    let mut bad_observer = observer_wire.initial.clone();
    bad_observer.own = Some(CountryOwnPatch {
        government_mechanics: Some(changed_state.clone()),
        ..Default::default()
    });
    let revision = observer_shadow.change_log().revision;
    assert!(
        observer_shadow
            .apply_authoritative_patch(&base, &bad_observer)
            .is_err()
    );
    assert_eq!(observer_shadow.change_log().revision, revision);
    assert!(
        observer_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );

    // 跳号合批 + 动态国家同帧登记：本国拿到最新私有行，新国家没有私有副本。
    let final_state = sync_mechanic_state(12, 2_000, 500, false, None);
    let (final_world, _) =
        government_sync_world_with(&[("FRA", final_state.clone()), ("ENG", eng_state.clone())]);
    let mut final_delta =
        final_world.extract_seat_delta(&mut fra_cursor, frame(date), &Default::default(), None);
    final_delta.lists.dynamic_countries = Some(BTreeMap::from([(
        "C00".into(),
        DynamicCountryMeta {
            kind: DynamicCountryKind::ColonialNation,
            parent_tag: "ENG".into(),
            colonial_region: "region_c00".into(),
            color_rgb: [1, 2, 3],
            name_key: "name_c00".into(),
            founded_on: date,
        },
    )]));
    final_delta.countries.insert(
        "C00".into(),
        CountryPublicPatch {
            capital: Some(Some(6)),
            absolutism_milli: Some(0),
            government: Some(Some(GovernmentPublic {
                kind: "monarchy".into(),
                base_rank: 2,
                slots: vec![Some("alpha_reform".into()), None],
                legacy: None,
            })),
            ..Default::default()
        },
    );
    final_delta.provinces.insert(
        6,
        ProvinceSyncPatch {
            owner: Some(Some("C00".into())),
            controller: Some(Some("C00".into())),
            ..Default::default()
        },
    );
    let final_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &final_delta).unwrap()).unwrap();
    fra_shadow
        .apply_authoritative_patch(&base, &final_wire)
        .unwrap();
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        &final_state
    );
    assert_eq!(
        fra_shadow.country("C00").unwrap().government,
        Some(GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: 2,
            slots: vec![Some("alpha_reform".into()), None],
            legacy: None,
        })
    );
    assert!(
        fra_shadow
            .country("C00")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert!(fra_shadow.government_history("C00").is_none());
}

#[test]
fn legacy_protocol_versions_are_rejected_by_room_handshake() {
    use augustus_net::v4::wire::Versions;
    let opening = &BASE;
    let first = scenario(opening, "MINI_OPENING");
    let handshake = |versions: Versions| {
        let lobby = Lobby::new(
            first.clone(),
            Capacity::default(),
            "Host".into(),
            "Mini".into(),
        )
        .unwrap();
        let mut room =
            AuthorityRoom::new(lobby, opening.state(), None, Default::default()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = V4Link::new(
            TcpStream::connect(listener.local_addr().unwrap()).unwrap(),
            false,
        )
        .unwrap();
        room.attach(V4Link::new(listener.accept().unwrap().0, true).unwrap());
        client
            .send(Message::Hello(Hello {
                versions,
                nickname: "Guest".into(),
                role: Role::Human,
                password: None,
                admin_password: None,
                content: first.content.clone(),
            }))
            .unwrap();
        receive(&mut room, &client)
    };
    use augustus_core::lockstep::{PROTOCOL_VERSION, RULES_VERSION};
    // 同批独立版与组合版都要拒绝，单独更新协议号或规则号也不能进入房间。
    for protocol in 45..=PROTOCOL_VERSION {
        for rules in 44..=RULES_VERSION {
            if (protocol, rules) == (PROTOCOL_VERSION, RULES_VERSION) {
                continue;
            }
            let mut old = json!(Versions::default());
            old["protocol"] = protocol.into();
            old["rules"] = rules.into();
            let Message::Reject(reject) = handshake(serde_json::from_value(old).unwrap()) else {
                panic!("accepted incompatible versions {protocol}/{rules}");
            };
            assert_eq!(reject.code, "version_mismatch");
        }
    }
    let mut old_payload = json!(Versions::default());
    old_payload["protocol"] = (old_payload["protocol"].as_u64().unwrap() - 1).into();
    let mut previous = json!(Versions::default());
    for field in ["protocol", "rules", "schema"] {
        previous[field] = (previous[field].as_u64().unwrap() - 1).into();
    }
    for old in [
        old_payload.to_string().as_str(),
        previous.to_string().as_str(),
        r#"{"transport":4,"protocol":12,"rules":11,"rng":1,"schema":12}"#,
        r#"{"transport":4,"protocol":13,"rules":12,"rng":1,"schema":12}"#,
        r#"{"transport":3,"protocol":13,"rules":12,"rng":1,"schema":13}"#,
    ] {
        let versions: Versions = serde_json::from_str(old).unwrap();
        let Message::Reject(reject) = handshake(versions) else {
            panic!("legacy versions {old} must be rejected")
        };
        assert_eq!(reject.code, "version_mismatch");
    }
    // 正对照：当前版本握手成功。
    assert!(matches!(
        handshake(Versions::default()),
        Message::Welcome { .. }
    ));

    let (mut room, client, peer, token) = resumable_room(opening);
    room.start().unwrap();
    client.finish();
    let deadline = Instant::now() + Duration::from_secs(15);
    while room.lobby.state.members[&peer].status != augustus_net::lobby::Status::Lost {
        room.poll().unwrap();
        assert!(Instant::now() < deadline, "missing disconnect");
        thread::sleep(Duration::from_millis(1));
    }
    let mut resume = |versions| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = V4Link::new(
            TcpStream::connect(listener.local_addr().unwrap()).unwrap(),
            false,
        )
        .unwrap();
        room.attach(V4Link::new(listener.accept().unwrap().0, true).unwrap());
        client
            .send(Message::Resume {
                versions,
                token,
                last_event_seq: 0,
                content: first.content.clone(),
            })
            .unwrap();
        receive(&mut room, &client)
    };
    for old in [old_payload, previous] {
        let Message::Reject(reject) = resume(serde_json::from_value(old).unwrap()) else {
            panic!("old client resumed")
        };
        assert_eq!(reject.code, "version_mismatch");
    }
    assert!(matches!(resume(Versions::default()), Message::Resumed {peer:id,..} if id == peer));
}

#[test]
fn government_interaction_event_wire_is_own_scoped_and_rejects_leaks() {
    use augustus_core::{
        CommandOutcome, DynamicCountryKind, DynamicCountryMeta, EventSink, InteractionExpectation,
        InteractionPaymentExpectation, PowerChange, SimulationEvent,
        lockstep::{FrameError, Host, Proposal},
        sync::{CountryPublicPatch, ProvinceSyncPatch},
    };
    use augustus_net::v4::coalesce::{ClientSyncQueue, CoalescedDelta};

    let (opening, date) = government_sync_world();
    let mut world = opening.clone();
    world
        .change_government_power(
            "FRA",
            "crown_mechanics",
            "authority",
            PowerChange::SetMilli(50_000),
            date,
            None,
            None,
        )
        .unwrap();
    let dict = WireDictionary::new(&world).unwrap();
    let all_sight = vec![2; 7];
    let (fra_baseline, mut fra_cursor) = world.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        frame(date),
    );
    let (eng_baseline, mut eng_cursor) = world.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &all_sight,
        frame(date),
    );
    let focus_target = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    let (focus_baseline, mut focus_cursor) =
        world.extract_seat_baseline(focus_target, &all_sight, frame(date));
    let observer_target = SeatSyncTarget::Observer { focus: None };
    let (observer_baseline, mut observer_cursor) =
        world.extract_seat_baseline(observer_target, &all_sight, frame(date));
    let mut fra_shadow = opening.clone();
    fra_shadow
        .apply_authoritative_baseline(&opening, &fra_baseline)
        .unwrap();
    let mut eng_shadow = opening.clone();
    eng_shadow
        .apply_authoritative_baseline(&opening, &eng_baseline)
        .unwrap();
    assert!(
        eng_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    let mut focus_shadow = opening.clone();
    focus_shadow
        .apply_authoritative_baseline(&opening, &focus_baseline)
        .unwrap();
    let mut observer_shadow = opening.clone();
    observer_shadow
        .apply_authoritative_baseline(&opening, &observer_baseline)
        .unwrap();

    let quote = world
        .quote_government_interaction("FRA", "crown_mechanics", "spend_authority", date, None)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.cooldown_years, Some(5));
    let expected = quote.expected.clone().unwrap();
    assert_eq!(expected.token, "shared_focus");
    assert_eq!(
        expected.payment,
        augustus_core::InteractionPaymentExpectation::Power {
            power_id: "authority".into(),
            cost_milli: 10_000,
            balance_milli: 50_000,
            remainder_micro: 0,
        }
    );
    world.take_change_log();
    let mut sink = EventSink::for_commit();
    let outcome = world
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "FRA".into(),
                mechanic_id: "crown_mechanics".into(),
                interaction_id: "spend_authority".into(),
                expected: expected.clone(),
            },
            date,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .power("crown_mechanics", "authority")
            .unwrap()
            .value_milli,
        40_000
    );
    let ready_on = date.checked_add_months(60).unwrap();
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared_focus"),
        Some(ready_on)
    );
    let events: Vec<SimulationEvent> = sink.drain().collect();
    assert_eq!(
        events,
        vec![SimulationEvent {
            seq: 1,
            date,
            kind: EventKind::GovernmentInteractionUsed {
                country: "FRA".into(),
                mechanic_id: "crown_mechanics".into(),
                interaction_id: "spend_authority".into(),
            },
        }]
    );
    // 同一报价重复提交被序号与余额快照拒绝，不再次发事件或改状态。
    let revision = world.change_log().revision;
    let duplicate = world
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "FRA".into(),
                mechanic_id: "crown_mechanics".into(),
                interaction_id: "spend_authority".into(),
                expected,
            },
            date,
            None,
        )
        .unwrap_err();
    assert_eq!(duplicate.error_code(), "mechanic.stale_quote");
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .power("crown_mechanics", "authority")
            .unwrap()
            .value_milli,
        40_000
    );
    // 席位绑定与实际控制国在接收侧拒绝跨国、错对端与无席位观察者提交。
    let bogus = InteractionExpectation {
        subject_reward: None,
        government_kind: "monarchy".into(),
        serial: 1,
        payment: InteractionPaymentExpectation::None,
        token: "shared_focus".into(),
        ready_on: None,
        cooldown_years: 5,
    };
    let mut seat_world = world.clone();
    let mut host = Host::local(&mut seat_world, 1, Some("FRA")).unwrap();
    let cross_country = host
        .submit(
            1,
            Proposal {
                generation: 1,
                seat: 1,
                sequence: 1,
                command: Command::UseGovernmentInteraction {
                    country: "ENG".into(),
                    mechanic_id: "crown_mechanics".into(),
                    interaction_id: "spend_authority".into(),
                    expected: bogus.clone(),
                },
            },
        )
        .unwrap_err();
    assert!(matches!(cross_country, FrameError::Actor(1)));
    let wrong_peer = host
        .submit(
            2,
            Proposal {
                generation: 1,
                seat: 1,
                sequence: 1,
                command: Command::UseGovernmentInteraction {
                    country: "FRA".into(),
                    mechanic_id: "crown_mechanics".into(),
                    interaction_id: "spend_authority".into(),
                    expected: bogus.clone(),
                },
            },
        )
        .unwrap_err();
    assert!(matches!(wrong_peer, FrameError::Peer(1)));
    assert_eq!(
        host.submit(
            1,
            Proposal {
                generation: 1,
                seat: 1,
                sequence: 1,
                command: Command::UseGovernmentInteraction {
                    country: "FRA".into(),
                    mechanic_id: "crown_mechanics".into(),
                    interaction_id: "spend_authority".into(),
                    expected: bogus.clone(),
                },
            },
        )
        .unwrap(),
        1
    );
    let mut observer_world = world.clone();
    let mut observer_host = Host::local(&mut observer_world, 1, None).unwrap();
    let seatless = observer_host
        .submit(
            1,
            Proposal {
                generation: 1,
                seat: 1,
                sequence: 1,
                command: Command::UseGovernmentInteraction {
                    country: "FRA".into(),
                    mechanic_id: "crown_mechanics".into(),
                    interaction_id: "spend_authority".into(),
                    expected: bogus,
                },
            },
        )
        .unwrap_err();
    assert!(matches!(seatless, FrameError::UnknownSeat(1)));

    let log = world.take_change_log();
    let with_events = || SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &events,
    };
    let fra_delta = world.extract_seat_delta(&mut fra_cursor, with_events(), &log, None);
    let fra_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &fra_delta).unwrap()).unwrap();
    assert_eq!(fra_wire.events, events);
    assert_eq!(
        fra_wire.events[0].kind,
        EventKind::GovernmentInteractionUsed {
            country: "FRA".into(),
            mechanic_id: "crown_mechanics".into(),
            interaction_id: "spend_authority".into(),
        }
    );
    assert_eq!(
        fra_wire
            .own
            .as_ref()
            .unwrap()
            .government_mechanics
            .as_ref()
            .unwrap(),
        world.country("FRA").unwrap().government_mechanics()
    );
    fra_shadow
        .apply_authoritative_patch(&opening, &fra_wire)
        .unwrap();
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        world.country("FRA").unwrap().government_mechanics()
    );

    // 聚焦观察者（只读）同样只收到本国事件与私有行。
    let focus_delta = world.extract_seat_delta(&mut focus_cursor, with_events(), &log, None);
    let focus_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &focus_delta).unwrap()).unwrap();
    assert_eq!(focus_wire.events, events);
    assert!(focus_wire.own.is_some());
    focus_shadow
        .apply_authoritative_patch(&opening, &focus_wire)
        .unwrap();
    assert_eq!(
        focus_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );

    // 另一已知国家席位与无焦点观察者都收不到本国事件或私有账本。
    let eng_delta = world.extract_seat_delta(&mut eng_cursor, with_events(), &log, None);
    let eng_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &eng_delta).unwrap()).unwrap();
    assert!(eng_wire.events.is_empty());
    assert!(eng_wire.own.is_none());
    let observer_delta = world.extract_seat_delta(&mut observer_cursor, with_events(), &log, None);
    let observer_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &observer_delta).unwrap()).unwrap();
    assert!(observer_wire.events.is_empty());
    assert!(observer_wire.own.is_none());

    // 向非本国席位注入本国事件：整笔拒绝且影子、revision 不变，随后好补丁仍可应用。
    let revision = eng_shadow.change_log().revision;
    let mut eng_leak = eng_wire.clone();
    eng_leak.events = events.clone();
    assert!(
        eng_shadow
            .apply_authoritative_patch(&opening, &eng_leak)
            .is_err()
    );
    assert_eq!(eng_shadow.change_log().revision, revision);
    assert!(
        eng_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    eng_shadow
        .apply_authoritative_patch(&opening, &eng_wire)
        .unwrap();
    assert!(
        eng_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert!(
        eng_shadow
            .country("ENG")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    let revision = observer_shadow.change_log().revision;
    let mut observer_leak = observer_wire.clone();
    observer_leak.events = events.clone();
    assert!(
        observer_shadow
            .apply_authoritative_patch(&opening, &observer_leak)
            .is_err()
    );
    assert_eq!(observer_shadow.change_log().revision, revision);
    observer_shadow
        .apply_authoritative_patch(&opening, &observer_wire)
        .unwrap();
    assert!(
        observer_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    // 换席目标错配同样拒绝携带本国事件的补丁。
    let mut wrong_seat = fra_wire.clone();
    wrong_seat.target = SeatSyncTarget::Country("ENG".into());
    let revision = eng_shadow.change_log().revision;
    assert!(
        eng_shadow
            .apply_authoritative_patch(&opening, &wrong_seat)
            .is_err()
    );
    assert_eq!(eng_shadow.change_log().revision, revision);

    // 动态国家同帧登记 + 本国事件：事件泄露整笔拒绝；好补丁应用后新国家无私有复制。
    let mut dynamic_leak = eng_wire.clone();
    dynamic_leak.lists.dynamic_countries = Some(BTreeMap::from([(
        "C00".into(),
        DynamicCountryMeta {
            kind: DynamicCountryKind::ColonialNation,
            parent_tag: "ENG".into(),
            colonial_region: "region_c00".into(),
            color_rgb: [1, 2, 3],
            name_key: "name_c00".into(),
            founded_on: date,
        },
    )]));
    dynamic_leak.countries.insert(
        "C00".into(),
        CountryPublicPatch {
            capital: Some(Some(6)),
            absolutism_milli: Some(0),
            government: Some(Some(augustus_core::GovernmentPublic {
                kind: "monarchy".into(),
                base_rank: 2,
                slots: vec![Some("alpha_reform".into()), None],
                legacy: None,
            })),
            ..Default::default()
        },
    );
    dynamic_leak.provinces.insert(
        6,
        ProvinceSyncPatch {
            owner: Some(Some("C00".into())),
            controller: Some(Some("C00".into())),
            ..Default::default()
        },
    );
    let mut rejected_dynamic = dynamic_leak.clone();
    rejected_dynamic.events = events.clone();
    let revision = eng_shadow.change_log().revision;
    assert!(
        eng_shadow
            .apply_authoritative_patch(&opening, &rejected_dynamic)
            .is_err()
    );
    assert_eq!(eng_shadow.change_log().revision, revision);
    eng_shadow
        .apply_authoritative_patch(&opening, &dynamic_leak)
        .unwrap();
    assert!(eng_shadow.country("C00").is_some());
    assert!(
        eng_shadow
            .country("C00")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert!(
        eng_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );

    // 合批与续流保留事件 58 的顺序与内容。
    let mut merged = CoalescedDelta {
        server_tick: 1,
        clock: Default::default(),
        delta: fra_delta.clone(),
    };
    let second_event = SimulationEvent {
        seq: 2,
        date,
        kind: EventKind::GovernmentInteractionUsed {
            country: "FRA".into(),
            mechanic_id: "crown_mechanics".into(),
            interaction_id: "free_action".into(),
        },
    };
    let mut second_delta = CoalescedDelta {
        server_tick: 2,
        clock: Default::default(),
        delta: world.extract_seat_delta(&mut fra_cursor, frame(date), &Default::default(), None),
    };
    second_delta.delta.events = vec![second_event.clone()];
    merged.merge(second_delta.delta);
    assert_eq!(merged.delta.events, vec![events[0].clone(), second_event]);

    // 断线续传事件环按序号重放事件 58，且不会重复返回已确认事件。
    let mut resume = ClientSyncQueue::default();
    let mut replayed = vec![SimulationEvent {
        seq: 0,
        date,
        kind: events[0].kind.clone(),
    }];
    resume.remember(&mut replayed);
    assert_eq!(replayed[0].seq, 1);
    assert_eq!(resume.last_event_seq, 1);
    let resumed = resume.begin(2, Some(0));
    assert_eq!(resumed, replayed);
    assert_eq!(
        resumed[0].kind,
        EventKind::GovernmentInteractionUsed {
            country: "FRA".into(),
            mechanic_id: "crown_mechanics".into(),
            interaction_id: "spend_authority".into(),
        }
    );
    assert!(resume.begin(3, Some(1)).is_empty());

    // 坏补丁被拒后好补丁仍可应用；查询只投影本国私有账本，不泄露他国快照。
    let QueryResponse::GovernmentMechanics(own_view) = fra_shadow.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("expected FRA mechanics view");
    };
    assert_eq!(own_view.country, "FRA");
    assert_eq!(own_view.mechanics[0].powers[0].value_milli, Some(40_000));
    let own_spend = &own_view.mechanics[0].interactions[0];
    assert_eq!(own_spend.expected.as_ref().unwrap().serial, 1);
    assert_eq!(own_spend.ready_on, Some(ready_on));
    assert_eq!(
        own_spend.block,
        Some(augustus_core::MechanicBlock::Cooldown)
    );
    let QueryResponse::GovernmentMechanics(foreign_shadow_view) = eng_shadow.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("expected FRA mechanics view on foreign shadow");
    };
    assert_eq!(
        foreign_shadow_view.mechanics[0].powers[0].value_milli,
        Some(0)
    );
    assert_eq!(
        foreign_shadow_view.mechanics[0].interactions[0]
            .expected
            .as_ref()
            .unwrap()
            .serial,
        0
    );
    let QueryResponse::GovernmentMechanics(eng_own_view) = eng_shadow.execute_query(
        &SeatSyncTarget::Country("ENG".into()),
        &all_sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("expected ENG mechanics view");
    };
    assert_eq!(eng_own_view.mechanics[0].powers[0].value_milli, Some(0));
    assert!(
        !serde_json::to_string(&*foreign_shadow_view)
            .unwrap()
            .contains("40000")
    );
    assert!(
        !serde_json::to_string(&*eng_own_view)
            .unwrap()
            .contains("40000")
    );
}

#[test]
fn government_mechanics_query_projects_only_own_private_state() {
    use augustus_core::{MechanicBlock, SightDelta};
    let date = GameDate::new(1444, 11, 11).unwrap();
    let fra_state = fra_mechanic_state(date);
    let eng_state = sync_mechanic_state(3, 7_777, 100, false, None);
    let (base, date) =
        government_sync_world_with(&[("FRA", fra_state.clone()), ("ENG", eng_state.clone())]);
    let fra_sight = sight(&[(1, 2), (2, 2), (3, 2), (4, 0)]);
    let all_sight = vec![2; 7];
    let query = |world: &World, target: SeatSyncTarget, visibility: &[u8], policy: LedgerPolicy| {
        world.execute_query(
            &target,
            visibility,
            policy,
            date,
            &QueryRequest::GovernmentMechanics,
        )
    };
    let fra_target = SeatSyncTarget::Country("FRA".into());
    let eng_target = SeatSyncTarget::Country("ENG".into());
    let focus_fra = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    let focus_eng = SeatSyncTarget::Observer {
        focus: Some("ENG".into()),
    };
    let observer_none = SeatSyncTarget::Observer { focus: None };
    let QueryResponse::GovernmentMechanics(fra) = query(
        &base,
        fra_target.clone(),
        &fra_sight,
        LedgerPolicy::Standard,
    ) else {
        panic!("expected FRA mechanics view");
    };
    assert_eq!(fra.country, "FRA");
    assert!(!fra.read_only && fra.can_submit);
    assert_eq!(fra.mechanics[0].id, "crown_mechanics");
    assert_eq!(fra.mechanics[0].eligible, Some(true));
    assert!(fra.mechanics[0].supported);
    let fra_authority = &fra.mechanics[0].powers[0];
    assert_eq!(fra_authority.value_milli, Some(12_345));
    assert_eq!(fra_authority.remainder_micro, Some(500));
    assert_eq!(fra_authority.frozen, Some(false));
    let fra_focus = &fra.mechanics[0].powers[1];
    assert_eq!(fra_focus.value_milli, Some(0));
    assert_eq!(fra_focus.frozen, Some(true));
    let fra_spend = &fra.mechanics[0].interactions[0];
    assert_eq!(fra_spend.block, Some(MechanicBlock::Cooldown));
    let ready_on = date.checked_add_months(12).unwrap();
    assert_eq!(fra_spend.ready_on, Some(ready_on));
    assert_eq!(fra_spend.group_ready_on, Some(ready_on));
    assert!(!fra_spend.can_submit);
    let fra_expected = fra_spend.expected.as_ref().unwrap();
    assert_eq!(fra_expected.serial, 7);
    assert_eq!(fra_expected.ready_on, Some(ready_on));
    assert_eq!(
        fra_expected.payment,
        augustus_core::InteractionPaymentExpectation::Power {
            power_id: "authority".into(),
            cost_milli: 10_000,
            balance_milli: 12_345,
            remainder_micro: 500,
        }
    );
    let fra_free = &fra.mechanics[0].interactions[1];
    assert!(fra_free.available && fra_free.can_submit);
    assert_eq!(fra_free.expected.as_ref().unwrap().serial, 7);
    let fra_json = serde_json::to_string(&*fra).unwrap();
    assert!(!fra_json.contains("7777"));
    assert!(!fra_json.contains("ENG"));
    // 受限账本不削弱本国私有视图，但同样不泄露他国。
    let QueryResponse::GovernmentMechanics(fra_limited) =
        query(&base, fra_target.clone(), &fra_sight, LedgerPolicy::Limited)
    else {
        panic!("expected limited FRA view");
    };
    assert_eq!(*fra_limited, *fra);

    // 另一席位只看到自己的私有余额、序号与冷却。
    let QueryResponse::GovernmentMechanics(eng) = query(
        &base,
        eng_target.clone(),
        &all_sight,
        LedgerPolicy::Standard,
    ) else {
        panic!("expected ENG mechanics view");
    };
    assert_eq!(eng.country, "ENG");
    let eng_authority = &eng.mechanics[0].powers[0];
    assert_eq!(eng_authority.value_milli, Some(7_777));
    assert_eq!(eng_authority.remainder_micro, Some(100));
    let eng_spend = &eng.mechanics[0].interactions[0];
    assert_eq!(eng_spend.ready_on, None);
    assert_eq!(eng_spend.block, Some(MechanicBlock::InsufficientPower));
    assert_eq!(eng_spend.affordable, Some(false));
    assert_eq!(eng_spend.expected.as_ref().unwrap().serial, 3);
    assert_eq!(
        eng_spend.expected.as_ref().unwrap().payment,
        augustus_core::InteractionPaymentExpectation::Power {
            power_id: "authority".into(),
            cost_milli: 10_000,
            balance_milli: 7_777,
            remainder_micro: 100,
        }
    );
    let eng_json = serde_json::to_string(&*eng).unwrap();
    assert!(!eng_json.contains("12345"));
    assert!(!eng_json.contains("FRA"));

    // 聚焦观察者只读可读报价，但 can_submit=false；他国/无焦点/未知焦点不可见。
    let QueryResponse::GovernmentMechanics(focus_fra_view) =
        query(&base, focus_fra.clone(), &all_sight, LedgerPolicy::Standard)
    else {
        panic!("expected focused observer view");
    };
    assert_eq!(focus_fra_view.country, "FRA");
    assert!(focus_fra_view.read_only);
    assert!(!focus_fra_view.can_submit);
    assert_eq!(focus_fra_view.mechanics.len(), fra.mechanics.len());
    assert_eq!(
        focus_fra_view.mechanics[0].interactions[0].quote,
        fra.mechanics[0].interactions[0].quote
    );
    for interaction in &focus_fra_view.mechanics[0].interactions {
        assert!(!interaction.can_submit);
    }
    assert!(
        !serde_json::to_string(&*focus_fra_view)
            .unwrap()
            .contains("7777")
    );
    let QueryResponse::GovernmentMechanics(focus_eng_view) =
        query(&base, focus_eng, &all_sight, LedgerPolicy::Standard)
    else {
        panic!("expected focused ENG observer view");
    };
    assert_eq!(focus_eng_view.country, "ENG");
    assert!(focus_eng_view.read_only);
    assert_eq!(
        focus_eng_view.mechanics[0].powers[0].value_milli,
        Some(7_777)
    );
    assert!(
        !serde_json::to_string(&*focus_eng_view)
            .unwrap()
            .contains("12345")
    );
    assert_eq!(
        query(
            &base,
            observer_none.clone(),
            &all_sight,
            LedgerPolicy::Standard
        ),
        QueryResponse::Error(QueryError::NoCountry)
    );
    assert_eq!(
        query(
            &base,
            SeatSyncTarget::Observer {
                focus: Some("ZZZ".into())
            },
            &all_sight,
            LedgerPolicy::Standard
        ),
        QueryResponse::Error(QueryError::NoCountry)
    );

    // Route A 影子：本国基线带私有行；他国席位基线不含本国私有行；换席清空旧私有行。
    let (fra_baseline, mut fra_cursor) =
        base.extract_seat_baseline(fra_target.clone(), &all_sight, frame(date));
    let mut fra_shadow = base.clone();
    fra_shadow
        .apply_authoritative_baseline(&base, &fra_baseline)
        .unwrap();
    let QueryResponse::GovernmentMechanics(shadow_fra) = query(
        &fra_shadow,
        fra_target.clone(),
        &all_sight,
        LedgerPolicy::Standard,
    ) else {
        panic!("expected shadow FRA view");
    };
    assert_eq!(shadow_fra, fra);
    let QueryResponse::GovernmentMechanics(shadow_focus) =
        query(&fra_shadow, focus_fra, &all_sight, LedgerPolicy::Standard)
    else {
        panic!("expected shadow focused observer view");
    };
    assert!(shadow_focus.read_only && !shadow_focus.can_submit);
    assert_eq!(
        shadow_focus.mechanics[0].powers[0].value_milli,
        Some(12_345)
    );

    let (eng_baseline, _eng_cursor) =
        base.extract_seat_baseline(eng_target.clone(), &all_sight, frame(date));
    let mut eng_shadow = base.clone();
    eng_shadow
        .apply_authoritative_baseline(&base, &eng_baseline)
        .unwrap();
    let QueryResponse::GovernmentMechanics(shadow_foreign_fra) = query(
        &eng_shadow,
        fra_target.clone(),
        &all_sight,
        LedgerPolicy::Standard,
    ) else {
        panic!("expected foreign-seat shadow FRA view");
    };
    assert_eq!(
        shadow_foreign_fra.mechanics[0].powers[0].value_milli,
        Some(0),
        "foreign seat shadow must not hold FRA private balance"
    );
    assert_eq!(
        shadow_foreign_fra.mechanics[0].interactions[0]
            .expected
            .as_ref()
            .unwrap()
            .serial,
        0
    );
    assert_eq!(
        shadow_foreign_fra.mechanics[0].interactions[0].ready_on,
        None
    );
    let QueryResponse::GovernmentMechanics(shadow_eng) = query(
        &eng_shadow,
        eng_target.clone(),
        &all_sight,
        LedgerPolicy::Standard,
    ) else {
        panic!("expected shadow ENG view");
    };
    assert_eq!(shadow_eng, eng);

    // 换席（应用本国基线到旧席位影子）后旧席私有行被清空，新席看到自己的账本。
    eng_shadow
        .apply_authoritative_baseline(&base, &fra_baseline)
        .unwrap();
    let QueryResponse::GovernmentMechanics(switched_fra) =
        query(&eng_shadow, fra_target, &all_sight, LedgerPolicy::Standard)
    else {
        panic!("expected switched FRA view");
    };
    assert_eq!(
        switched_fra.mechanics[0].powers[0].value_milli,
        Some(12_345)
    );
    let QueryResponse::GovernmentMechanics(switched_eng) =
        query(&eng_shadow, eng_target, &all_sight, LedgerPolicy::Standard)
    else {
        panic!("expected switched ENG view");
    };
    assert_eq!(
        switched_eng.mechanics[0].powers[0].value_milli,
        Some(0),
        "old ENG private balance must be cleared after seat switch"
    );
    assert_eq!(
        switched_eng.mechanics[0].interactions[0]
            .expected
            .as_ref()
            .unwrap()
            .serial,
        0
    );

    // 同席内发现/重发现/遗忘他国不改变本国私有投影，也不带入他国私有行。
    let reveal = SightDelta {
        revision: 2,
        changes: vec![(4, 2)],
        discovered: vec![],
    };
    let discovery = base.extract_seat_delta(
        &mut fra_cursor,
        frame(date),
        &Default::default(),
        Some(&reveal),
    );
    fra_shadow
        .apply_authoritative_patch(&base, &discovery)
        .unwrap();
    let QueryResponse::GovernmentMechanics(after_discovery) = query(
        &fra_shadow,
        SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        LedgerPolicy::Standard,
    ) else {
        panic!("expected FRA view after discovery");
    };
    assert_eq!(
        after_discovery.mechanics[0].powers[0].value_milli,
        Some(12_345)
    );
    assert!(
        !serde_json::to_string(&*after_discovery)
            .unwrap()
            .contains("7777")
    );
    assert!(
        fra_shadow
            .country("ENG")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    let loss = SightDelta {
        revision: 3,
        changes: vec![(4, 0)],
        discovered: vec![],
    };
    let lost = base.extract_seat_delta(
        &mut fra_cursor,
        frame(date),
        &Default::default(),
        Some(&loss),
    );
    fra_shadow.apply_authoritative_patch(&base, &lost).unwrap();
    let regain = SightDelta {
        revision: 4,
        changes: vec![(4, 2)],
        discovered: vec![],
    };
    let regained = base.extract_seat_delta(
        &mut fra_cursor,
        frame(date),
        &Default::default(),
        Some(&regain),
    );
    fra_shadow
        .apply_authoritative_patch(&base, &regained)
        .unwrap();
    let QueryResponse::GovernmentMechanics(after_regain) = query(
        &fra_shadow,
        SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        LedgerPolicy::Standard,
    ) else {
        panic!("expected FRA view after regain");
    };
    assert_eq!(
        after_regain.mechanics[0].powers[0].value_milli,
        Some(12_345)
    );
    assert!(
        fra_shadow
            .country("ENG")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
}

#[test]
fn government_mechanics_query_blob_scopes_to_requesting_seat() {
    fn query_over_wire(
        room: &mut AuthorityRoom,
        client: &V4Link,
        request_id: u64,
        request: QueryRequest,
    ) -> QueryResponse {
        use augustus_net::v4::wire::QueryRequestPayload;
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
            assert!(Instant::now() < deadline, "missing mechanics query reply");
            thread::sleep(Duration::from_millis(1));
        }
    }
    let date = GameDate::new(1444, 11, 11).unwrap();
    let fra_state = fra_mechanic_state(date);
    let eng_state = sync_mechanic_state(3, 7_777, 100, false, None);
    let (world, date) = government_sync_world_with(&[("FRA", fra_state), ("ENG", eng_state)]);
    let mut opening = BASE.clone();
    *opening.state_mut() = world;
    let (mut room, client, _) = room_for(&opening);
    room.start().unwrap();
    // 客户端席位（ENG）通过 QueryBlob 只拿到自己的私有账本。
    let QueryResponse::GovernmentMechanics(eng) =
        query_over_wire(&mut room, &client, 1, QueryRequest::GovernmentMechanics)
    else {
        panic!("expected ENG mechanics view over wire");
    };
    assert_eq!(eng.country, "ENG");
    assert_eq!(eng.mechanics[0].powers[0].value_milli, Some(7_777));
    assert_eq!(
        eng.mechanics[0].interactions[0]
            .expected
            .as_ref()
            .unwrap()
            .serial,
        3
    );
    let eng_json = serde_json::to_string(&*eng).unwrap();
    assert!(!eng_json.contains("12345"));
    assert!(!eng_json.contains("FRA"));
    // 主机席位（FRA）只拿到自己的私有账本、冷却与序号。
    let Some(QueryResponse::GovernmentMechanics(fra)) =
        room.query_local(&QueryRequest::GovernmentMechanics)
    else {
        panic!("expected FRA mechanics view on host");
    };
    assert_eq!(fra.country, "FRA");
    assert_eq!(fra.mechanics[0].powers[0].value_milli, Some(12_345));
    assert_eq!(
        fra.mechanics[0].interactions[0].ready_on,
        Some(date.checked_add_months(12).unwrap())
    );
    assert_eq!(
        fra.mechanics[0].interactions[0]
            .expected
            .as_ref()
            .unwrap()
            .serial,
        7
    );
    let fra_json = serde_json::to_string(&*fra).unwrap();
    assert!(!fra_json.contains("7777"));
    assert!(!fra_json.contains("ENG"));
    // 连续两次查询同一帧返回一致结果。
    let QueryResponse::GovernmentMechanics(eng_again) =
        query_over_wire(&mut room, &client, 2, QueryRequest::GovernmentMechanics)
    else {
        panic!("expected second ENG mechanics view");
    };
    assert_eq!(*eng_again, *eng);
}

#[test]
fn mechanic_state_limited_ledger_blob_and_interaction_event_patch_guard() {
    use augustus_core::{
        CommandOutcome, EventSink, GovernmentMechanicState, InteractionExpectation,
        InteractionPaymentExpectation, PowerBalance, PowerChange, lockstep::Host,
        sync::CountryOwnPatch,
    };
    let date = GameDate::new(1444, 11, 11).unwrap();
    let fra_state = fra_mechanic_state(date);
    let eng_state = sync_mechanic_state(3, 7_777, 100, false, None);
    let (world, date) =
        government_sync_world_with(&[("FRA", fra_state.clone()), ("ENG", eng_state.clone())]);
    let mut opening = BASE.clone();
    *opening.state_mut() = world.clone();
    let (mut room, client, _) = room_for(&opening);
    room.lobby.limited_ledger = true;
    room.start().unwrap();

    // 受限账本下 QueryBlob 仍只返回当前席位自己的私有行，不因账本裁剪而暴露他国或失效。
    let query_over_wire = |room: &mut AuthorityRoom,
                           client: &V4Link,
                           request_id: u64,
                           request: QueryRequest|
     -> QueryResponse {
        use augustus_net::v4::wire::QueryRequestPayload;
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
            assert!(Instant::now() < deadline, "missing limited mechanics reply");
            thread::sleep(Duration::from_millis(1));
        }
    };
    let QueryResponse::GovernmentMechanics(eng_view) =
        query_over_wire(&mut room, &client, 1, QueryRequest::GovernmentMechanics)
    else {
        panic!("expected ENG limited mechanics view");
    };
    assert_eq!(eng_view.country, "ENG");
    assert!(!eng_view.read_only && eng_view.can_submit);
    assert_eq!(eng_view.mechanics[0].powers[0].value_milli, Some(7_777));
    assert_eq!(
        eng_view.mechanics[0].interactions[0]
            .expected
            .as_ref()
            .unwrap()
            .serial,
        3
    );
    let eng_json = serde_json::to_string(&*eng_view).unwrap();
    assert!(!eng_json.contains("12345") && !eng_json.contains("FRA"));
    let Some(QueryResponse::GovernmentMechanics(fra_view)) =
        room.query_local(&QueryRequest::GovernmentMechanics)
    else {
        panic!("expected FRA limited mechanics view on host");
    };
    assert_eq!(fra_view.country, "FRA");
    assert_eq!(fra_view.mechanics[0].powers[0].value_milli, Some(12_345));
    assert_eq!(
        fra_view.mechanics[0].interactions[0]
            .expected
            .as_ref()
            .unwrap()
            .serial,
        7
    );
    let fra_json = serde_json::to_string(&*fra_view).unwrap();
    assert!(!fra_json.contains("7777") && !fra_json.contains("ENG"));

    // 受限账本下聚焦观察者仍是只读：可读报价，不能提交，也不泄露其他席位。
    let all_sight = vec![2; 7];
    let QueryResponse::GovernmentMechanics(focus_limited) = world.execute_query(
        &SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &all_sight,
        LedgerPolicy::Limited,
        date,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("expected limited focused view");
    };
    assert!(focus_limited.read_only && !focus_limited.can_submit);
    assert!(
        focus_limited
            .mechanics
            .iter()
            .flat_map(|mechanic| &mechanic.interactions)
            .all(|interaction| !interaction.can_submit)
    );
    let focus_json = serde_json::to_string(&*focus_limited).unwrap();
    assert!(!focus_json.contains("7777") && !focus_json.contains("ENG"));
    let mut observer_seat = world.clone();
    let mut observer_host = Host::local(&mut observer_seat, 1, None).unwrap();
    let rejected = observer_host
        .submit(
            1,
            augustus_core::lockstep::Proposal {
                generation: 1,
                seat: 1,
                sequence: 1,
                command: Command::UseGovernmentInteraction {
                    country: "FRA".into(),
                    mechanic_id: "crown_mechanics".into(),
                    interaction_id: "free_action".into(),
                    expected: InteractionExpectation {
                        subject_reward: None,
                        government_kind: "monarchy".into(),
                        serial: 7,
                        payment: InteractionPaymentExpectation::None,
                        token: "free_action".into(),
                        ready_on: None,
                        cooldown_years: 0,
                    },
                },
            },
        )
        .unwrap_err();
    assert!(matches!(
        rejected,
        augustus_core::lockstep::FrameError::UnknownSeat(1)
    ));

    // 真实政府机制交互事件与状态变化经权威补丁路径：坏补丁（越席事件、坏 own 位、序号倒退）被拒后下一好补丁可应用。
    let dict = WireDictionary::new(&world).unwrap();
    let humans = ["FRA", "ENG"];
    let frame = || SeatFrame {
        date,
        humans: &humans,
        events: &[],
    };
    let (fra_baseline, mut fra_cursor) =
        world.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &all_sight, frame());
    let (eng_baseline, mut eng_cursor) =
        world.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &all_sight, frame());
    let fra_baseline_wire = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &fra_baseline).unwrap(),
    )
    .unwrap();
    let eng_baseline_wire = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &eng_baseline).unwrap(),
    )
    .unwrap();
    let mut fra_shadow = world.clone();
    fra_shadow
        .apply_authoritative_baseline(&world, &fra_baseline_wire)
        .unwrap();
    let mut eng_shadow = world.clone();
    eng_shadow
        .apply_authoritative_baseline(&world, &eng_baseline_wire)
        .unwrap();
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        &fra_state
    );
    assert!(
        eng_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );

    let mut action_world = world.clone();
    action_world
        .change_government_power(
            "FRA",
            "crown_mechanics",
            "authority",
            PowerChange::SetMilli(50_000),
            date,
            None,
            None,
        )
        .unwrap();
    let quote = action_world
        .quote_government_interaction("FRA", "crown_mechanics", "free_action", date, None)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    let mut sink = EventSink::for_commit();
    let outcome = action_world
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "FRA".into(),
                mechanic_id: "crown_mechanics".into(),
                interaction_id: "free_action".into(),
                expected: quote.expected.unwrap(),
            },
            date,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let events: Vec<SimulationEvent> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].kind,
        EventKind::GovernmentInteractionUsed {
            country: "FRA".into(),
            mechanic_id: "crown_mechanics".into(),
            interaction_id: "free_action".into(),
        }
    );
    let log = action_world.take_change_log();
    let event_frame = || SeatFrame {
        date,
        humans: &humans,
        events: &events,
    };
    let fra_delta = action_world.extract_seat_delta(&mut fra_cursor, event_frame(), &log, None);
    let fra_delta_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &fra_delta).unwrap()).unwrap();
    let eng_delta = action_world.extract_seat_delta(&mut eng_cursor, event_frame(), &log, None);
    let eng_delta_wire =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &eng_delta).unwrap()).unwrap();
    assert_eq!(fra_delta_wire.events, events);
    assert!(eng_delta_wire.events.is_empty() && eng_delta_wire.own.is_none());
    assert_eq!(
        eng_delta_wire
            .countries
            .values()
            .filter_map(|patch| patch.government.as_ref())
            .count(),
        0,
        "foreign seats must not receive private government mechanics"
    );

    // 坏补丁 1：越席政府机制交互事件注入已知他国影子，整笔拒绝且影子/revision 不变；随后好补丁可应用。
    let mut leak_eng = eng_delta_wire.clone();
    leak_eng.events = events.clone();
    let revision = eng_shadow.change_log().revision;
    assert!(
        eng_shadow
            .apply_authoritative_patch(&world, &leak_eng)
            .is_err()
    );
    assert_eq!(eng_shadow.change_log().revision, revision);
    assert!(
        eng_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    eng_shadow
        .apply_authoritative_patch(&world, &eng_delta_wire)
        .unwrap();
    assert!(
        eng_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );
    assert_eq!(
        eng_shadow.country("ENG").unwrap().government_mechanics(),
        &eng_state
    );

    // 坏补丁 2：无 own 席位携带私有行（坏 own 位），整笔拒绝；好观察者基线仍可应用。
    let (observer_baseline, _) = world.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(),
    );
    let observer_wire = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &observer_baseline).unwrap(),
    )
    .unwrap();
    let mut observer_shadow = world.clone();
    observer_shadow
        .apply_authoritative_baseline(&world, &observer_wire)
        .unwrap();
    let mut bad_own_bit = observer_wire.initial.clone();
    bad_own_bit.own = Some(CountryOwnPatch {
        government_mechanics: Some(GovernmentMechanicState {
            powers: BTreeMap::from([(
                "crown_mechanics".into(),
                BTreeMap::from([("authority".into(), PowerBalance::new(1, 0, false))]),
            )]),
            ..Default::default()
        }),
        ..Default::default()
    });
    let revision = observer_shadow.change_log().revision;
    assert!(
        observer_shadow
            .apply_authoritative_patch(&world, &bad_own_bit)
            .is_err()
    );
    assert_eq!(observer_shadow.change_log().revision, revision);
    observer_shadow
        .apply_authoritative_patch(&world, &observer_wire.initial)
        .unwrap();
    assert!(
        observer_shadow
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .is_empty()
    );

    // 坏补丁 3：序号倒退被拒，随后同一好补丁应用到本国影子并携带新私行与交互事件。
    let mut regressed = fra_delta_wire.clone();
    regressed
        .own
        .as_mut()
        .unwrap()
        .government_mechanics
        .as_mut()
        .unwrap()
        .interaction_serial = 6;
    let revision = fra_shadow.change_log().revision;
    assert!(
        fra_shadow
            .apply_authoritative_patch(&world, &regressed)
            .is_err()
    );
    assert_eq!(fra_shadow.change_log().revision, revision);
    fra_shadow
        .apply_authoritative_patch(&world, &fra_delta_wire)
        .unwrap();
    let mut after_state = fra_state.clone();
    after_state.interaction_serial = 8;
    after_state
        .powers
        .get_mut("crown_mechanics")
        .unwrap()
        .get_mut("authority")
        .unwrap()
        .value_milli = 50_000;
    after_state
        .powers
        .get_mut("crown_mechanics")
        .unwrap()
        .get_mut("authority")
        .unwrap()
        .remainder_micro = 0;
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        &after_state
    );
    assert_eq!(
        fra_shadow.country("FRA").unwrap().government_mechanics(),
        action_world.country("FRA").unwrap().government_mechanics()
    );
    assert_eq!(fra_delta_wire.events, events);
}

const FAITH_TEST_DEFINES: &str = r#"
NDefines.NCountry.MAX_FERVOR = 100.0
NDefines.NCountry.PIETY_PERCENTAGE_AT_NEW_RULER = 0.5
NDefines.NReligion = {
    STARTING_HARMONY = 50.0,
    YEARLY_HARMONY_INCREASE = 0.25,
    KARMA_RESTORE_ON_RULER_DEATH = 25,
}
"#;

const FAITH_TEST_RELIGIONS: &str = r#"
faith_group = {
    fervor_faith = { icon = 1 fervor = yes }
    piety_faith = { icon = 2 uses_piety = yes }
}
"#;

const FAITH_TEST_STATIC: &str = r#"
base_values = { monthly_fervor_increase = 1 }
peace = { monthly_fervor_increase = 1 }
positive_piety = { technology_cost = -0.1 }
negative_piety = { land_morale = 0.1 }
"#;

const FAITH_TEST_FOCI: &str = r#"
fervor_trade = {
    cost = 3
    potential = { NOT = { has_country_flag = trade_closed } }
    trigger = {}
    effect = { global_trade_power = 0.1 trade_efficiency = 0.1 global_trade_goods_size_modifier = 0.05 }
}
fervor_stability = {
    cost = 3
    potential = { always = yes }
    trigger = {}
    effect = { development_cost = -0.1 global_unrest = -1 all_estate_loyalty_equilibrium = 0.1 }
}
"#;

fn faith_test_write(root: &std::path::Path, fra: &str, eng: &str, mng: &str) {
    let write = |relative: &str, text: &str| {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("common/defines/faith.lua", FAITH_TEST_DEFINES);
    write("common/religions/00_faith.txt", FAITH_TEST_RELIGIONS);
    write("common/static_modifiers/zz_faith.txt", FAITH_TEST_STATIC);
    write("common/fervor/00_foci.txt", FAITH_TEST_FOCI);
    write(
        "common/country_tags/mini.txt",
        "FRA = \"countries/Fen.txt\"\nENG = \"countries/Ember.txt\"\nMNG = \"countries/Ming.txt\"\n",
    );
    write("common/countries/Ming.txt", "color = { 210 180 60 }\n");
    write("history/countries/FRA - Fen.txt", fra);
    write("history/countries/ENG - Ember.txt", eng);
    write("history/countries/MNG - Ming.txt", mng);
    write(
        "history/provinces/6 - Moss.txt",
        "owner = MNG\ncontroller = MNG\nadd_core = MNG\nbase_tax = 8\nbase_production = 6\nbase_manpower = 5\ntrade_goods = reed\n",
    );
}

fn faith_test_opening_with(fra: &str, eng: &str, mng: &str) -> OpeningWorld {
    use augustus_eu4::content::{ContentLayer, ContentStack, LayerKind, MountSource};
    let overlay = tempfile::tempdir().unwrap();
    faith_test_write(overlay.path(), fra, eng, mng);
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:wp6_faith_privacy".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0
}

static FAITH_TEST_OPENING: LazyLock<OpeningWorld> = LazyLock::new(faith_test_opening);

fn faith_test_opening() -> OpeningWorld {
    faith_test_opening_with(
        "capital = 2\ntechnology_group = belt\nreligion = fervor_faith\nadd_prestige = 100\nadd_fervor = 7\n",
        "capital = 5\ntechnology_group = belt\nreligion = piety_faith\nadd_piety = 0.5\n",
        "capital = 6\ntechnology_group = belt\nreligion = piety_faith\nadd_piety = 0.25\n",
    )
}

fn faith_tag_name(tag: &str) -> String {
    tag.to_owned()
}

fn faith_province_name(id: u32) -> String {
    id.to_string()
}

fn faith_session_read<'a>(
    world: &'a World,
    simulation: &'a Simulation,
    player: &'a str,
) -> augustus_core::debug::protocol::SessionRead<'a> {
    let country_name: &'a dyn Fn(&str) -> String = &faith_tag_name;
    let province_name: &'a dyn Fn(u32) -> String = &faith_province_name;
    augustus_core::debug::protocol::SessionRead {
        world,
        simulation,
        player: Some(player),
        events: None,
        status: json!({}),
        country_name,
        province_name,
    }
}

fn faith_enable_focus(
    world: &mut World,
    tag: &str,
    focus_id: &str,
    date: GameDate,
) -> Vec<SimulationEvent> {
    let quote = world
        .quote_fervor_focus(tag, focus_id, true, date, None)
        .unwrap();
    assert!(quote.available, "{focus_id}: {:?}", quote.block);
    let mut sink = augustus_core::EventSink::for_commit();
    world
        .execute_with_events(
            Command::SetFervorFocus {
                country: tag.to_owned(),
                focus_id: focus_id.to_owned(),
                active: true,
                expected: quote.expected.unwrap(),
            },
            date,
            Some(&mut sink),
        )
        .unwrap();
    sink.drain().collect()
}

fn faith_apply_relations(world: &World) -> World {
    use augustus_core::SubjectKind;
    let mut diplomacy = world.diplomacy().clone();
    diplomacy.add_alliance("FRA", "ENG");
    diplomacy.add_subject("FRA", "MNG", SubjectKind::Vassal);
    world.clone().with_diplomacy(diplomacy)
}

#[test]
fn faith_private_rows_events_forgetting_and_bad_patch_follow_own_seat() {
    use augustus_core::{
        FervorFocusChangeReason,
        lockstep::{FrameError, Host, Proposal},
        sync::CountryOwnPatch,
    };
    let opening = &FAITH_TEST_OPENING;
    let date = opening.start_date();
    let base_state = opening.state().clone();
    let pre = faith_apply_relations(&base_state);
    let mut post = pre.clone();
    let _ = post.take_change_log();
    let focus_events = faith_enable_focus(&mut post, "FRA", "fervor_trade", date);
    assert_eq!(focus_events.len(), 1);
    assert!(matches!(
        &focus_events[0].kind,
        EventKind::FervorFocusChanged { country, focus_id, active: true, reason: FervorFocusChangeReason::Manual }
            if country == "FRA" && focus_id == "fervor_trade"
    ));
    let log = post.take_change_log();
    let fra_state = post.faith_resources("FRA").unwrap().clone();
    let eng_state = post.faith_resources("ENG").unwrap().clone();
    let mng_state = post.faith_resources("MNG").unwrap().clone();
    assert_eq!(fra_state.revision(), 1);
    assert_eq!(
        fra_state.balance().map(|balance| balance.micro()),
        Some(4_000_000)
    );
    assert!(fra_state.active_foci().contains("fervor_trade"));
    assert_eq!(
        eng_state.balance().map(|balance| balance.micro()),
        Some(500_000)
    );
    assert_eq!(
        mng_state.balance().map(|balance| balance.micro()),
        Some(250_000)
    );
    let sight_len = post.visibility_for(Some("FRA")).len();
    let all_sight = vec![2u8; sight_len];
    let humans = ["FRA", "ENG", "MNG"];
    let frame = || SeatFrame {
        date,
        humans: &humans,
        events: &[],
    };
    let event_frame = || SeatFrame {
        date,
        humans: &humans,
        events: &focus_events,
    };
    let dict = WireDictionary::new(&post).unwrap();
    let empty = augustus_core::FaithResourceState::default();
    let states = [
        ("FRA", &fra_state),
        ("ENG", &eng_state),
        ("MNG", &mng_state),
    ];
    let assert_shadow = |shadow: &World, expected: Option<&str>, label: &str| {
        for (tag, state) in states {
            let actual = shadow.faith_resources(tag).cloned().unwrap_or_default();
            if expected == Some(tag) {
                assert_eq!(&actual, state, "{label}: {tag}");
            } else {
                assert_eq!(actual, empty, "{label}: {tag} leaked");
            }
        }
    };
    let post_fra_baseline = {
        let (baseline, _) =
            post.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &all_sight, frame());
        codec::decode_baseline(&dict, &codec::encode_baseline(&dict, &baseline).unwrap()).unwrap()
    };
    for (label, target, expected, expected_state) in [
        (
            "FRA",
            SeatSyncTarget::Country("FRA".into()),
            Some("FRA"),
            Some(&fra_state),
        ),
        (
            "ENG-ally",
            SeatSyncTarget::Country("ENG".into()),
            Some("ENG"),
            Some(&eng_state),
        ),
        (
            "MNG-subject",
            SeatSyncTarget::Country("MNG".into()),
            Some("MNG"),
            Some(&mng_state),
        ),
        (
            "observer-focus-FRA",
            SeatSyncTarget::Observer {
                focus: Some("FRA".into()),
            },
            Some("FRA"),
            Some(&fra_state),
        ),
        (
            "observer-focus-ENG",
            SeatSyncTarget::Observer {
                focus: Some("ENG".into()),
            },
            Some("ENG"),
            Some(&eng_state),
        ),
        (
            "observer-none",
            SeatSyncTarget::Observer { focus: None },
            None,
            None,
        ),
    ] {
        let (baseline, _) = post.extract_seat_baseline(target, &all_sight, frame());
        let wire = codec::encode_baseline(&dict, &baseline).unwrap();
        let decoded = codec::decode_baseline(&dict, &wire).unwrap();
        assert_eq!(
            decoded
                .initial
                .own
                .as_ref()
                .and_then(|own| own.faith_resources.as_ref()),
            expected_state,
            "{label}"
        );
        let mut shadow = base_state.clone();
        shadow
            .apply_authoritative_baseline(&post, &decoded)
            .unwrap();
        assert_shadow(&shadow, expected, label);
    }

    let (_, mut fra_cursor) =
        pre.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &all_sight, frame());
    let (_, mut eng_cursor) =
        pre.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &all_sight, frame());
    let (_, mut mng_cursor) =
        pre.extract_seat_baseline(SeatSyncTarget::Country("MNG".into()), &all_sight, frame());
    let observer_fra = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    let observer_eng = SeatSyncTarget::Observer {
        focus: Some("ENG".into()),
    };
    let (_, mut focus_fra_cursor) =
        pre.extract_seat_baseline(observer_fra.clone(), &all_sight, frame());
    let (_, mut focus_eng_cursor) =
        pre.extract_seat_baseline(observer_eng.clone(), &all_sight, frame());
    let (_, mut observer_cursor) = pre.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(),
    );
    let encode_decode = |delta: augustus_core::sync::AuthoritativeDelta| {
        let wire = codec::encode_delta(&dict, &delta).unwrap();
        codec::decode_delta(&dict, &wire).unwrap()
    };
    let fra_delta =
        encode_decode(post.extract_seat_delta(&mut fra_cursor, event_frame(), &log, None));
    assert_eq!(fra_delta.events, focus_events);
    assert_eq!(
        fra_delta
            .own
            .as_ref()
            .and_then(|own| own.faith_resources.as_ref()),
        Some(&fra_state)
    );
    let eng_delta =
        encode_decode(post.extract_seat_delta(&mut eng_cursor, event_frame(), &log, None));
    assert!(eng_delta.events.is_empty());
    assert!(eng_delta.own.is_none());
    let mng_delta =
        encode_decode(post.extract_seat_delta(&mut mng_cursor, event_frame(), &log, None));
    assert!(mng_delta.events.is_empty() && mng_delta.own.is_none());
    let focus_fra_delta =
        encode_decode(post.extract_seat_delta(&mut focus_fra_cursor, event_frame(), &log, None));
    assert_eq!(focus_fra_delta.events, focus_events);
    assert_eq!(
        focus_fra_delta
            .own
            .as_ref()
            .and_then(|own| own.faith_resources.as_ref()),
        Some(&fra_state)
    );
    let focus_eng_delta =
        encode_decode(post.extract_seat_delta(&mut focus_eng_cursor, event_frame(), &log, None));
    assert!(focus_eng_delta.events.is_empty() && focus_eng_delta.own.is_none());
    let observer_delta =
        encode_decode(post.extract_seat_delta(&mut observer_cursor, event_frame(), &log, None));
    assert!(observer_delta.events.is_empty() && observer_delta.own.is_none());

    let (pre_fra_baseline, _) =
        pre.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &all_sight, frame());
    let pre_fra_decoded = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &pre_fra_baseline).unwrap(),
    )
    .unwrap();
    let mut fra_shadow = base_state.clone();
    fra_shadow
        .apply_authoritative_baseline(&pre, &pre_fra_decoded)
        .unwrap();
    fra_shadow
        .apply_authoritative_patch(&post, &fra_delta)
        .unwrap();
    assert_shadow(&fra_shadow, Some("FRA"), "fra-delta");
    let (pre_eng_baseline, _) =
        pre.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &all_sight, frame());
    let pre_eng_decoded = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &pre_eng_baseline).unwrap(),
    )
    .unwrap();
    let mut eng_shadow = base_state.clone();
    eng_shadow
        .apply_authoritative_baseline(&pre, &pre_eng_decoded)
        .unwrap();
    eng_shadow
        .apply_authoritative_patch(&post, &eng_delta)
        .unwrap();
    assert_shadow(&eng_shadow, Some("ENG"), "eng-delta");

    // 错投事件 59 与越席私有行整笔拒绝，坏包后好包仍可应用。
    let mut bad_event = eng_delta.clone();
    bad_event.events = focus_events.clone();
    let revision = eng_shadow.change_log().revision;
    assert!(
        eng_shadow
            .apply_authoritative_patch(&post, &bad_event)
            .is_err()
    );
    assert_eq!(eng_shadow.change_log().revision, revision);
    let mut bad_row = eng_delta.clone();
    bad_row.own = Some(CountryOwnPatch {
        faith_resources: Some(fra_state.clone()),
        ..Default::default()
    });
    assert!(
        eng_shadow
            .apply_authoritative_patch(&post, &bad_row)
            .is_err()
    );
    assert_eq!(eng_shadow.change_log().revision, revision);
    eng_shadow
        .apply_authoritative_patch(&post, &eng_delta)
        .unwrap();
    assert_shadow(&eng_shadow, Some("ENG"), "eng-good-after-bad");

    // 换席：旧席私有行被清空，只保留新席。
    eng_shadow
        .apply_authoritative_baseline(&post, &post_fra_baseline)
        .unwrap();
    assert_shadow(&eng_shadow, Some("FRA"), "seat-switch");

    // 遗忘后重发现：不恢复旧私有行或补发旧事件。
    let (_, mut forget_cursor) =
        post.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &all_sight, frame());
    let eng_provinces: Vec<u32> = post.owned_land_provinces("ENG").collect();
    assert!(!eng_provinces.is_empty());
    let lost = encode_decode(post.extract_seat_delta(
        &mut forget_cursor,
        frame(),
        &Default::default(),
        Some(&SightDelta {
            revision: 2,
            changes: eng_provinces.iter().map(|&id| (id, 0)).collect(),
            discovered: vec![],
        }),
    ));
    assert!(lost.forgotten.contains("ENG"));
    assert!(!lost.countries.contains_key("ENG"));
    assert!(lost.own.is_none());
    fra_shadow.apply_authoritative_patch(&post, &lost).unwrap();
    assert!(
        fra_shadow
            .country("ENG")
            .is_none_or(|country| country.faith_resources().is_empty())
    );
    assert!(
        fra_shadow
            .faith_resources("ENG")
            .unwrap_or(&empty)
            .is_empty()
    );
    let regained = encode_decode(post.extract_seat_delta(
        &mut forget_cursor,
        frame(),
        &Default::default(),
        Some(&SightDelta {
            revision: 3,
            changes: eng_provinces.iter().map(|&id| (id, 2)).collect(),
            discovered: vec![],
        }),
    ));
    assert!(regained.countries.contains_key("ENG"));
    assert!(regained.own.is_none());
    assert!(regained.events.is_empty());
    fra_shadow
        .apply_authoritative_patch(&post, &regained)
        .unwrap();
    assert!(fra_shadow.country("ENG").is_some());
    assert!(
        fra_shadow
            .country("ENG")
            .unwrap()
            .faith_resources()
            .is_empty()
    );
    assert_shadow(&fra_shadow, Some("FRA"), "rediscovered");

    // 席位越权提交被锁步主机拒绝。
    let mut eng_world = post.clone();
    let mut host = Host::local(&mut eng_world, 1, Some("ENG")).unwrap();
    let rejected = host.submit(
        1,
        Proposal {
            generation: 1,
            seat: 1,
            sequence: 1,
            command: Command::SetFervorFocus {
                country: "FRA".into(),
                focus_id: "fervor_trade".into(),
                active: false,
                expected: augustus_core::FervorExpectation {
                    focus_id: "fervor_trade".into(),
                    active: false,
                    religion: "fervor_faith".into(),
                    revision: 1,
                    balance_micro: 4_000_000,
                    cost_micro: 3_000_000,
                    previously_active: true,
                },
            },
        },
    );
    assert!(matches!(rejected, Err(FrameError::Actor(1))));
}

#[test]
fn faith_query_blob_and_observer_focus_are_own_scoped_and_read_only() {
    use augustus_core::{FaithResourceStatus, LedgerPolicy};
    let opening = &FAITH_TEST_OPENING;
    let date = opening.start_date();
    let mut world = faith_apply_relations(&opening.state().clone());
    let _ = faith_enable_focus(&mut world, "FRA", "fervor_trade", date);
    let mut opening = FAITH_TEST_OPENING.clone();
    *opening.state_mut() = world.clone();
    let (mut room, client, _) = room_for(&opening);
    room.lobby.limited_ledger = true;
    room.start().unwrap();
    let query_over_wire = |room: &mut AuthorityRoom,
                           client: &V4Link,
                           request_id: u64,
                           request: QueryRequest|
     -> QueryResponse {
        use augustus_net::v4::wire::QueryRequestPayload;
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
            assert!(Instant::now() < deadline, "missing faith query reply");
            thread::sleep(Duration::from_millis(1));
        }
    };
    let QueryResponse::FaithResources(eng_view) =
        query_over_wire(&mut room, &client, 1, QueryRequest::FaithResources)
    else {
        panic!("expected ENG faith view over wire");
    };
    assert_eq!(eng_view.country, "ENG");
    assert!(!eng_view.read_only && eng_view.can_submit);
    assert_eq!(eng_view.status, FaithResourceStatus::Active);
    assert_eq!(
        eng_view.resource.as_ref().map(|view| view.value_micro),
        Some(500_000)
    );
    assert!(eng_view.focuses.is_empty());
    let eng_json = serde_json::to_string(&*eng_view).unwrap();
    assert!(!eng_json.contains("4000000"));
    assert!(!eng_json.contains("FRA"));
    let Some(QueryResponse::FaithResources(fra_view)) =
        room.query_local(&QueryRequest::FaithResources)
    else {
        panic!("expected FRA faith view on host");
    };
    assert_eq!(fra_view.country, "FRA");
    assert_eq!(
        fra_view.resource.as_ref().map(|view| view.value_micro),
        Some(4_000_000)
    );
    let trade = fra_view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_trade")
        .unwrap();
    assert!(trade.active && trade.can_disable && !trade.can_enable);
    assert!(trade.expected.is_some());
    let fra_json = serde_json::to_string(&*fra_view).unwrap();
    assert!(!fra_json.contains("500000"));
    assert!(!fra_json.contains("ENG"));

    let all_sight = vec![2u8; world.visibility_for(Some("FRA")).len()];
    let query = |target: SeatSyncTarget, policy: LedgerPolicy| {
        world.execute_query(
            &target,
            &all_sight,
            policy,
            date,
            &QueryRequest::FaithResources,
        )
    };
    let QueryResponse::FaithResources(observer_fra) = query(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        LedgerPolicy::Standard,
    ) else {
        panic!("expected focused observer view");
    };
    assert_eq!(observer_fra.country, "FRA");
    assert!(observer_fra.read_only && !observer_fra.can_submit);
    assert!(
        observer_fra
            .focuses
            .iter()
            .all(|focus| focus.expected.is_none())
    );
    for focus in &observer_fra.focuses {
        let own = fra_view
            .focuses
            .iter()
            .find(|candidate| candidate.id == focus.id)
            .unwrap();
        assert_eq!(focus.can_enable, own.can_enable);
        assert_eq!(focus.can_disable, own.can_disable);
        assert_eq!(focus.block, own.block);
    }
    let QueryResponse::FaithResources(observer_eng) = query(
        SeatSyncTarget::Observer {
            focus: Some("ENG".into()),
        },
        LedgerPolicy::Limited,
    ) else {
        panic!("expected limited focused observer view");
    };
    assert!(observer_eng.read_only && !observer_eng.can_submit);
    assert_eq!(
        observer_eng.resource.as_ref().map(|view| view.value_micro),
        Some(500_000)
    );
    for target in [
        SeatSyncTarget::Observer { focus: None },
        SeatSyncTarget::Observer {
            focus: Some("ZZZ".into()),
        },
    ] {
        assert_eq!(
            query(target, LedgerPolicy::Standard),
            QueryResponse::Error(QueryError::NoCountry)
        );
    }
    let limited_fra = query(SeatSyncTarget::Country("FRA".into()), LedgerPolicy::Limited);
    let standard_fra = query(
        SeatSyncTarget::Country("FRA".into()),
        LedgerPolicy::Standard,
    );
    assert_eq!(limited_fra, standard_fra);

    // 调试国家报告只给本人摘要，他国无信仰摘要。
    let simulation = Simulation::new(date);
    let own = faith_session_read(&world, &simulation, "FRA");
    let own_country = own.query("country", &serde_json::Map::new()).unwrap();
    assert_eq!(own_country["faith_resources"]["country"], "FRA");
    assert_eq!(own_country["faith_resources"]["kind"], "fervor");
    assert_eq!(own_country["faith_resources"]["value_micro"], 4_000_000);
    assert_eq!(own_country["faith_resources"]["focus_count"], 1);
    let foreign = own
        .query(
            "country",
            &serde_json::Map::from_iter([("tag".to_owned(), json!("ENG"))]),
        )
        .unwrap();
    assert!(foreign.get("faith_resources").is_none());
    let legal = own
        .legal("faith_resources", &serde_json::Map::new())
        .unwrap();
    assert_eq!(legal["scope"], "faith_resources");
    assert!(
        legal["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action["kind"] == "set_fervor_focus")
    );
}

#[test]
fn faith_restricted_modifier_breakdown_ignores_private_sources_for_foreign_view() {
    use augustus_core::Simulation;
    let opening = &FAITH_TEST_OPENING;
    let date = opening.start_date();
    let pre = opening.state().clone();
    let mut post = pre.clone();
    let _ = faith_enable_focus(&mut post, "FRA", "fervor_trade", date);
    let simulation = Simulation::new(date);
    let args = serde_json::Map::from_iter([
        ("tag".to_owned(), json!("FRA")),
        ("key".to_owned(), json!("global_trade_power")),
    ]);
    let restricted_post = faith_session_read(&post, &simulation, "ENG")
        .query("modifiers", &args)
        .unwrap();
    let restricted_pre = faith_session_read(&pre, &simulation, "ENG")
        .query("modifiers", &args)
        .unwrap();
    assert_eq!(restricted_post["restricted"], json!(true));
    assert_eq!(restricted_post, restricted_pre);
    let no_private = |value: &Value| {
        !value["entries"].as_array().unwrap().iter().any(|entry| {
            entry["source"].get("fervor_focus").is_some()
                || entry["source"].get("faith_resource").is_some()
                || entry["source"].get("government_power").is_some()
        })
    };
    assert!(no_private(&restricted_post));
    let own = faith_session_read(&post, &simulation, "FRA")
        .query("modifiers", &args)
        .unwrap();
    assert_eq!(own["restricted"], json!(false));
    assert!(
        own["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["source"]["fervor_focus"]["focus_id"] == "fervor_trade" })
    );

    // 宗教被动来源同样对非本人重新投影，且不随正负虔诚变化。
    let negative = faith_test_opening_with(
        "capital = 2\ntechnology_group = belt\nreligion = fervor_faith\nadd_prestige = 100\nadd_fervor = 7\n",
        "capital = 5\ntechnology_group = belt\nreligion = piety_faith\nadd_piety = 0.5\n",
        "capital = 6\ntechnology_group = belt\nreligion = piety_faith\nadd_piety = -0.5\n",
    );
    let positive = &FAITH_TEST_OPENING;
    let piety_args = serde_json::Map::from_iter([
        ("tag".to_owned(), json!("MNG")),
        ("key".to_owned(), json!("technology_cost")),
    ]);
    let positive_restricted = faith_session_read(positive.state(), &simulation, "ENG")
        .query("modifiers", &piety_args)
        .unwrap();
    let negative_restricted = faith_session_read(negative.state(), &simulation, "ENG")
        .query("modifiers", &piety_args)
        .unwrap();
    assert_eq!(positive_restricted["restricted"], json!(true));
    assert_eq!(positive_restricted, negative_restricted);
    assert!(no_private(&positive_restricted));
    let positive_own = faith_session_read(positive.state(), &simulation, "MNG")
        .query("modifiers", &piety_args)
        .unwrap();
    let negative_morale_args = serde_json::Map::from_iter([
        ("tag".to_owned(), json!("MNG")),
        ("key".to_owned(), json!("land_morale_modifier")),
    ]);
    let negative_own = faith_session_read(negative.state(), &simulation, "MNG")
        .query("modifiers", &negative_morale_args)
        .unwrap();
    let has_section = |value: &Value, section: &str| {
        value["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["source"]["faith_resource"]["section"] == section)
    };
    assert!(has_section(&positive_own, "positive_piety"));
    assert!(has_section(&negative_own, "negative_piety"));
}

#[test]
fn faith_dynamic_colonial_nation_never_copies_overlord_private_state_same_frame() {
    use augustus_core::{DynamicCountryKind, DynamicCountryMeta, SubjectKind, SubjectRelation};
    let opening = &FAITH_TEST_OPENING;
    let date = opening.start_date();
    let base = opening.state().clone();
    let sight_len = base.visibility_for(Some("FRA")).len();
    let all_sight = vec![2u8; sight_len];
    let humans = ["FRA", "ENG", "MNG"];
    let frame = || SeatFrame {
        date,
        humans: &humans,
        events: &[],
    };
    let (_, mut cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(),
    );
    let mut patch = base.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
    let province_id = 3u32;
    let province = patch.provinces.entry(province_id).or_default();
    province.owner = Some(Some("C00".into()));
    province.controller = Some(Some("C00".into()));
    let country = patch.countries.entry("C00".into()).or_default();
    country.capital = Some(Some(province_id));
    country.absolutism_milli = Some(0);
    country.government = Some(None);
    patch
        .lists
        .dynamic_countries
        .get_or_insert_default()
        .insert(
            "C00".into(),
            DynamicCountryMeta {
                kind: DynamicCountryKind::ColonialNation,
                parent_tag: "FRA".into(),
                colonial_region: "mini_region".into(),
                color_rgb: [10, 20, 30],
                name_key: "C00_NAME".into(),
                founded_on: date,
            },
        );
    patch.tables.subjects.insert(
        "C00".into(),
        Some(SubjectRelation {
            officers: false,
            overlord: "FRA".into(),
            kind: SubjectKind::Colony,
            type_id: "colony".into(),
            takes_diplo_slot: None,
            upgrades: Default::default(),
            established_on: Some(date),
            tariff_delta_permille: 0,
            liberty_delta: 0,
        }),
    );
    let mut post = base.clone();
    post.apply_authoritative_patch(&base, &patch).unwrap();
    assert!(post.country("C00").is_some());
    assert!(post.country("C00").unwrap().faith_resources().is_empty());
    let focus_events = faith_enable_focus(&mut post, "FRA", "fervor_trade", date);
    let refresh = WorldChangeLog {
        month_ticked: true,
        ..Default::default()
    };
    let fra_state = post.faith_resources("FRA").unwrap().clone();
    let dict = WireDictionary::new(&base).unwrap();
    let (_, mut fra_cursor) =
        base.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &all_sight, frame());
    let event_frame = || SeatFrame {
        date,
        humans: &humans,
        events: &focus_events,
    };
    let delta = post.extract_seat_delta(&mut fra_cursor, event_frame(), &refresh, None);
    let delta = codec::decode_delta(&dict, &codec::encode_delta(&dict, &delta).unwrap()).unwrap();
    assert!(delta.countries.contains_key("C00"));
    assert!(
        delta
            .lists
            .dynamic_countries
            .as_ref()
            .is_some_and(|list| list.contains_key("C00"))
    );
    assert_eq!(delta.events, focus_events);
    assert_eq!(
        delta
            .own
            .as_ref()
            .and_then(|own| own.faith_resources.as_ref()),
        Some(&fra_state)
    );
    let pre_fra = faith_seat_baseline(&base, "FRA", &all_sight, date);
    let mut shadow = base.clone();
    shadow
        .apply_authoritative_baseline(&base, &pre_fra)
        .unwrap();
    shadow.apply_authoritative_patch(&post, &delta).unwrap();
    assert_eq!(shadow.faith_resources("FRA"), Some(&fra_state));
    assert!(shadow.country("C00").is_some());
    assert!(shadow.country("C00").unwrap().faith_resources().is_empty());
    assert!(shadow.country("MNG").unwrap().faith_resources().is_empty());
    // 已知他国席位同一帧只看到动态国家公共字段，没有 FRA 私有事件或余额。
    let (_, mut eng_cursor) =
        base.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &all_sight, frame());
    let eng_delta = codec::decode_delta(
        &dict,
        &codec::encode_delta(
            &dict,
            &post.extract_seat_delta(&mut eng_cursor, event_frame(), &refresh, None),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(eng_delta.events.is_empty());
    assert!(eng_delta.own.is_none());
    assert!(eng_delta.countries.contains_key("C00"));
}

fn faith_seat_baseline(
    world: &World,
    tag: &str,
    sight: &[u8],
    date: GameDate,
) -> augustus_core::sync::AuthoritativeBaseline {
    let humans = [tag];
    let (baseline, _) = world.extract_seat_baseline(
        SeatSyncTarget::Country(tag.into()),
        sight,
        SeatFrame {
            date,
            humans: &humans,
            events: &[],
        },
    );
    codec::decode_baseline(
        &WireDictionary::new(world).unwrap(),
        &codec::encode_baseline(&WireDictionary::new(world).unwrap(), &baseline).unwrap(),
    )
    .unwrap()
}

// ---------------------------------------------------------------------------
// M6-D D1：国家政策私有行、事件 60、查询、受限投影与动态同帧
// ---------------------------------------------------------------------------

const POLICY_TEST_DEFINES: &str = r#"
NDefines.NCountry.MAX_ACTIVE_POLICIES = 5
NDefines.NCountry.MINIMUM_POLICY_TIME = 1
NDefines.NCountry.POLICY_COST = 1
NDefines.NCountry.BASE_POSSIBLE_POLICIES = 3
NDefines.NCountry.BASE_FREE_POLICIES = 1
NDefines.NCountry.FREE_POLICIES_PER_CATEGORY = 1
NDefines.NCountry.PS_BUY_IDEA = 400
"#;

const POLICY_TEST_IDEAS: &str = r#"
trade_ideas = {
    category = DIP
    bonus = {}
    trade_idea = { trade_efficiency = 0.05 }
}
economic_ideas = {
    category = ADM
    bonus = {}
    economic_idea = { production_efficiency = 0.05 }
}
"#;

const POLICY_TEST_TECH: &str = r#"
technology = {
    year = 1444
    allowed_idea_groups = 4
}
"#;

const POLICY_TEST_DECLARATIONS: &str = r#"
first_tax_act = {
    monarch_power = ADM
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    global_tax_modifier = 0.15
    global_autonomy = -0.05
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
first_monopoly_act = {
    monarch_power = ADM
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    production_efficiency = 0.1
    trade_efficiency = 0.1
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
first_dip_act = {
    monarch_power = DIP
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    trade_efficiency = 0.15
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
first_mil_act = {
    monarch_power = MIL
    potential = {
        has_idea_group = trade_ideas
        has_idea_group = economic_ideas
    }
    allow = {
        full_idea_group = trade_ideas
        full_idea_group = economic_ideas
    }
    discipline = 0.05
    effect = {}
    removed_effect = {}
    ai_will_do = { factor = 1 }
}
"#;

fn policy_test_write(root: &std::path::Path) {
    let write = |relative: &str, text: &str| {
        let file = root.join(relative);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    write("common/defines/zz_policy_probe.lua", POLICY_TEST_DEFINES);
    write("common/ideas/zz_policy_probe.txt", POLICY_TEST_IDEAS);
    write("common/technologies/adm.txt", POLICY_TEST_TECH);
    write(
        "common/policies/zz_policy_probe.txt",
        POLICY_TEST_DECLARATIONS,
    );
    write(
        "common/country_tags/mini.txt",
        "FRA = \"countries/Fen.txt\"\nENG = \"countries/Ember.txt\"\nMNG = \"countries/Ming.txt\"\nTUR = \"countries/Turk.txt\"\n",
    );
    write("common/countries/Ming.txt", "color = { 210 180 60 }\n");
    write("common/countries/Turk.txt", "color = { 160 40 40 }\n");
    write(
        "history/countries/FRA - Fen.txt",
        "capital = 2\ntechnology_group = belt\n",
    );
    write(
        "history/countries/ENG - Ember.txt",
        "capital = 5\ntechnology_group = belt\n",
    );
    write(
        "history/countries/MNG - Ming.txt",
        "capital = 6\ntechnology_group = belt\n",
    );
    write(
        "history/countries/TUR - Turk.txt",
        "capital = 4\ntechnology_group = belt\n",
    );
    write(
        "history/provinces/6 - Moss.txt",
        "owner = MNG\ncontroller = MNG\nadd_core = MNG\nbase_tax = 8\nbase_production = 6\nbase_manpower = 5\ntrade_goods = reed\n",
    );
    write(
        "history/provinces/4 - Rose.txt",
        "owner = TUR\ncontroller = TUR\nadd_core = TUR\nbase_tax = 8\nbase_production = 6\nbase_manpower = 5\ntrade_goods = reed\n",
    );
}

fn policy_test_opening_with_technologies(tech: &str) -> OpeningWorld {
    use augustus_eu4::content::{ContentLayer, ContentStack, LayerKind, MountSource};
    let overlay = tempfile::tempdir().unwrap();
    policy_test_write(overlay.path());
    std::fs::write(overlay.path().join("common/technologies/adm.txt"), tech).unwrap();
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:wp6_policy_privacy".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0
}

static POLICY_TEST_OPENING: LazyLock<OpeningWorld> = LazyLock::new(policy_test_opening);

fn policy_test_opening() -> OpeningWorld {
    policy_test_opening_with_technologies(POLICY_TEST_TECH)
}

fn policy_test_complete_groups(world: &mut World, date: GameDate, tag: &str) {
    use augustus_core::{
        Command, MonarchPowerKind,
        debug::{DebugCommand, DebugContext, execute_debug},
    };
    let mut simulation = Simulation::new(date);
    for kind in [
        MonarchPowerKind::Adm,
        MonarchPowerKind::Dip,
        MonarchPowerKind::Mil,
    ] {
        let mut player = Some(tag.to_owned());
        let mut tainted = false;
        let mut context =
            DebugContext::when_enabled(true, world, &mut simulation, &mut player, &mut tainted)
                .unwrap();
        execute_debug(
            &mut context,
            DebugCommand::AddPower {
                country: Some(tag.to_owned()),
                kind,
                amount: 999,
            },
        )
        .unwrap();
    }
    for group in ["trade_ideas", "economic_ideas"] {
        world
            .execute(
                Command::SelectIdeaGroup {
                    country: tag.to_owned(),
                    group: group.to_owned(),
                },
                date,
            )
            .unwrap();
    }
    for (group, idea) in [
        ("trade_ideas", "trade_idea"),
        ("economic_ideas", "economic_idea"),
    ] {
        let quote = world.quote_idea(tag, group, idea).unwrap();
        world
            .execute(
                Command::BuyIdea {
                    country: tag.to_owned(),
                    group: group.to_owned(),
                    idea: idea.to_owned(),
                    quoted_cost: quote.cost,
                },
                date,
            )
            .unwrap();
    }
}

fn policy_test_enable(
    world: &mut World,
    tag: &str,
    policy_id: &str,
    active: bool,
    date: GameDate,
) -> Vec<SimulationEvent> {
    let quote = world.quote_policy(tag, policy_id, active, date, Some(&[tag]));
    assert!(quote.available, "{policy_id}: {:?}", quote.block);
    let expected = quote.expected.unwrap();
    let mut sink = augustus_core::EventSink::for_commit();
    world
        .execute_with_events(
            Command::SetPolicy {
                country: tag.to_owned(),
                policy_id: policy_id.to_owned(),
                active,
                expected,
            },
            date,
            Some(&mut sink),
        )
        .unwrap();
    sink.drain().collect()
}

fn policy_test_world() -> (World, GameDate) {
    let opening = &POLICY_TEST_OPENING;
    let date = opening.start_date();
    let mut world = opening.state().clone();
    for tag in ["FRA", "ENG", "MNG", "TUR"] {
        policy_test_complete_groups(&mut world, date, tag);
    }
    (world, date)
}

fn policy_test_apply_relations(world: &World) -> World {
    use augustus_core::SubjectKind;
    let mut diplomacy = world.diplomacy().clone();
    diplomacy.add_alliance("FRA", "ENG");
    diplomacy.add_subject("FRA", "MNG", SubjectKind::Vassal);
    world.clone().with_diplomacy(diplomacy)
}

fn policy_test_session_read<'a>(
    world: &'a World,
    simulation: &'a Simulation,
    player: &'a str,
) -> augustus_core::debug::protocol::SessionRead<'a> {
    let country_name: &'a dyn Fn(&str) -> String = &faith_tag_name;
    let province_name: &'a dyn Fn(u32) -> String = &faith_province_name;
    augustus_core::debug::protocol::SessionRead {
        world,
        simulation,
        player: Some(player),
        events: None,
        status: json!({}),
        country_name,
        province_name,
    }
}

fn policy_test_event_country(event: &SimulationEvent, tag: &str, id: &str, active: bool) -> bool {
    matches!(
        &event.kind,
        EventKind::PolicyChanged { country, policy_id, active: event_active, .. }
            if country == tag && policy_id == id && *event_active == active
    )
}

#[test]
fn policy_private_rows_events_forgetting_and_bad_patch_follow_own_seat() {
    use augustus_core::{
        LedgerPolicy, WorldChangeLog,
        lockstep::{FrameError, Host, Proposal},
        sync::CountryOwnPatch,
    };
    let (mut world, date) = policy_test_world();
    let ally_events = policy_test_enable(&mut world, "ENG", "first_dip_act", true, date);
    let subject_events = policy_test_enable(&mut world, "MNG", "first_tax_act", true, date);
    let other_events = policy_test_enable(&mut world, "TUR", "first_mil_act", true, date);
    let pre_events = policy_test_enable(&mut world, "FRA", "first_monopoly_act", true, date);
    for (events, tag, id) in [
        (&ally_events, "ENG", "first_dip_act"),
        (&subject_events, "MNG", "first_tax_act"),
        (&other_events, "TUR", "first_mil_act"),
        (&pre_events, "FRA", "first_monopoly_act"),
    ] {
        assert_eq!(events.len(), 1);
        assert!(policy_test_event_country(&events[0], tag, id, true));
    }
    let pre_world = policy_test_apply_relations(&world);
    let mut post_world = pre_world.clone();
    let _ = post_world.take_change_log();
    let mut own_events = vec![];
    for id in ["first_tax_act", "first_dip_act"] {
        let events = policy_test_enable(&mut post_world, "FRA", id, true, date);
        assert_eq!(events.len(), 1);
        assert!(policy_test_event_country(&events[0], "FRA", id, true));
        own_events.extend(events);
    }
    let post_log = post_world.take_change_log();
    let own_state = post_world.country("FRA").unwrap().policies().clone();
    let ally_state = post_world.country("ENG").unwrap().policies().clone();
    let subject_state = post_world.country("MNG").unwrap().policies().clone();
    let other_state = post_world.country("TUR").unwrap().policies().clone();
    assert_eq!(own_state.revision(), 3);
    assert_eq!(
        own_state.active().keys().cloned().collect::<Vec<_>>(),
        ["first_dip_act", "first_monopoly_act", "first_tax_act"]
    );
    let all_sight = vec![2u8; post_world.visibility_for(Some("FRA")).len()];
    let humans = ["FRA", "ENG", "MNG", "TUR"];
    let frame = || SeatFrame {
        date,
        humans: &humans,
        events: &[],
    };
    let event_frame = || SeatFrame {
        date,
        humans: &humans,
        events: &own_events,
    };
    let dict = WireDictionary::new(&post_world).unwrap();
    let states = [
        ("FRA", &own_state),
        ("ENG", &ally_state),
        ("MNG", &subject_state),
        ("TUR", &other_state),
    ];
    let assert_shadow = |shadow: &World, expected: Option<&str>| {
        for (tag, state) in states {
            let actual = shadow
                .country(tag)
                .map(|country| country.policies().clone())
                .unwrap_or_default();
            if expected == Some(tag) {
                assert_eq!(&actual, state, "{tag} private policy state");
            } else {
                assert!(actual.is_empty(), "{tag} leaked private policy state");
            }
        }
    };
    let mut own_baseline_decoded = None;
    for (label, target, expected) in [
        ("own", SeatSyncTarget::Country("FRA".into()), Some("FRA")),
        ("ally", SeatSyncTarget::Country("ENG".into()), Some("ENG")),
        (
            "subject",
            SeatSyncTarget::Country("MNG".into()),
            Some("MNG"),
        ),
        ("other", SeatSyncTarget::Country("TUR".into()), Some("TUR")),
        (
            "observer_focus_own",
            SeatSyncTarget::Observer {
                focus: Some("FRA".into()),
            },
            Some("FRA"),
        ),
        (
            "observer_focus_ally",
            SeatSyncTarget::Observer {
                focus: Some("ENG".into()),
            },
            Some("ENG"),
        ),
        (
            "observer_none",
            SeatSyncTarget::Observer { focus: None },
            None,
        ),
    ] {
        let (baseline, _) = post_world.extract_seat_baseline(target, &all_sight, frame());
        let wire = codec::encode_baseline(&dict, &baseline).unwrap();
        let decoded = codec::decode_baseline(&dict, &wire).unwrap();
        let expected_private = expected.map(|tag| {
            states
                .iter()
                .find(|(candidate, _)| *candidate == tag)
                .map(|(_, state)| *state)
                .unwrap()
        });
        let decoded_private = decoded
            .initial
            .own
            .as_ref()
            .and_then(|own| own.policies.as_ref());
        if expected.is_some() {
            assert_eq!(decoded_private, expected_private, "{label} baseline row");
        } else {
            assert!(
                decoded_private.is_none(),
                "{label} baseline leaked policy row"
            );
        }
        let mut shadow = post_world.clone();
        shadow
            .apply_authoritative_baseline(&post_world, &decoded)
            .unwrap();
        assert_shadow(&shadow, expected);
        if label == "own" {
            own_baseline_decoded = Some(decoded);
        }
    }
    let (_, mut own_cursor) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &all_sight, frame());
    let (_, mut ally_cursor) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &all_sight, frame());
    let (_, mut subject_cursor) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country("MNG".into()), &all_sight, frame());
    let (_, mut other_cursor) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country("TUR".into()), &all_sight, frame());
    let observer_own = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    let observer_ally = SeatSyncTarget::Observer {
        focus: Some("ENG".into()),
    };
    let (_, mut observer_own_cursor) =
        pre_world.extract_seat_baseline(observer_own.clone(), &all_sight, frame());
    let (_, mut observer_ally_cursor) =
        pre_world.extract_seat_baseline(observer_ally.clone(), &all_sight, frame());
    let (_, mut observer_none_cursor) = pre_world.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(),
    );
    let decode_delta = |delta: &augustus_core::sync::AuthoritativeDelta| {
        codec::decode_delta(&dict, &codec::encode_delta(&dict, delta).unwrap()).unwrap()
    };
    let own_delta = decode_delta(&post_world.extract_seat_delta(
        &mut own_cursor,
        event_frame(),
        &post_log,
        None,
    ));
    let ally_delta = decode_delta(&post_world.extract_seat_delta(
        &mut ally_cursor,
        event_frame(),
        &post_log,
        None,
    ));
    let subject_delta = decode_delta(&post_world.extract_seat_delta(
        &mut subject_cursor,
        event_frame(),
        &post_log,
        None,
    ));
    let other_delta = decode_delta(&post_world.extract_seat_delta(
        &mut other_cursor,
        event_frame(),
        &post_log,
        None,
    ));
    let observer_own_delta = decode_delta(&post_world.extract_seat_delta(
        &mut observer_own_cursor,
        event_frame(),
        &post_log,
        None,
    ));
    let observer_ally_delta = decode_delta(&post_world.extract_seat_delta(
        &mut observer_ally_cursor,
        event_frame(),
        &post_log,
        None,
    ));
    let observer_none_delta = decode_delta(&post_world.extract_seat_delta(
        &mut observer_none_cursor,
        event_frame(),
        &post_log,
        None,
    ));
    assert_eq!(own_delta.events, own_events);
    assert_eq!(
        own_delta.own.as_ref().and_then(|own| own.policies.as_ref()),
        Some(&own_state)
    );
    assert_eq!(observer_own_delta.events, own_events);
    assert_eq!(
        observer_own_delta
            .own
            .as_ref()
            .and_then(|own| own.policies.as_ref()),
        Some(&own_state)
    );
    for delta in [
        &ally_delta,
        &subject_delta,
        &other_delta,
        &observer_ally_delta,
        &observer_none_delta,
    ] {
        assert!(delta.events.is_empty(), "leaked policy events");
        assert!(
            delta.own.as_ref().is_none_or(|own| own.policies.is_none()),
            "leaked own policy row"
        );
    }
    let (pre_own_baseline, _) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &all_sight, frame());
    let pre_own_decoded = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &pre_own_baseline).unwrap(),
    )
    .unwrap();
    let mut own_shadow = POLICY_TEST_OPENING.state().clone();
    own_shadow
        .apply_authoritative_baseline(&pre_world, &pre_own_decoded)
        .unwrap();
    own_shadow
        .apply_authoritative_patch(&post_world, &own_delta)
        .unwrap();
    assert_eq!(own_shadow.country("FRA").unwrap().policies(), &own_state);
    assert_shadow(&own_shadow, Some("FRA"));
    let (pre_ally_baseline, _) =
        pre_world.extract_seat_baseline(SeatSyncTarget::Country("ENG".into()), &all_sight, frame());
    let pre_ally_decoded = codec::decode_baseline(
        &dict,
        &codec::encode_baseline(&dict, &pre_ally_baseline).unwrap(),
    )
    .unwrap();
    let mut ally_shadow = POLICY_TEST_OPENING.state().clone();
    ally_shadow
        .apply_authoritative_baseline(&pre_world, &pre_ally_decoded)
        .unwrap();
    ally_shadow
        .apply_authoritative_patch(&post_world, &ally_delta)
        .unwrap();
    assert_shadow(&ally_shadow, Some("ENG"));
    // 错投事件 60 与夹带他国私有政策行都必须拒绝且不改变影子修订号。
    let mut bad_event_delta = ally_delta.clone();
    bad_event_delta.events = own_events.clone();
    let revision = ally_shadow.change_log().revision;
    assert!(
        ally_shadow
            .apply_authoritative_patch(&post_world, &bad_event_delta)
            .is_err()
    );
    assert_eq!(ally_shadow.change_log().revision, revision);
    let mut injected_row = ally_delta.clone();
    injected_row.target = SeatSyncTarget::Observer { focus: None };
    injected_row.own = Some(CountryOwnPatch {
        policies: Some(own_state.clone()),
        ..Default::default()
    });
    assert!(
        ally_shadow
            .apply_authoritative_patch(&post_world, &injected_row)
            .is_err()
    );
    ally_shadow
        .apply_authoritative_patch(&post_world, &ally_delta)
        .unwrap();
    assert_shadow(&ally_shadow, Some("ENG"));
    // 换席清掉旧席私有行。
    let mut switched = ally_shadow.clone();
    switched
        .apply_authoritative_baseline(&post_world, &own_baseline_decoded.unwrap())
        .unwrap();
    assert_shadow(&switched, Some("FRA"));
    // 遗忘再发现：不重放事件、不恢复旧私有行。
    let (_, mut forget_cursor) = post_world.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        frame(),
    );
    let ally_provinces: Vec<u32> = post_world.owned_land_provinces("ENG").collect();
    let lost = post_world.extract_seat_delta(
        &mut forget_cursor,
        frame(),
        &Default::default(),
        Some(&SightDelta {
            revision: 2,
            changes: ally_provinces.iter().map(|&id| (id, 0)).collect(),
            discovered: vec![],
        }),
    );
    let lost = decode_delta(&lost);
    assert!(lost.forgotten.contains("ENG"));
    assert!(!lost.countries.contains_key("ENG"));
    assert!(lost.own.as_ref().is_none_or(|own| own.policies.is_none()));
    let mut forgot_shadow = POLICY_TEST_OPENING.state().clone();
    forgot_shadow
        .apply_authoritative_baseline(
            &post_world,
            &codec::decode_baseline(
                &dict,
                &codec::encode_baseline(
                    &dict,
                    &post_world
                        .extract_seat_baseline(
                            SeatSyncTarget::Country("FRA".into()),
                            &all_sight,
                            frame(),
                        )
                        .0,
                )
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
    forgot_shadow
        .apply_authoritative_patch(&post_world, &lost)
        .unwrap();
    assert!(
        forgot_shadow
            .country("ENG")
            .is_none_or(|country| country.policies().is_empty())
    );
    let regained = post_world.extract_seat_delta(
        &mut forget_cursor,
        frame(),
        &Default::default(),
        Some(&SightDelta {
            revision: 3,
            changes: ally_provinces.iter().map(|&id| (id, 2)).collect(),
            discovered: vec![],
        }),
    );
    let regained = decode_delta(&regained);
    assert!(regained.countries.contains_key("ENG"));
    assert!(regained.events.is_empty());
    assert!(
        regained
            .own
            .as_ref()
            .is_none_or(|own| own.policies.is_none())
    );
    forgot_shadow
        .apply_authoritative_patch(&post_world, &regained)
        .unwrap();
    assert!(
        forgot_shadow
            .country("ENG")
            .is_none_or(|country| country.policies().is_empty())
    );
    // 受限账本与客户端不可提交观察焦点。
    let standard = post_world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        LedgerPolicy::Standard,
        date,
        &QueryRequest::Policies,
    );
    let limited = post_world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &all_sight,
        LedgerPolicy::Limited,
        date,
        &QueryRequest::Policies,
    );
    assert_eq!(standard, limited);
    let QueryResponse::Policies(view) = standard else {
        panic!("expected own policy view");
    };
    assert!(view.can_submit);
    let mut observer_world = post_world.clone();
    let mut host = Host::local(&mut observer_world, 1, None).unwrap();
    assert!(matches!(
        host.submit(
            1,
            Proposal {
                generation: 1,
                seat: 1,
                sequence: 1,
                command: Command::SetPolicy {
                    country: "FRA".into(),
                    policy_id: "first_tax_act".into(),
                    active: false,
                    expected: view
                        .policies
                        .iter()
                        .find(|policy| policy.id == "first_tax_act")
                        .unwrap()
                        .disable
                        .expected
                        .clone()
                        .unwrap(),
                },
            },
        ),
        Err(FrameError::UnknownSeat(1))
    ));
    let _ = WorldChangeLog::default();
}

#[test]
fn policy_query_blob_and_observer_focus_are_own_scoped_and_read_only() {
    use augustus_core::LedgerPolicy;
    let (mut world, date) = policy_test_world();
    let ally_events = policy_test_enable(&mut world, "ENG", "first_mil_act", true, date);
    assert_eq!(ally_events.len(), 1);
    let tax_events = policy_test_enable(&mut world, "FRA", "first_tax_act", true, date);
    let dip_events = policy_test_enable(&mut world, "FRA", "first_dip_act", true, date);
    assert_eq!(tax_events.len() + dip_events.len(), 2);
    let mut opening = POLICY_TEST_OPENING.clone();
    *opening.state_mut() = world.clone();
    let (mut room, client, _) = room_for(&opening);
    room.lobby.limited_ledger = true;
    room.start().unwrap();
    let query_over_wire = |room: &mut AuthorityRoom,
                           client: &V4Link,
                           request_id: u64,
                           request: QueryRequest|
     -> QueryResponse {
        use augustus_net::v4::wire::QueryRequestPayload;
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
            assert!(Instant::now() < deadline, "missing policy query reply");
            thread::sleep(Duration::from_millis(1));
        }
    };
    let QueryResponse::Policies(eng_view) =
        query_over_wire(&mut room, &client, 1, QueryRequest::Policies)
    else {
        panic!("expected ENG policy view over wire");
    };
    assert_eq!(eng_view.country, "ENG");
    assert!(!eng_view.read_only && eng_view.can_submit);
    assert_eq!(eng_view.revision, 1);
    assert_eq!(
        eng_view
            .policies
            .iter()
            .filter(|policy| policy.active)
            .map(|policy| policy.id.as_str())
            .collect::<Vec<_>>(),
        ["first_mil_act"]
    );
    let eng_json = serde_json::to_string(&*eng_view).unwrap();
    assert!(!eng_json.contains("\"revision\":2"));
    assert_eq!(
        eng_view
            .policies
            .iter()
            .filter(|policy| policy.active)
            .count(),
        1
    );
    assert_eq!(
        eng_view
            .capacity
            .as_ref()
            .map(|capacity| capacity.total_used),
        Some(1)
    );
    let Some(QueryResponse::Policies(fra_view)) = room.query_local(&QueryRequest::Policies) else {
        panic!("expected FRA policy view on host");
    };
    assert_eq!(fra_view.country, "FRA");
    assert_eq!(fra_view.revision, 2);
    assert_eq!(
        fra_view
            .policies
            .iter()
            .filter(|policy| policy.active)
            .map(|policy| policy.id.as_str())
            .collect::<Vec<_>>(),
        ["first_dip_act", "first_tax_act"]
    );
    let all_sight = vec![2u8; world.visibility_for(Some("FRA")).len()];
    let query = |target: SeatSyncTarget, policy: LedgerPolicy| {
        world.execute_query(&target, &all_sight, policy, date, &QueryRequest::Policies)
    };
    let QueryResponse::Policies(observer_fra) = query(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        LedgerPolicy::Standard,
    ) else {
        panic!("expected focused observer policy view");
    };
    assert_eq!(observer_fra.country, "FRA");
    assert!(observer_fra.read_only && !observer_fra.can_submit);
    assert!(observer_fra.policies.iter().all(|policy| {
        policy.enable.expected.is_none()
            && policy.disable.expected.is_none()
            && !policy.enable.can_submit
            && !policy.disable.can_submit
    }));
    for observed in &observer_fra.policies {
        let own = fra_view
            .policies
            .iter()
            .find(|candidate| candidate.id == observed.id)
            .unwrap();
        assert_eq!(observed.active, own.active);
        assert_eq!(observed.started_on, own.started_on);
        assert_eq!(observed.enable.available, own.enable.available);
        assert_eq!(observed.enable.block, own.enable.block);
        assert_eq!(observed.disable.available, own.disable.available);
        assert_eq!(observed.disable.block, own.disable.block);
    }
    let QueryResponse::Policies(observer_eng) = query(
        SeatSyncTarget::Observer {
            focus: Some("ENG".into()),
        },
        LedgerPolicy::Limited,
    ) else {
        panic!("expected focused observer ENG policy view");
    };
    assert!(observer_eng.read_only && !observer_eng.can_submit);
    assert_eq!(observer_eng.revision, 1);
    assert_eq!(
        observer_eng
            .policies
            .iter()
            .filter(|policy| policy.active)
            .map(|policy| policy.id.as_str())
            .collect::<Vec<_>>(),
        ["first_mil_act"]
    );
    for target in [
        SeatSyncTarget::Observer { focus: None },
        SeatSyncTarget::Observer {
            focus: Some("ZZZ".into()),
        },
    ] {
        assert_eq!(
            query(target, LedgerPolicy::Standard),
            QueryResponse::Error(QueryError::NoCountry)
        );
    }
    assert_eq!(
        query(SeatSyncTarget::Country("FRA".into()), LedgerPolicy::Limited),
        query(
            SeatSyncTarget::Country("FRA".into()),
            LedgerPolicy::Standard
        )
    );
    let simulation = Simulation::new(date);
    let own = policy_test_session_read(&world, &simulation, "FRA");
    let own_country = own.query("country", &serde_json::Map::new()).unwrap();
    assert_eq!(own_country["policies"]["country"], "FRA");
    assert_eq!(own_country["policies"]["revision"], 2);
    assert_eq!(own_country["policies"]["active_count"], 2);
    assert_eq!(own_country["policies"]["total_used"], 2);
    assert_eq!(own_country["policies"]["next_month_charge"], 0);
    let foreign = own
        .query(
            "country",
            &serde_json::Map::from_iter([("tag".to_owned(), json!("ENG"))]),
        )
        .unwrap();
    assert!(foreign.get("policies").is_none());
    let legal = own.legal("policies", &serde_json::Map::new()).unwrap();
    assert_eq!(legal["scope"], "policies");
    assert!(legal["actions"].as_array().unwrap().iter().any(|action| {
        action["kind"] == "set_policy"
            && action["args"]["policy_id"] == "first_dip_act"
            && action["args"]["active"] == false
    }));
    assert_eq!(
        own.query(
            "policies",
            &serde_json::Map::from_iter([("tag".to_owned(), json!("ENG"))]),
        )
        .unwrap_err()
        .code,
        "query.invalid_argument"
    );
}

#[test]
fn policy_restricted_modifier_breakdown_ignores_private_sources_for_foreign_view() {
    let (mut world, date) = policy_test_world();
    let pre = world.clone();
    let events = policy_test_enable(&mut world, "FRA", "first_tax_act", true, date);
    assert_eq!(events.len(), 1);
    let events = policy_test_enable(&mut world, "FRA", "first_monopoly_act", true, date);
    assert_eq!(events.len(), 1);
    let simulation = Simulation::new(date);
    let restricted = |key: &str, viewer: &str, world: &World| {
        policy_test_session_read(world, &simulation, viewer)
            .query(
                "modifiers",
                &serde_json::Map::from_iter([
                    ("tag".to_owned(), json!("FRA")),
                    ("key".to_owned(), json!(key)),
                ]),
            )
            .unwrap()
    };
    let tax_post = restricted("global_tax_modifier", "ENG", &world);
    let tax_pre = restricted("global_tax_modifier", "ENG", &pre);
    assert_eq!(tax_post["restricted"], json!(true));
    assert_eq!(tax_post, tax_pre);
    let no_policy = |value: &Value| {
        !value["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["source"].get("policy").is_some())
    };
    assert!(no_policy(&tax_post));
    let own_tax = restricted("global_tax_modifier", "FRA", &world);
    assert_eq!(own_tax["restricted"], json!(false));
    assert!(
        own_tax["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["source"]["policy"]["policy_id"] == "first_tax_act" })
    );
    let own_autonomy = restricted("global_autonomy", "FRA", &world);
    assert!(
        own_autonomy["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["source"]["policy"]["policy_id"] == "first_tax_act")
    );
    let prod_restricted_post = restricted("production_efficiency", "ENG", &world);
    let prod_restricted_pre = restricted("production_efficiency", "ENG", &pre);
    assert_eq!(prod_restricted_post, prod_restricted_pre);
    assert!(no_policy(&prod_restricted_post));
    let own_prod = restricted("production_efficiency", "FRA", &world);
    assert!(
        own_prod["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["source"]["policy"]["policy_id"] == "first_monopoly_act" })
    );
    let tax_post_other = restricted("global_tax_modifier", "ENG", &pre);
    assert_eq!(tax_post_other, tax_pre);
}

#[test]
fn policy_dynamic_colonial_nation_never_copies_overlord_private_state_same_frame() {
    use augustus_core::{DynamicCountryKind, DynamicCountryMeta, SubjectKind, SubjectRelation};
    let (world, date) = policy_test_world();
    let base = policy_test_apply_relations(&world);
    let sight_len = base.visibility_for(Some("FRA")).len();
    let all_sight = vec![2u8; sight_len];
    let humans = ["FRA", "ENG", "MNG", "TUR"];
    let frame = || SeatFrame {
        date,
        humans: &humans,
        events: &[],
    };
    let (_, mut cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(),
    );
    let mut patch = base.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
    let province_id = 3u32;
    let province = patch.provinces.entry(province_id).or_default();
    province.owner = Some(Some("C00".into()));
    province.controller = Some(Some("C00".into()));
    let country = patch.countries.entry("C00".into()).or_default();
    country.capital = Some(Some(province_id));
    country.absolutism_milli = Some(0);
    country.government = Some(None);
    patch
        .lists
        .dynamic_countries
        .get_or_insert_default()
        .insert(
            "C00".into(),
            DynamicCountryMeta {
                kind: DynamicCountryKind::ColonialNation,
                parent_tag: "FRA".into(),
                colonial_region: "mini_region".into(),
                color_rgb: [10, 20, 30],
                name_key: "C00_NAME".into(),
                founded_on: date,
            },
        );
    patch.tables.subjects.insert(
        "C00".into(),
        Some(SubjectRelation {
            officers: false,
            overlord: "FRA".into(),
            kind: SubjectKind::Colony,
            type_id: "colony".into(),
            takes_diplo_slot: None,
            upgrades: Default::default(),
            established_on: Some(date),
            tariff_delta_permille: 0,
            liberty_delta: 0,
        }),
    );
    let mut post = base.clone();
    post.apply_authoritative_patch(&base, &patch).unwrap();
    assert!(
        post.country("C00")
            .is_some_and(|country| country.policies().is_empty())
    );
    let events = policy_test_enable(&mut post, "FRA", "first_tax_act", true, date);
    assert_eq!(events.len(), 1);
    assert!(policy_test_event_country(
        &events[0],
        "FRA",
        "first_tax_act",
        true
    ));
    let refresh = WorldChangeLog {
        month_ticked: true,
        ..Default::default()
    };
    let fra_state = post.country("FRA").unwrap().policies().clone();
    let dict = WireDictionary::new(&base).unwrap();
    let (_, mut fra_cursor) =
        base.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &all_sight, frame());
    let event_frame = || SeatFrame {
        date,
        humans: &humans,
        events: &events,
    };
    let delta = post.extract_seat_delta(&mut fra_cursor, event_frame(), &refresh, None);
    let delta = codec::decode_delta(&dict, &codec::encode_delta(&dict, &delta).unwrap()).unwrap();
    assert!(delta.countries.contains_key("C00"));
    assert!(
        delta
            .lists
            .dynamic_countries
            .as_ref()
            .is_some_and(|list| list.contains_key("C00"))
    );
    assert_eq!(delta.events, events);
    assert_eq!(
        delta.own.as_ref().and_then(|own| own.policies.as_ref()),
        Some(&fra_state)
    );
    assert_eq!(
        post.country("C00").unwrap().policies(),
        &augustus_core::PolicyState::default()
    );
    let (_, mut observer_focus_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &all_sight,
        frame(),
    );
    let observer_focus =
        post.extract_seat_delta(&mut observer_focus_cursor, event_frame(), &refresh, None);
    let observer_focus =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &observer_focus).unwrap()).unwrap();
    assert_eq!(observer_focus.events, events);
    assert_eq!(
        observer_focus
            .own
            .as_ref()
            .and_then(|own| own.policies.as_ref()),
        Some(&fra_state)
    );
    let (_, mut observer_none_cursor) = base.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &all_sight,
        frame(),
    );
    let observer_none =
        post.extract_seat_delta(&mut observer_none_cursor, event_frame(), &refresh, None);
    let observer_none =
        codec::decode_delta(&dict, &codec::encode_delta(&dict, &observer_none).unwrap()).unwrap();
    assert!(observer_none.events.is_empty());
    assert!(observer_none.own.is_none());
}

fn mandate_opening(occupied: bool) -> OpeningWorld {
    let mut extra = vec![
        ("history/countries/FRA - Fen.txt", "capital = 2 technology_group = belt government = monarchy add_government_reform = court"),
        ("history/diplomacy/celestial_empire.txt", "1444.1.1 = { celestial_emperor = FRA }"),
        ("common/static_modifiers/envoys.txt", "base_values = { diplomats = 3 }"),
        ("common/defines/contest.lua", "NDefines.NDiplomacy.PEACE_COST_TAKE_MANDATE = 1
            NDefines.NDiplomacy.PO_TAKE_MANDATE_PRESTIGE = 3
            NDefines.NDiplomacy.PO_TAKE_MANDATE_AE = 0"),
        ("common/cb_types/contest.txt", "cb_take_mandate = { valid_for_subject = no war_goal = throne
            prerequisites_self = { always = yes } prerequisites = { always = yes } }"),
        ("common/wargoal_types/contest.txt", "throne = { type = take_capital attacker = {
            peace_options = { po_take_mandate } peace_cost_factor = 1 prestige_factor = 1 badboy_factor = 1 } }"),
        ("common/on_actions/contest.txt", "on_mandate_of_heaven_lost = { add_stability = -1 }
            on_mandate_of_heaven_gained = { set_mandate = 64 set_meritocracy = 73 }"),
    ];
    if occupied {
        extra.push(("history/provinces/2 - Lark.txt", "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed"));
    }
    celestial_with(&extra)
}

fn contest(opening: &OpeningWorld) -> World {
    let date = opening.start_date();
    opening.state().clone().with_opening_wars(
        vec![augustus_core::OpeningWarSpec {
            started_on: date,
            casus_belli: augustus_core::CasusBelli::TakeMandate { reign: 0 },
            attackers: vec![("ENG".into(), date)],
            defenders: vec![("FRA".into(), date)],
        }],
        vec![],
    )
}

fn contest_save(opening: &OpeningWorld, world: &World, sim: &Simulation) -> Value {
    let envelope = augustus_core::SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: augustus_core::SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: opening.start_date(),
        game: SavedGame::capture(world, sim, "ENG"),
    };
    serde_json::from_slice(&augustus_core::SaveCodec::encode_json(&envelope).unwrap()).unwrap()
}

#[test]
fn negotiated_peace_waits_for_the_other_seat_and_keeps_the_terms_private() {
    use augustus_core::lockstep::{Host, Proposal, Seat};
    use augustus_core::{EventSink, PeaceOffer, SaveCodec};

    let game = mandate_opening(true);
    let date = game.start_date();
    let dict = WireDictionary::new(game.state()).unwrap();
    let recipient = SeatSyncTarget::Country("FRA".into());
    let targets = [
        recipient.clone(),
        SeatSyncTarget::Country("ENG".into()),
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        SeatSyncTarget::Observer { focus: None },
    ];
    let baseline = |world: &World, target| {
        let (base, cursor) = world.extract_seat_baseline(target, &[2; 7], frame(date));
        let bytes = codec::encode_baseline(&dict, &base).unwrap();
        let decoded = codec::decode_baseline(&dict, &bytes).unwrap();
        let mut shadow = game.state().clone();
        shadow
            .apply_authoritative_baseline(game.state(), &decoded)
            .unwrap();
        (cursor, shadow)
    };
    for ai in [false, true] {
        let mut world = contest(&game);
        let id = world.war_between("ENG", "FRA").unwrap().id();
        let seats = [(1, "ENG"), (2, "FRA")].map(|(n, tag)| {
            (
                n,
                Seat {
                    country: tag.into(),
                    peer: Some(n),
                },
            )
        });
        let mut host = Host::new(&mut world, 1, seats.into(), ai, 0).unwrap();
        let mut sim = Simulation::new(date);
        let mut streams = targets.clone().map(|target| {
            let (cursor, shadow) = baseline(&world, target.clone());
            assert!(shadow.peace_inbox("FRA").next().is_none());
            (target, cursor, shadow)
        });
        world.take_change_log();
        let mut replicate =
            |world: &mut World,
             events: &[SimulationEvent],
             recipient_rows: BTreeMap<u64, Option<PeaceOffer>>| {
                let log = world.take_change_log();
                let empty = BTreeMap::new();
                for (target, cursor, shadow) in &mut streams {
                    let is_recipient = *target == recipient;
                    let expected = if is_recipient {
                        &recipient_rows
                    } else {
                        &empty
                    };
                    let delta = world.extract_seat_delta(
                        cursor,
                        SeatFrame {
                            events,
                            ..frame(date)
                        },
                        &log,
                        None,
                    );
                    assert_eq!(&delta.tables.peace_offers, expected, "{target:?}");
                    let bytes = codec::encode_delta(&dict, &delta).unwrap();
                    let patch = codec::decode_delta(&dict, &bytes).unwrap();
                    assert_eq!(&patch.tables.peace_offers, expected, "{target:?}");
                    shadow
                        .apply_authoritative_patch(game.state(), &patch)
                        .unwrap();
                    let inbox = if is_recipient {
                        world.peace_inbox("FRA").collect()
                    } else {
                        Vec::new()
                    };
                    assert_eq!(
                        shadow.peace_inbox("FRA").collect::<Vec<_>>(),
                        inbox,
                        "{target:?}"
                    );
                }
            };
        let mut send = |world: &mut World, seat, sequence, command| {
            host.submit(
                seat,
                Proposal {
                    generation: 1,
                    seat,
                    sequence,
                    command,
                },
            )
            .unwrap();
            let mut sink = EventSink::for_commit();
            let (_, outcome) = host
                .seal(world, &mut sim, vec![], false, &mut sink)
                .unwrap();
            (
                outcome.receipts.into_iter().next().unwrap().result,
                sink.drain().collect::<Vec<_>>(),
            )
        };
        let reply = |actor: &str, offer_id, accept| Command::RespondPeace {
            actor: actor.into(),
            offer_id,
            accept,
        };
        let (result, events) = send(
            &mut world,
            1,
            1,
            Command::DemandMandate {
                war_id: id,
                proposer: "ENG".into(),
                target: "FRA".into(),
            },
        );
        result.unwrap();
        assert!(world.war(id).is_some());
        assert!(world.truce_between("ENG", "FRA").is_none());
        assert_eq!(world.celestial_emperor(), Some("FRA"));
        let (pending, offer) = world.peace_inbox("FRA").next().unwrap();
        assert!(offer.terms.take_mandate);
        let first = offer.clone();
        replicate(&mut world, &events, [(pending, Some(first.clone()))].into());
        for target in targets.clone() {
            let is_recipient = target == recipient;
            let (_, shadow) = baseline(&world, target);
            assert_eq!(
                shadow.peace_inbox("FRA").next(),
                is_recipient.then_some((pending, &first))
            );
        }
        let saved = contest_save(&game, &world, &Simulation::new(date));
        let restored = SaveCodec::decode_json(&serde_json::to_vec(&saved).unwrap())
            .unwrap()
            .game
            .restore(game.state())
            .unwrap();
        assert_eq!(
            restored.world.peace_inbox("FRA").next(),
            Some((pending, &first))
        );
        let (result, events) = send(&mut world, 1, 2, reply("ENG", pending, true));
        assert!(result.is_err());
        replicate(&mut world, &events, BTreeMap::new());
        let (result, events) = send(&mut world, 2, 1, reply("FRA", pending, false));
        result.unwrap();
        assert!(world.war(id).is_some());
        assert!(world.peace_inbox("FRA").next().is_none());
        replicate(&mut world, &events, [(pending, None)].into());

        let (result, events) = send(
            &mut world,
            1,
            3,
            Command::NegotiatePeace {
                war_id: id,
                proposer: "ENG".into(),
                target: "FRA".into(),
                offer: false,
                provinces: vec![],
                ducats_loans: 0,
                annul_alliances: vec![],
                return_cores: vec![],
                special_terms: vec![],
            },
        );
        result.unwrap();
        let (white, offer) = world.peace_inbox("FRA").next().unwrap();
        let offer = offer.clone();
        replicate(&mut world, &events, [(white, Some(offer))].into());
        let (result, events) = send(&mut world, 2, 2, reply("FRA", pending, true));
        assert!(result.is_err());
        assert!(world.war(id).is_some());
        replicate(&mut world, &events, BTreeMap::new());
        let (result, events) = send(&mut world, 2, 3, reply("FRA", white, true));
        result.unwrap();
        assert!(world.war(id).is_none());
        assert!(world.truce_between("ENG", "FRA").is_some());
        assert_eq!(world.celestial_emperor(), Some("FRA"));
        assert!(world.peace_inbox("FRA").next().is_none());
        replicate(&mut world, &events, [(white, None)].into());
    }
}

#[test]
fn diplomatic_invitations_wait_for_the_recipient_and_keep_the_inbox_private() {
    use augustus_core::{
        CasusBelli, CommandOutcome, CovertTerm, DiplomacyState, DiplomaticAction,
        DiplomaticOfferKind, EventSink, OpeningWarSpec, OpinionModifier, OpinionModifierKind,
        espionage::CovertWarGoal,
        lockstep::{Host, Proposal},
        query::OwnedPeaceTerms,
    };
    use augustus_net::v4::wire::{BaselineChunk, CommandResult};

    let opening = &BASE;
    let date = opening.start_date();
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_opinion_modifier(
        "ENG",
        "FRA",
        OpinionModifier {
            kind: OpinionModifierKind::ImprovedRelations,
            value_milli: 200_000,
            yearly_decay_milli: 0,
            max_abs_milli: 200_000,
        },
    );
    let mut rules = opening.state().diplomacy_rules().clone();
    rules.covert = Default::default();
    let initial = opening
        .state()
        .clone()
        .with_diplomacy(diplomacy)
        .with_diplomacy_rules(rules);
    let dict = WireDictionary::new(&initial).unwrap();
    let alliance = Command::OfferAlliance {
        actor: "FRA".into(),
        target: "ENG".into(),
    };
    let access = Command::RequestMilitaryAccess {
        actor: "FRA".into(),
        target: "ENG".into(),
    };
    let answer = |actor: &str, offer_id, accept| Command::RespondDiplomaticOffer {
        actor: actor.into(),
        offer_id,
        accept,
    };
    let recipient = SeatSyncTarget::Country("ENG".into());
    let sight = vec![2; initial.visibility_for(Some("ENG")).len()];

    // 玩家在战争期间取得报价，提交时房间里的双方已经和平。
    let wartime = initial.clone().with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date,
            casus_belli: CasusBelli::Covert(CovertWarGoal::SpyDiscovered),
            attackers: vec![("ENG".into(), date)],
            defenders: vec![("FRA".into(), date)],
        }],
        vec![],
    );
    let war_id = wartime.war_between("ENG", "FRA").unwrap().id();
    let terms = OwnedPeaceTerms {
        covert: vec![CovertTerm::ConcedeDefeat],
        ..Default::default()
    };
    let (_, expected) = wartime
        .covert_peace_order(war_id, "ENG", "FRA", terms, date)
        .unwrap();
    let stale = Command::ConcludeCovertPeace {
        proposer: "ENG".into(),
        expected: Box::new(expected),
    };
    assert!(wartime.commerce_order_visible("ENG", &sight, date, &stale));

    for ai in [false, true] {
        let (mut room, client, peer, _) = resumable_world(opening, &initial, date);
        room.lobby.state.scenario.ai = ai;
        room.start().unwrap();
        let Message::Launch {
            generation,
            sequence: 0,
        } = receive(&mut room, &client)
        else {
            panic!("missing launch")
        };
        let (host_seat, guest_seat) = (
            room.lobby.state.members[&HOST].seat.unwrap(),
            room.lobby.state.members[&peer].seat.unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            room.poll().unwrap();
            if let Some(Frame::BaselineChunk(BaselineChunk::End)) = client.poll().unwrap() {
                client.send(Message::SyncAck(room.tick())).unwrap();
                break;
            }
            assert!(Instant::now() < deadline, "missing initial baseline");
            thread::sleep(Duration::from_millis(1));
        }
        room_query(&mut room, &client, 1, QueryRequest::Advisors);

        let mut sequence = 0;
        let mut local = |room: &mut AuthorityRoom, command| {
            sequence += 1;
            room.local(Message::SubmitCommand(Proposal {
                generation,
                seat: host_seat,
                sequence,
                command,
            }))
            .unwrap();
            let mut receipt = None;
            for update in std::iter::from_fn(|| room.pop_local()) {
                match update {
                    LocalUpdate::Delta(delta) => assert!(delta.tables.diplomatic_offers.is_empty()),
                    LocalUpdate::Message(m) => {
                        if let Message::CommandReceipt(r) = *m {
                            assert_eq!((r.seat, r.sequence), (host_seat, sequence));
                            receipt = Some(r.result);
                        }
                    }
                    _ => {}
                }
            }
            receipt.unwrap()
        };
        let delta = |room: &mut AuthorityRoom| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                room.poll().unwrap();
                match client.poll().unwrap() {
                    Some(Frame::StateDelta {
                        server_tick, data, ..
                    }) => {
                        client.send(Message::DeltaAck(server_tick)).unwrap();
                        assert_eq!(server_tick, room.tick());
                        break codec::decode_delta(&dict, &data)
                            .unwrap()
                            .tables
                            .diplomatic_offers;
                    }
                    Some(Frame::Control(m)) if matches!(*m, Message::CommandReceipt(_)) => {
                        panic!("the guest received the host's receipt")
                    }
                    _ => {}
                }
                assert!(Instant::now() < deadline, "missing invitation delta");
                thread::sleep(Duration::from_millis(1));
            }
        };
        let remote = |room: &mut AuthorityRoom, sequence, command| {
            client
                .send(Message::SubmitCommand(Proposal {
                    generation,
                    seat: guest_seat,
                    sequence,
                    command,
                }))
                .unwrap();
            let Message::CommandReceipt(r) = receive(room, &client) else {
                panic!("missing recipient receipt")
            };
            assert_eq!((r.seat, r.sequence), (guest_seat, sequence));
            for update in std::iter::from_fn(|| room.pop_local()) {
                match update {
                    LocalUpdate::Delta(delta) => assert!(delta.tables.diplomatic_offers.is_empty()),
                    LocalUpdate::Message(m) if matches!(*m, Message::CommandReceipt(_)) => {
                        panic!("the host received the guest's receipt")
                    }
                    _ => {}
                }
            }
            r.result
        };
        let rejected = |result, expected: &str| {
            assert!(matches!(result, CommandResult::Rejected { code, .. } if code == expected));
        };

        assert!(matches!(
            local(&mut room, alliance.clone()),
            CommandResult::Applied(CommandOutcome::Applied)
        ));
        assert!(!room.world().diplomacy().allied("FRA", "ENG"));
        let offer = room
            .world()
            .diplomatic_inbox("ENG", date)
            .next()
            .unwrap()
            .clone();
        let id = offer.id;
        assert_eq!(
            offer.kind,
            DiplomaticOfferKind::Native(DiplomaticAction::OfferAlliance)
        );
        assert_eq!(delta(&mut room), [(id, Some(offer.clone()))].into());
        for target in [
            recipient.clone(),
            SeatSyncTarget::Country("FRA".into()),
            SeatSyncTarget::Observer {
                focus: Some("ENG".into()),
            },
        ] {
            let owns_offer = target == recipient;
            let (baseline, _) = room
                .world()
                .extract_seat_baseline(target, &sight, frame(date));
            let decoded =
                codec::decode_baseline(&dict, &codec::encode_baseline(&dict, &baseline).unwrap())
                    .unwrap();
            let mut shadow = initial.clone();
            shadow
                .apply_authoritative_baseline(&initial, &decoded)
                .unwrap();
            assert_eq!(
                shadow.diplomatic_inbox("ENG", date).next(),
                owns_offer.then_some(&offer)
            );
        }

        rejected(
            local(&mut room, answer("FRA", id, true)),
            "diplomacy.invalid_offer",
        );
        assert!(delta(&mut room).is_empty());
        rejected(
            local(&mut room, alliance.clone()),
            "diplomacy.pending_offer",
        );
        assert!(delta(&mut room).is_empty());
        assert!(matches!(
            remote(&mut room, 1, answer("ENG", id, false)),
            CommandResult::Applied(CommandOutcome::Applied)
        ));
        assert_eq!(delta(&mut room), [(id, None)].into());
        assert!(!room.world().diplomacy().allied("FRA", "ENG"));
        rejected(
            remote(&mut room, 2, answer("ENG", id, false)),
            "diplomacy.invalid_offer",
        );
        assert!(delta(&mut room).is_empty());

        assert!(matches!(
            local(&mut room, access.clone()),
            CommandResult::Applied(CommandOutcome::Applied)
        ));
        assert!(!room.world().diplomacy().has_military_access("FRA", "ENG"));
        let offer = room
            .world()
            .diplomatic_inbox("ENG", date)
            .next()
            .unwrap()
            .clone();
        assert_eq!(
            offer.kind,
            DiplomaticOfferKind::Native(DiplomaticAction::RequestMilitaryAccess)
        );
        assert_eq!(delta(&mut room), [(offer.id, Some(offer.clone()))].into());
        let dispatched = room.world().diplomacy().diplomat_pool("FRA");
        let tick = room.tick();
        let reject_input = |room: &mut AuthorityRoom, seat, command| {
            client
                .send(Message::SubmitCommand(Proposal {
                    generation,
                    seat,
                    sequence: 3,
                    command,
                }))
                .unwrap();
            assert!(matches!(receive(room, &client), Message::Reject(_)));
        };
        reject_input(&mut room, host_seat, stale.clone());
        assert!(matches!(
            remote(&mut room, 3, stale.clone()),
            CommandResult::Rejected { code, detail } if code == "net.denied" && detail.is_empty()
        ));
        reject_input(&mut room, guest_seat, answer("ENG", offer.id, true));
        assert_eq!(room.tick(), tick);
        assert!(matches!(
            remote(&mut room, 4, answer("ENG", offer.id, true)),
            CommandResult::Applied(CommandOutcome::Applied)
        ));
        assert_eq!(delta(&mut room), [(offer.id, None)].into());
        assert!(room.world().diplomacy().has_military_access("FRA", "ENG"));
        assert_eq!(room.world().diplomacy().diplomat_pool("FRA"), dispatched);
    }

    let mut world = initial;
    let mut host = Host::local(&mut world, 1, Some("FRA")).unwrap();
    host.submit(
        1,
        Proposal {
            generation: 1,
            seat: 1,
            sequence: 1,
            command: access,
        },
    )
    .unwrap();
    let (_, outcome) = host
        .seal(
            &mut world,
            &mut Simulation::new(date),
            vec![],
            false,
            &mut EventSink::for_commit(),
        )
        .unwrap();
    outcome.receipts.into_iter().next().unwrap().result.unwrap();
    assert!(world.diplomacy().has_military_access("FRA", "ENG"));
    assert!(world.diplomatic_inbox("ENG", date).next().is_none());
}

#[test]
fn mandate_war_save_rejects_future_and_legacy_claims_but_allows_expired_white_peace() {
    use augustus_core::{CasusBelli, SaveCodec};
    let opening = mandate_opening(true);
    let date = opening.start_date();
    let world = contest(&opening);
    let war_id = world.war_between("ENG", "FRA").unwrap().id();
    let id = war_id.to_string();
    let current = contest_save(&opening, &world, &Simulation::new(date));
    let decode = |v: &Value| SaveCodec::decode_json(&serde_json::to_vec(v).unwrap());
    let mut restored = decode(&current)
        .unwrap()
        .game
        .restore(opening.state())
        .unwrap();
    assert_eq!(
        restored.world.war(war_id).unwrap().casus_belli(),
        CasusBelli::TakeMandate { reign: 0 }
    );
    // 保持同一占领和战分，先证明此战在当前任期确实能成交。
    let claim = Command::DemandMandate {
        war_id,
        proposer: "ENG".into(),
        target: "FRA".into(),
    };
    restored.world.execute(claim.clone(), date).unwrap();
    assert_eq!(restored.world.celestial_emperor(), Some("ENG"));

    let mut missing = current.clone();
    missing["game"]["wars"]["active"][&id]
        .as_object_mut()
        .unwrap()
        .remove("casus_belli")
        .unwrap();
    assert!(decode(&missing).is_err());
    let mut missing_reign = current.clone();
    missing_reign["game"]["wars"]["active"][&id]["casus_belli"]["take_mandate"] = json!({});
    assert!(decode(&missing_reign).is_err());
    let mut wrong_holder = current.clone();
    wrong_holder["game"]["celestial"]["seat"]["Held"]["holder"] = json!("ENG");
    assert!(
        decode(&wrong_holder)
            .unwrap()
            .game
            .restore(opening.state())
            .is_err()
    );
    let mut future = current.clone();
    future["game"]["wars"]["active"][&id]["casus_belli"] =
        json!(CasusBelli::TakeMandate { reign: 1 });
    assert!(
        decode(&future)
            .unwrap()
            .game
            .restore(opening.state())
            .is_err()
    );

    let mut old = current.clone();
    old["schema_version"] = json!(17);
    assert!(decode(&old).is_err());

    // 原帝复位后，上一任期的战争仍允许普通和谈。
    let mut expired = current;
    expired["game"]["celestial"]["reign"] = json!(2);
    let mut loaded = decode(&expired)
        .unwrap()
        .game
        .restore(opening.state())
        .unwrap()
        .world;
    assert_eq!(
        loaded.execute(claim, date),
        Err(augustus_core::CommandError::Peace(
            augustus_core::PeaceError::InvalidMandate
        ))
    );
    loaded
        .execute(
            Command::NegotiatePeace {
                war_id,
                proposer: "ENG".into(),
                target: "FRA".into(),
                offer: false,
                provinces: vec![],
                ducats_loans: 0,
                annul_alliances: vec![],
                return_cores: vec![],
                special_terms: vec![],
            },
            date,
        )
        .unwrap();
    assert!(!loaded.at_war("ENG", "FRA"));
    assert_eq!(loaded.celestial_emperor(), Some("FRA"));
}

#[test]
fn mandate_transfer_after_settlement_reloads_without_previous_land_and_rebuilds_next_month() {
    use augustus_core::{CelestialSeat, SaveCodec};
    let game = mandate_opening(true);
    let mut world = contest(&game);
    let mut sim = Simulation::new(game.start_date());
    let restore = |world: &World, sim: &Simulation| {
        let saved = contest_save(&game, world, sim);
        SaveCodec::decode_json(&serde_json::to_vec(&saved).unwrap())
            .unwrap()
            .game
            .restore(game.state())
            .unwrap()
    };
    let last = |world: &World| {
        let CelestialSeat::Held { mandate, .. } = &world.celestial().seat else {
            panic!("no holder")
        };
        mandate.last_month.clone()
    };
    let sees_last = |world: &World, date, tag: &str, hidden: &str| {
        let mut vis = vec![2; 7];
        for province in world.owned_land_provinces(hidden) {
            vis[province as usize] = 0;
        }
        let QueryResponse::Celestial(view) = world.execute_query(
            &SeatSyncTarget::Country(tag.into()),
            &vis,
            LedgerPolicy::Standard,
            date,
            &QueryRequest::Celestial,
        ) else {
            panic!("missing court")
        };
        view.private
            .as_ref()
            .unwrap()
            .mandate_income
            .as_ref()
            .unwrap()
            .last
            .is_some()
    };
    sim.advance_days(&mut world, 20, None);
    let date = sim.clock().date();
    assert_eq!(last(&world).unwrap().date, date);
    assert!(sees_last(&world, date, "FRA", "ENG"));
    let before = restore(&world, &sim);
    assert_eq!(before.world.celestial(), world.celestial());
    let war_id = world.war_between("ENG", "FRA").unwrap().id();
    world
        .execute(
            Command::DemandMandate {
                war_id,
                proposer: "ENG".into(),
                target: "FRA".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(world.celestial_emperor(), Some("ENG"));
    assert_eq!(world.celestial().reign, 1);
    assert!(last(&world).is_none());
    let mut after = restore(&world, &sim);
    assert_eq!(after.world.celestial(), world.celestial());
    assert!(!sees_last(&after.world, date, "ENG", "FRA"));
    let balance = world.mandate().unwrap();
    sim.advance_days(&mut world, 31, None);
    after.simulation.advance_days(&mut after.world, 31, None);
    let next = sim.clock().date();
    let statement = last(&after.world).unwrap();
    assert_eq!(statement.date, next);
    assert_eq!(statement.opening, balance);
    assert_eq!(world.celestial(), after.world.celestial());
    let reloaded = restore(&after.world, &after.simulation);
    assert!(sees_last(&reloaded.world, next, "ENG", "FRA"));
}

fn attach_mandate_observer(room: &mut AuthorityRoom, player: &V4Link) -> V4Link {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let watcher = V4Link::new(
        TcpStream::connect(listener.local_addr().unwrap()).unwrap(),
        false,
    )
    .unwrap();
    room.attach(V4Link::new(listener.accept().unwrap().0, true).unwrap());
    let scenario = room.lobby.state.scenario.clone();
    watcher
        .send(Message::Hello(Hello {
            versions: Default::default(),
            nickname: "Watcher".into(),
            role: Role::Observer,
            password: None,
            admin_password: None,
            content: scenario.content.clone(),
        }))
        .unwrap();
    assert!(matches!(receive(room, &watcher), Message::Welcome { .. }));
    for action in [
        None,
        Some(Action::Loaded {
            scenario_rev: scenario.scenario_rev,
            content: scenario.content,
        }),
        Some(Action::Ready(true)),
    ] {
        if let Some(action) = action {
            watcher
                .send(Message::LobbyAction {
                    rev: room.lobby.state.rev,
                    action,
                })
                .unwrap();
        }
        assert!(matches!(receive(room, &watcher), Message::LobbyState(_)));
        assert!(matches!(receive(room, player), Message::LobbyState(_)));
    }
    watcher
}

#[test]
fn mandate_declaration_and_treaty_require_control_even_when_paused_or_focused() {
    use augustus_core::{CasusBelli, lockstep::Proposal, query::OwnedPeaceTerms};
    let opening = mandate_opening(false);
    let date = opening.start_date();
    let world = opening
        .state()
        .clone()
        .with_visibility_map([], [("ENG".into(), vec![1, 2, 3])].into());
    let declare = |reign, call_allies| QueryRequest::MandateDeclaration {
        target: "FRA".into(),
        reign,
        call_allies,
    };
    let seat = SeatSyncTarget::Country("ENG".into());
    let read = |vis: &[u8]| {
        world.execute_query(
            &seat,
            vis,
            LedgerPolicy::Standard,
            date,
            &declare(None, vec![]),
        )
    };
    assert!(matches!(
        read(&[]),
        QueryResponse::Error(QueryError::UnavailableTarget)
    ));
    assert!(matches!(
        read(&[0, 0, 1]),
        QueryResponse::MandateDeclaration(_)
    ));
    let vis = [0, 2, 2, 2, 2, 2, 2];
    let (base, _) = world.extract_seat_baseline(
        seat.clone(),
        &vis,
        SeatFrame {
            date,
            humans: &["ENG", "FRA"],
            events: &[],
        },
    );
    let mut shadow = world.clone();
    shadow.apply_authoritative_baseline(&world, &base).unwrap();
    assert!(matches!(
        shadow.execute_query(
            &seat,
            &vis,
            LedgerPolicy::Standard,
            date,
            &declare(None, vec![])
        ),
        QueryResponse::Error(_)
    ));
    let (mut room, player, peer, _) = resumable_world(&opening, &world, date);
    let watcher = attach_mandate_observer(&mut room, &player);
    room.start().unwrap();
    let Message::Launch {
        generation,
        sequence,
    } = receive(&mut room, &player)
    else {
        panic!("missing launch")
    };
    let mut request = 0;
    let mut ask = |room: &mut AuthorityRoom, link: &V4Link, req| {
        request += 1;
        room_query(room, link, request, req)
    };
    let mut guarded = |room: &mut AuthorityRoom, req: QueryRequest| {
        let positive = ask(room, &player, req.clone());
        for focus in [Some("ENG".to_owned()), Some("FRA".to_owned()), None] {
            watcher
                .send(Message::Control(Control::ObserveCountry(focus)))
                .unwrap();
            assert_eq!(
                ask(room, &watcher, req.clone()),
                QueryResponse::Error(QueryError::NoCountry)
            );
        }
        room.local(Message::Control(Control::TakeOver(peer)))
            .unwrap();
        assert_eq!(
            ask(room, &player, req.clone()),
            QueryResponse::Error(QueryError::NoCountry)
        );
        room.local(Message::Control(Control::Return(peer))).unwrap();
        assert_eq!(ask(room, &player, req), positive);
        assert_eq!(room.simulation().clock().date(), date);
        positive
    };
    let QueryResponse::MandateDeclaration(q) = guarded(&mut room, declare(None, vec![])) else {
        panic!("missing declaration")
    };
    assert_eq!(q.attacker, "ENG");
    assert_eq!(q.target, "FRA");
    assert_eq!(q.reign, world.celestial().reign);
    assert!(q.call_allies.is_empty());
    assert_eq!(
        room_query(&mut room, &player, 99, declare(Some(q.reign), vec![])),
        QueryResponse::MandateDeclaration(q.clone())
    );
    let cb = CasusBelli::TakeMandate { reign: q.reign };
    assert_eq!(
        world
            .quote_declaration(&q.attacker, &q.target, Some(cb), &q.call_allies, date)
            .unwrap()
            .cost,
        q.cost
    );
    for bad in [
        declare(Some(q.reign + 1), vec![]),
        declare(Some(q.reign), vec!["FRA".into()]),
    ] {
        assert!(matches!(
            room_query(&mut room, &player, 100, bad),
            QueryResponse::Error(_)
        ));
    }
    let order = |cb, call_allies, expected| Command::DeclareWarQuoted {
        attacker: q.attacker.clone(),
        defender: q.target.clone(),
        cb,
        call_allies,
        expected,
    };
    let mut stale_cost = q.cost;
    stale_cost.breaks_truce = !stale_cost.breaks_truce;
    let mut check = world.clone();
    for bad in [
        order(cb, vec![], stale_cost),
        order(
            CasusBelli::TakeMandate { reign: q.reign + 1 },
            vec![],
            q.cost,
        ),
        order(cb, vec!["FRA".into()], q.cost),
    ] {
        assert!(check.execute(bad, date).is_err());
        assert!(!check.at_war("ENG", "FRA"));
    }
    player
        .send(Message::SubmitCommand(Proposal {
            generation,
            sequence: sequence + 1,
            seat: room.lobby.state.members[&peer].seat.unwrap(),
            command: order(cb, q.call_allies.clone(), q.cost),
        }))
        .unwrap();
    assert!(matches!(
        room_query(&mut room, &player, 101, declare(Some(q.reign), vec![])),
        QueryResponse::Error(_)
    ));
    let war = room.world().war_between("ENG", "FRA").unwrap();
    assert_eq!(war.casus_belli(), cb);
    let id = war.id();
    let peace = |war_id| QueryRequest::PeaceQuote {
        war_id,
        target: "FRA".into(),
        terms: OwnedPeaceTerms {
            take_mandate: true,
            ..Default::default()
        },
    };
    for wrong in [0, id + 1] {
        assert!(matches!(
            room_query(&mut room, &player, 102, peace(wrong)),
            QueryResponse::Error(_)
        ));
    }
    let QueryResponse::PeaceQuote(quote) = guarded(&mut room, peace(id)) else {
        panic!("missing peace terms")
    };
    assert_eq!(quote.war_id, id);
    assert_eq!(quote.target, "FRA");
    assert!(!quote.quote.white_peace);
}

#[test]
fn tcp_resume_restores_private_court_and_inbox_only_to_the_controlling_seat() {
    use augustus_core::lockstep::Proposal;
    use augustus_net::{
        lobby::Status,
        v4::{ShadowClient, client::Poll, wire::CommandResult},
    };

    fn connect(room: &mut AuthorityRoom, world: &World) -> ShadowClient {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        room.attach(V4Link::new(listener.accept().unwrap().0, true).unwrap());
        ShadowClient::new(world.clone(), V4Link::new(stream, false).unwrap()).unwrap()
    }

    #[track_caller]
    fn wait(
        room: &mut AuthorityRoom,
        client: &mut ShadowClient,
        mut done: impl FnMut(&AuthorityRoom, &ShadowClient, &Poll) -> bool,
    ) -> Poll {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            room.poll().unwrap();
            let update = client.poll().unwrap();
            assert!(!update.disconnected && update.rejected.is_empty());
            if done(room, client, &update) {
                return update;
            }
            assert!(Instant::now() < deadline, "missing TCP update");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn query(
        room: &mut AuthorityRoom,
        client: &mut ShadowClient,
        id: u64,
        request: QueryRequest,
    ) -> QueryResponse {
        client
            .send_query(id, serde_json::to_vec(&request).unwrap())
            .unwrap();
        let update = wait(room, client, |_, _, p| !p.query_replies.is_empty());
        let reply = update.query_replies.into_iter().next().unwrap();
        assert_eq!(reply.request_id, id);
        assert_eq!(reply.world_revision, room.tick());
        serde_json::from_slice(&reply.payload).unwrap()
    }

    fn denied(room: &mut AuthorityRoom, client: &mut ShadowClient, id: u64) {
        assert_eq!(client.monthly_power, None);
        for (i, request) in [
            (id, QueryRequest::Advisors),
            (id + 1, QueryRequest::TributaryInbox),
        ] {
            assert_eq!(
                query(room, client, i, request),
                QueryResponse::Error(QueryError::NoCountry)
            );
        }
    }

    let opening = celestial_with(&[
        (
            "common/static_modifiers/zz_court.txt",
            "base_values = { advisor_pool = 1 diplomats = 2 }",
        ),
        (
            "common/defines/tribute.lua",
            "NDefines.NDiplomacy.DIPLOMAT_COOLDOWN_TIME = 3",
        ),
        (
            "common/subject_types/special.txt",
            "tributary_state = { can_send_tribute = yes is_voluntary = yes is_potential_overlord = { always = yes } }",
        ),
        (
            "common/diplomatic_actions/court.txt",
            "ask_for_tributary_state_action = { condition = { potential = { always = yes } allow = { always = yes } } }",
        ),
    ]);
    let date = opening.start_date();
    let mut world = opening.state().clone().with_visibility_map(
        [],
        [("ENG".into(), vec![1, 2, 3]), ("FRA".into(), vec![4, 5, 6])].into(),
    );
    world.take_loan("ENG", date).unwrap();
    let initial = world.monthly_monarch_power("ENG").unwrap();
    let mut first = scenario(&opening, "MINI_OPENING");
    first.content = content_fingerprint(&world).unwrap();
    let lobby = Lobby::new(first, Capacity::default(), "Host".into(), "Mini".into()).unwrap();
    let mut room = AuthorityRoom::new(lobby, &world, None, Default::default()).unwrap();
    for action in [Action::SelectCountry("FRA".into()), Action::Ready(true)] {
        room.local(Message::LobbyAction {
            rev: room.lobby.state.rev,
            action,
        })
        .unwrap();
    }
    let join = |r: &mut AuthorityRoom, role: Role, name: &str| {
        let mut c = connect(r, &world);
        c.hello(Hello {
            versions: Default::default(),
            nickname: name.into(),
            role,
            password: None,
            admin_password: None,
            content: r.lobby.state.scenario.content.clone(),
        })
        .unwrap();
        wait(r, &mut c, |_, _, p| p.room_changed);
        c.loaded(world.clone()).unwrap();
        wait(r, &mut c, |_, _, p| p.room_changed);
        if role == Role::Human {
            c.action(Action::SelectCountry("ENG".into())).unwrap();
            wait(r, &mut c, |_, _, p| p.room_changed);
        }
        c.action(Action::Ready(true)).unwrap();
        wait(r, &mut c, |_, _, p| p.room_changed);
        c
    };
    let mut player = join(&mut room, Role::Human, "Guest");
    let mut watcher = join(&mut room, Role::Observer, "Watcher");
    let peer = player.peer.unwrap();
    let seat = room.lobby.state.members[&peer].seat.unwrap();
    room.start().unwrap();
    let (generation, sequence) = std::iter::from_fn(|| room.pop_local())
        .find_map(|event| {
            if let LocalUpdate::Message(m) = event
                && let Message::Launch {
                    generation,
                    sequence,
                } = *m
            {
                Some((generation, sequence))
            } else {
                None
            }
        })
        .expect("missing host launch");
    wait(&mut room, &mut player, |_, _, p| p.baselines > 0);
    assert_eq!(player.monthly_power, Some(initial));
    wait(&mut room, &mut watcher, |_, _, p| p.baselines > 0);
    watcher
        .send_control(Control::ObserveCountry(Some("ENG".into())))
        .unwrap();
    wait(&mut room, &mut watcher, |_, _, p| p.baselines > 0);
    assert!(
        matches!(&watcher.target, Some(SeatSyncTarget::Observer {focus: Some(tag)}) if tag == "ENG")
    );

    room.local(Message::Control(Control::Pause(true))).unwrap();
    let QueryResponse::Advisors(rows) = query(&mut room, &mut player, 1, QueryRequest::Advisors)
    else {
        panic!("missing quote")
    };
    let own = rows.into_iter().next().unwrap();
    assert!(own.can_hire && own.country == "ENG");
    let denied_seq = player
        .send_command(Command::FabricateClaim {
            country: "ENG".into(),
            target: "FRA".into(),
            province: 4,
        })
        .unwrap();
    let update = wait(&mut room, &mut player, |_, _, p| !p.receipts.is_empty());
    let receipt = &update.receipts[0];
    assert_eq!((receipt.seat, receipt.sequence), (seat, denied_seq));
    assert!(!receipt.moved);
    assert!(matches!(
        &receipt.result,
        CommandResult::Rejected { code, detail } if code == "net.denied" && detail.is_empty()
    ));
    let hire_seq = player
        .send_command(Command::HireAdvisor {
            country: "ENG".into(),
            expected: own,
        })
        .unwrap();
    assert_eq!(hire_seq, denied_seq + 1);
    let QueryResponse::Advisors(rows) = query(&mut room, &mut player, 2, QueryRequest::Advisors)
    else {
        panic!("missing staff")
    };
    let active = rows.into_iter().next().unwrap();
    assert!(active.employed && active.monthly > Money::ZERO);
    let net = room.world().monthly_monarch_power("ENG").unwrap();
    assert_ne!(net, initial);
    room.local(Message::SubmitCommand(Proposal {
        generation,
        sequence: sequence + 1,
        seat: room.lobby.state.members[&HOST].seat.unwrap(),
        command: Command::AskForTributary {
            actor: "FRA".into(),
            target: "ENG".into(),
        },
    }))
    .unwrap();
    let [offer] = room.world().diplomacy().tributary_offers() else {
        panic!("expected one pending request")
    };
    let offer = offer.clone();
    assert_eq!(
        (offer.actor.as_str(), offer.target.as_str()),
        ("FRA", "ENG")
    );
    assert!(
        matches!(room.query_local(&QueryRequest::TributaryInbox), Some(QueryResponse::TributaryInbox(rows)) if rows.is_empty())
    );

    wait(&mut room, &mut player, |r, c, _| c.server_tick == r.tick());
    assert_eq!(player.monthly_power, Some(net));
    // 新连接从原始开局恢复，不能借用已雇人的旧影子。
    let token = player.token.take().unwrap();
    let last_event = player.last_event_seq;
    player.finish();
    let deadline = Instant::now() + Duration::from_secs(10);
    while room.lobby.state.members[&peer].status != Status::Lost {
        room.poll().unwrap();
        assert!(Instant::now() < deadline, "missing disconnect");
        thread::sleep(Duration::from_millis(1));
    }
    let mut guest = connect(&mut room, &world);
    guest.resume(token, last_event).unwrap();
    let synced = |r: &AuthorityRoom, c: &ShadowClient, status| {
        c.server_tick == r.tick()
            && c.state
                .as_ref()
                .is_some_and(|s| s.lobby.members[&peer].status == status)
    };
    let mut bases = 0;
    wait(&mut room, &mut guest, |r, c, p| {
        bases += p.baselines;
        bases > 0 && synced(r, c, Status::Connected)
    });
    assert_eq!(bases, 1);
    assert_eq!(guest.peer, Some(peer));
    let member = &guest.state.as_ref().unwrap().lobby.members[&peer];
    assert_eq!(member.seat, Some(seat));
    assert_eq!(member.country.as_deref(), Some("ENG"));
    assert!(guest.clock.paused && guest.date == Some(date));
    let target = SeatSyncTarget::Country("ENG".into());
    assert!(guest.target.as_ref() == Some(&target));
    let shadow = guest.shadow().unwrap();
    assert!(shadow.diplomacy().tributary_offers().is_empty());
    assert_eq!(
        shadow.execute_query(
            &target,
            &[],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::Advisors
        ),
        QueryResponse::Error(QueryError::NoCountry)
    );
    let authorized = |r: &mut AuthorityRoom, c: &mut ShadowClient, id| {
        assert_eq!(c.monthly_power, Some(net));
        assert_eq!(
            c.authoritative_budget.as_ref().unwrap().advisor_salaries,
            active.monthly
        );
        assert_eq!(
            query(r, c, id, QueryRequest::Advisors),
            QueryResponse::Advisors(vec![active.clone()])
        );
        assert!(matches!(query(r, c, id + 1, QueryRequest::TributaryInbox),
                QueryResponse::TributaryInbox(rows) if rows.len() == 1 && rows[0].offer == offer));
    };
    authorized(&mut room, &mut guest, 3);
    wait(&mut room, &mut watcher, |r, c, _| c.server_tick == r.tick());
    denied(&mut room, &mut watcher, 1);
    let dismiss = Command::DismissAdvisor {
        country: "ENG".into(),
        expected: active.clone(),
    };
    room.local(Message::Control(Control::TakeOver(peer)))
        .unwrap();
    wait(&mut room, &mut guest, |r, c, _| synced(r, c, Status::Ai));
    denied(&mut room, &mut guest, 5);
    assert!(guest.send_command(dismiss.clone()).is_err());
    room.local(Message::Control(Control::Return(peer))).unwrap();
    wait(&mut room, &mut guest, |r, c, _| {
        synced(r, c, Status::Connected)
    });
    authorized(&mut room, &mut guest, 7);

    let seq = guest.send_command(dismiss).unwrap();
    assert_eq!(seq, hire_seq + 1);
    let mut deltas = 0;
    let update = wait(&mut room, &mut guest, |_, _, p| {
        deltas += p.deltas;
        !p.receipts.is_empty()
    });
    let receipt = &update.receipts[0];
    assert_eq!((receipt.seat, receipt.sequence), (seat, seq));
    assert!(matches!(&receipt.result, CommandResult::Applied(_)));
    wait(&mut room, &mut guest, |r, c, p| {
        deltas += p.deltas;
        c.server_tick == r.tick()
    });
    assert!(deltas > 0);
    assert_eq!(room.world().monthly_monarch_power("ENG"), Some(initial));
    assert_eq!(guest.monthly_power, Some(initial));
    assert_eq!(
        guest
            .authoritative_budget
            .as_ref()
            .unwrap()
            .advisor_salaries,
        Money::ZERO
    );
    assert!(
        matches!(query(&mut room, &mut guest, 9, QueryRequest::Advisors),
            QueryResponse::Advisors(rows) if rows.len() == 1 && !rows[0].employed && rows[0].id != active.id)
    );
    assert_eq!(guest.date, Some(date));
}
