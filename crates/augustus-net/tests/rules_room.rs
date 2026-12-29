// SPDX-License-Identifier: GPL-3.0-only
#[path = "support/rules_world.rs"]
mod rules_world;
use augustus_core::{
    Command, ParliamentBlock,
    lockstep::{Proposal, content_fingerprint},
    query::{QueryRequest, QueryResponse},
};
use augustus_eu4::assets::{
    dlc::{RulesSelection, assemble_rules},
    mods::discover_mods,
};
use augustus_net::{
    lobby::{Action, HOST, Lobby, Role, RoomRules, Scenario, Source, Status},
    v4::{
        AuthorityRoom, ShadowClient,
        room::{LocalUpdate, RoomOptions},
        wire::{Frame, Hello, Message, RulesAccess, Versions},
    },
};
use rules_world::*;

#[test]
fn listen_rules_reload_and_rejoin() {
    let dir = installation();
    let game = dir.path();
    let load = |ids: &[&str]| {
        let rules = assemble_rules(
            game,
            &discover_mods(game, None),
            RulesSelection {
                dlcs: ids.iter().map(|s| s.to_string()).collect(),
                mods: vec![],
                scripts: true,
            },
        )
        .unwrap();
        let world = rules.opening(None, None, None).unwrap();
        let mut scenario = Scenario {
            source: Source::History,
            date: world.start_date(),
            bookmark: None,
            ai: false,
            content_hint: String::new(),
            scenario_rev: 1,
            content: content_fingerprint(world.state()).unwrap(),
            countries: vec!["FRA".into(), "ENG".into()],
        };
        scenario
            .set_rules(&RoomRules {
                dlcs: rules.selection.dlcs,
                ..Default::default()
            })
            .unwrap();
        (scenario, world)
    };
    let (base, opening) = load(&[]);
    let lobby = Lobby::new(base, Default::default(), "Host".into(), "Island".into()).unwrap();
    let mut room = AuthorityRoom::new(
        lobby,
        opening.state(),
        None,
        RoomOptions {
            password: Some("orchid".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let date = opening.start_date();
    assert_eq!(room.world().celestial_emperor(), None);
    assert!(
        room.world()
            .ordinary_parliament_status("FRA", date, None)
            .is_err()
    );
    assert!(
        !room
            .world()
            .script_catalog()
            .enabled_dlcs
            .contains("Portraits")
    );
    let host = |room: &mut AuthorityRoom, action| {
        room.local(Message::LobbyAction {
            rev: room.lobby.state.rev,
            action,
        })
    };
    host(&mut room, Action::SelectCountry("FRA".into())).unwrap();
    host(&mut room, Action::Ready(true)).unwrap();
    let before = serde_json::to_value(&room.lobby.state).unwrap();
    let (candidate, selected) = load(&[COUNCIL, COURT, COURT]);
    assert_eq!(candidate.rules().unwrap().dlcs, [COURT, COUNCIL]);
    assert_eq!(
        serde_json::to_value(&room.lobby.state).unwrap(),
        before,
        "preview must not apply"
    );
    assert!(
        room.install_scenario(candidate.clone(), opening.state(), None)
            .is_err()
    );
    assert_eq!(serde_json::to_value(&room.lobby.state).unwrap(), before);
    let (pending, old) = negotiate(&mut room);
    let old_rev = room.lobby.state.rev;
    room.install_scenario(candidate.clone(), selected.state(), None)
        .unwrap();
    pending.send(Message::RulesReady(old)).unwrap();
    let rejected = wait(&mut room, |_| pending.poll().unwrap());
    assert!(
        matches!(rejected,Frame::Control(m) if matches!(*m,Message::Reject(ref r) if r.code=="stale_scenario"))
    );
    let member = &room.lobby.state.members[&HOST];
    assert!(!member.ready && member.country.as_deref() == Some("FRA"));
    assert!(
        room.local(Message::LobbyAction {
            rev: old_rev,
            action: Action::Ready(true)
        })
        .is_err()
    );
    assert!(
        room.install_scenario(candidate, selected.state(), None)
            .is_err()
    );
    assert_eq!(room.lobby.state.scenario.scenario_rev, 2);
    assert_eq!(room.world().celestial_emperor(), Some("ENG"));
    assert!(
        room.world()
            .ordinary_parliament_status("ENG", date, None)
            .is_err()
    );
    let mut client = join(&mut room, selected.state());
    for action in [Action::SelectCountry("ENG".into()), Action::Ready(true)] {
        client.action(action).unwrap();
        poll(&mut room, &mut client, |p| p.room_changed);
    }
    room.start().unwrap();
    poll(&mut room, &mut client, |p| p.baselines == 1);
    let Some(QueryResponse::ParliamentSeatQuote(quote)) =
        room.query_local(&QueryRequest::ParliamentSeatQuote { province: 1 })
    else {
        panic!("no seat quote")
    };
    let generation = std::iter::from_fn(|| room.pop_local())
        .find_map(|event| match event {
            LocalUpdate::Message(m) => match *m {
                Message::Launch { generation, .. } => Some(generation),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    room.local(Message::SubmitCommand(Proposal {
        generation,
        seat: 1,
        sequence: 1,
        command: Command::AssignParliamentSeat {
            country: "FRA".into(),
            province: 1,
            expected: quote.expected.unwrap(),
        },
    }))
    .unwrap();
    assert!(
        matches!(room.query_local(&QueryRequest::Parliament), Some(QueryResponse::Parliament(v)) if v.seats.contains(&1))
    );
    client
        .send_query(1, serde_json::to_vec(&QueryRequest::Celestial).unwrap())
        .unwrap();
    let reply = poll(&mut room, &mut client, |p| !p.query_replies.is_empty());
    let QueryResponse::Celestial(view) =
        serde_json::from_slice(&reply.query_replies[0].payload).unwrap()
    else {
        panic!("missing emperor")
    };
    let expected = view.private.unwrap().decrees["fund_new_centers_of_education_decree"]
        .clone()
        .unwrap();
    client
        .send_command(Command::EnactCelestialDecree {
            country: "ENG".into(),
            expected,
        })
        .unwrap();
    poll(&mut room, &mut client, |p| !p.receipts.is_empty());
    assert!(room.world().active_celestial_decree().is_some());
    let (special, other) = load(&[COUNCIL, SPECIAL]);
    assert_eq!(
        other.state().ordinary_parliament_status("FRA", date, None),
        Err(ParliamentBlock::UnsupportedSpecial)
    );
    assert_eq!(
        room.install_scenario(special, other.state(), None)
            .unwrap_err()
            .to_string(),
        "already_started"
    );

    let (peer, token, seq) = (
        client.peer.unwrap(),
        client.token.unwrap(),
        client.last_event_seq,
    );
    client.finish();
    wait(&mut room, |r| {
        (r.lobby.state.members[&peer].status == Status::Lost).then_some(())
    });
    let rejected = link(&mut room);
    ShadowClient::request_rules(&rejected, RulesAccess::Resume([0; 32])).unwrap();
    assert!(
        wait(&mut room, |_| ShadowClient::poll_rules(&rejected).err())
            .to_string()
            .contains("invalid_token")
    );
    assert!(room.lobby.state.members[&peer].status == Status::Lost);
    let resume = link(&mut room);
    ShadowClient::request_rules(&resume, RulesAccess::Resume(token)).unwrap();
    let required = wait(&mut room, |_| ShadowClient::poll_rules(&resume).unwrap());
    let mut back = ShadowClient::with_rules(
        selected.state().clone(),
        resume,
        required,
        &room.lobby.state.scenario.rules().unwrap(),
    )
    .unwrap();
    back.resume(token, seq).unwrap();
    poll(&mut room, &mut back, |p| p.baselines == 1);
    assert_eq!(back.peer, Some(peer));

    // A second outage can reuse the immutable opening, including the prior lobby reload.
    let token = back.token.unwrap();
    let seq = back.last_event_seq;
    let opening = back.into_opening();
    wait(&mut room, |r| {
        (r.lobby.state.members[&peer].status == Status::Lost).then_some(())
    });
    let resume = link(&mut room);
    ShadowClient::request_rules(&resume, RulesAccess::Resume(token)).unwrap();
    let required = wait(&mut room, |_| ShadowClient::poll_rules(&resume).unwrap());
    let mut warm = opening
        .connect(
            resume,
            required,
            &room.lobby.state.scenario.rules().unwrap(),
        )
        .unwrap();
    assert!(warm.shadow().is_none());
    assert!(warm.peer.is_none());
    assert_eq!(warm.server_tick, 0);
    warm.resume(token, seq).unwrap();
    poll(&mut room, &mut warm, |p| p.baselines == 1);
    assert_eq!(warm.peer, Some(peer));
    assert_eq!(warm.server_tick, room.tick());
    assert!(warm.shadow().is_some());
}

#[test]
fn admission_rejects_wrong_version_password_and_layer_order() {
    let dir = installation();
    let assembled = assemble_rules(
        dir.path(),
        &Default::default(),
        RulesSelection {
            dlcs: vec![COURT.into(), COUNCIL.into()],
            mods: vec![],
            scripts: true,
        },
    )
    .unwrap();
    let opening = assembled.opening(None, None, None).unwrap();
    let mut scenario = Scenario {
        source: Source::History,
        date: opening.start_date(),
        bookmark: None,
        ai: false,
        content_hint: String::new(),
        scenario_rev: 1,
        content: content_fingerprint(opening.state()).unwrap(),
        countries: vec!["ENG".into()],
    };
    scenario
        .set_rules(&RoomRules {
            dlcs: assembled.selection.dlcs,
            ..Default::default()
        })
        .unwrap();
    let lobby = Lobby::new_dedicated(scenario, Default::default(), "Island".into());
    let mut room = AuthorityRoom::new(
        lobby,
        opening.state(),
        None,
        RoomOptions {
            password: Some("orchid".into()),
            ..Default::default()
        },
    )
    .unwrap();
    // Both standalone rule sets and either stale component must be rejected.
    for (reason, previous) in [
        ("version_mismatch", Some((31, 30))),
        ("version_mismatch", Some((32, 31))),
        ("version_mismatch", Some((32, 32))),
        ("version_mismatch", Some((33, 31))),
        ("version_mismatch", Some((33, 32))),
        ("version_mismatch", Some((33, 33))),
        ("version_mismatch", Some((34, 32))),
        ("version_mismatch", Some((34, 33))),
        ("version_mismatch", Some((34, 34))),
        ("version_mismatch", Some((35, 33))),
        ("version_mismatch", Some((35, 34))),
        ("version_mismatch", Some((35, 35))),
        ("version_mismatch", Some((35, 36))),
        ("version_mismatch", Some((36, 34))),
        ("version_mismatch", Some((36, 35))),
        ("version_mismatch", Some((36, 36))),
        ("version_mismatch", Some((37, 34))),
        ("version_mismatch", Some((37, 35))),
        ("version_mismatch", Some((37, 36))),
        ("version_mismatch", Some((37, 37))),
        ("version_mismatch", Some((38, 36))),
        ("version_mismatch", Some((38, 37))),
        ("version_mismatch", Some((37, 38))),
        ("version_mismatch", Some((38, 38))),
        ("version_mismatch", Some((39, 36))),
        ("version_mismatch", Some((39, 37))),
        ("version_mismatch", Some((39, 38))),
        ("version_mismatch", Some((40, 39))),
        ("version_mismatch", Some((41, 40))),
        ("version_mismatch", Some((42, 41))),
        ("version_mismatch", Some((37, 42))),
        ("version_mismatch", Some((38, 42))),
        ("version_mismatch", Some((39, 42))),
        ("version_mismatch", Some((40, 42))),
        ("version_mismatch", Some((41, 42))),
        ("version_mismatch", Some((42, 42))),
        ("version_mismatch", Some((43, 36))),
        ("version_mismatch", Some((43, 37))),
        ("version_mismatch", Some((43, 38))),
        ("version_mismatch", Some((43, 39))),
        ("version_mismatch", Some((43, 40))),
        ("version_mismatch", Some((43, 41))),
        ("version_mismatch", Some((37, 39))),
        ("version_mismatch", Some((40, 36))),
        ("version_mismatch", Some((39, 39))),
        ("version_mismatch", Some((40, 38))),
        ("version_mismatch", Some((42, 39))),
        ("version_mismatch", Some((42, 40))),
        ("version_mismatch", Some((40, 41))),
        ("version_mismatch", Some((41, 41))),
        ("invalid_password", None),
        ("layer_order_mismatch", None),
        ("scripts_mismatch", None),
        ("content_mismatch", None),
    ] {
        let link = link(&mut room);
        let mut versions = serde_json::to_value(Versions::default()).unwrap();
        if let Some((protocol, rules)) = previous {
            versions["protocol"] = protocol.into();
            versions["rules"] = rules.into();
        }
        let password = (reason != "invalid_password").then(|| "orchid".to_owned());
        link.send(Message::RulesRequest {
            versions: serde_json::from_value(versions).unwrap(),
            access: RulesAccess::Join {
                password,
                role: Role::Human,
            },
        })
        .unwrap();
        if matches!(
            reason,
            "layer_order_mismatch" | "scripts_mismatch" | "content_mismatch"
        ) {
            let mut manifest = wait(&mut room, |_| ShadowClient::poll_rules(&link).unwrap());
            assert_eq!(manifest.rules.dlcs, [COURT, COUNCIL]);
            match reason {
                "layer_order_mismatch" => manifest.rules.dlcs.reverse(),
                "scripts_mismatch" => manifest.rules.scripts = false,
                _ => {}
            }
            link.send(Message::RulesReady(manifest)).unwrap();
            if reason == "content_mismatch" {
                link.send(Message::Hello(Hello {
                    versions: Default::default(),
                    nickname: "Drift".into(),
                    role: Role::Human,
                    password: Some("orchid".into()),
                    admin_password: None,
                    content: Default::default(),
                }))
                .unwrap();
            }
        }
        let error = wait(&mut room, |_| ShadowClient::poll_rules(&link).err());
        assert!(error.to_string().contains(reason), "{error}");
        assert!(room.lobby.state.members.is_empty());
    }
    let client = join(&mut room, opening.state());
    assert!(room.lobby.state.members[&client.peer.unwrap()].loaded);
}

#[test]
#[ignore = "requires EU4_GAME_DIR with installed expansion archives"]
fn real_release_administration_rules_room_and_clean_save() {
    use augustus_core::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let installed = augustus_eu4::assets::dlc::rule_packs(&root).unwrap();
    let dlcs: Vec<_> = installed
        .iter()
        .filter(|p| {
            p.installed
                && ["dlc039_", "dlc066_", "dlc084_", "dlc090_"]
                    .iter()
                    .any(|prefix| p.id.contains(prefix))
        })
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(dlcs.len(), 4, "{dlcs:?}");
    for explicit in [false, true] {
        let assembled = assemble_rules(
            &root,
            &discover_mods(&root, None),
            RulesSelection {
                dlcs: if explicit { dlcs.clone() } else { vec![] },
                ..Default::default()
            },
        )
        .unwrap();
        let opening = assembled.opening(Some("1444.11.11"), None, None).unwrap();
        let w = opening.state();
        let treaties = &w.diplomacy_rules().covert;
        for goal in augustus_core::espionage::CovertWarGoal::ALL {
            let rule = &treaties.goals[goal.reason()];
            assert_eq!(rule.name, goal.war_goal());
            assert!(
                goal.attacker_terms()
                    .iter()
                    .all(|key| rule.options.contains(*key))
            );
        }
        let date = opening.start_date();
        let mut scenario = Scenario {
            source: Source::History,
            date,
            bookmark: None,
            ai: false,
            content_hint: String::new(),
            scenario_rev: 1,
            content: content_fingerprint(w).unwrap(),
            countries: ["MNG", "TUR", "ENG", "FRA"].map(str::to_owned).into(),
        };
        scenario
            .set_rules(&RoomRules {
                dlcs: assembled.selection.dlcs.clone(),
                ..Default::default()
            })
            .unwrap();
        let room = |s, save| {
            AuthorityRoom::new(
                Lobby::new(s, Default::default(), "Host".into(), "Release".into()).unwrap(),
                w,
                save,
                RoomOptions::default(),
            )
            .unwrap()
        };
        let mut host = room(scenario.clone(), None);
        let seat = if explicit { "MNG" } else { "TUR" };
        for action in [Action::SelectCountry(seat.into()), Action::Ready(true)] {
            host.local(Message::LobbyAction {
                rev: host.lobby.state.rev,
                action,
            })
            .unwrap();
        }
        host.start().unwrap();
        assert!(matches!(
            host.query_local(&QueryRequest::Administration {
                province: None,
                area: None
            }),
            Some(QueryResponse::Administration(_))
        ));
        for tag in ["MNG", "TUR", "ENG", "FRA"] {
            let assessment = w.administration_assessment(tag).unwrap();
            assert!(assessment.used > augustus_core::Money::ZERO, "{tag}");
            eprintln!(
                "explicit={explicit} {tag} used={} limit={}",
                assessment.used, assessment.limit
            );
        }
        if explicit {
            assert_eq!(w.celestial_emperor(), Some("MNG"));
            assert_eq!(
                w.government_flag_at("ENG", "has_parliament", date),
                Some(true)
            );
            assert_eq!(w.ordinary_parliament_status("ENG", date, None), Ok(()));
        }
        let envelope = SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            content_root: String::new(),
            opening_date: date,
            debug_tainted: false,
            rules_selection: w.rules_selection().clone(),
            game: SavedGame::capture(w, &Simulation::new(date), seat),
        };
        let bytes = SaveCodec::encode_json(&envelope).unwrap();
        let decoded = SaveCodec::decode_current_json(&bytes).unwrap();
        scenario.source = Source::CleanSave;
        let resumed = room(scenario, Some(decoded));
        assert_eq!(resumed.world().rules_selection(), w.rules_selection());
        assert_eq!(resumed.world().celestial_emperor(), w.celestial_emperor());
        assert_eq!(
            resumed.world().capture_trade_companies(),
            w.capture_trade_companies()
        );
        assert_eq!(resumed.world().capture_traditions(), w.capture_traditions());
    }
}

#[test]
fn m7d_formation_updates_remote_seat_before_baseline_and_rejoin() {
    use augustus_core::sync::SeatSyncTarget;
    let dir = installation();
    let root = dir.path();
    std::fs::write(
        root.join("common/country_tags/99_formation.txt"),
        "GBR = \"countries/Ember.txt\"",
    )
    .unwrap();
    std::fs::write(
        root.join("history/countries/GBR - Union.txt"),
        "primary_culture = english",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("decisions")).unwrap();
    std::fs::write(root.join("decisions/union.txt"),"country_decisions = { union_decision = { potential = { tag = ENG } allow = { always = yes } effect = { change_tag = GBR } } }").unwrap();
    let opening = augustus_eu4::world::OpeningWorld::load(root).unwrap();
    let world = opening.state();
    let scenario = Scenario {
        source: Source::History,
        date: opening.start_date(),
        bookmark: None,
        ai: false,
        content_hint: String::new(),
        scenario_rev: 1,
        content: content_fingerprint(world).unwrap(),
        countries: vec!["FRA".into(), "ENG".into()],
    };
    let lobby = Lobby::new(scenario, Default::default(), "Host".into(), "Island".into()).unwrap();
    let mut room = AuthorityRoom::new(
        lobby,
        world,
        None,
        RoomOptions {
            password: Some("orchid".into()),
            ..Default::default()
        },
    )
    .unwrap();
    for action in [Action::SelectCountry("FRA".into()), Action::Ready(true)] {
        room.local(Message::LobbyAction {
            rev: room.lobby.state.rev,
            action,
        })
        .unwrap();
    }
    let mut client = join(&mut room, world);
    for action in [Action::SelectCountry("ENG".into()), Action::Ready(true)] {
        client.action(action).unwrap();
        poll(&mut room, &mut client, |p| p.room_changed);
    }
    room.start().unwrap();
    poll(&mut room, &mut client, |p| p.baselines == 1);
    let peer = client.peer.unwrap();
    let seat = room.lobby.state.members[&peer].seat;
    client
        .send_command(Command::EnactDecision {
            country: "ENG".into(),
            decision_id: "union_decision".into(),
        })
        .unwrap();
    poll(&mut room, &mut client, |p| p.baselines == 1);
    let target = Some(SeatSyncTarget::Country("GBR".into()));
    assert_eq!(client.target, target);
    let member = &client.state.as_ref().unwrap().lobby.members[&peer];
    assert_eq!(member.seat, seat);
    assert_eq!(member.country.as_deref(), Some("GBR"));
    assert!(room.world().was_tag("GBR", "ENG"));
    let current = room.world().country_instance("GBR");
    assert_eq!(client.shadow().unwrap().country_instance("GBR"), current);
    let (token, seq) = (client.token.unwrap(), client.last_event_seq);
    client.finish();
    wait(&mut room, |r| {
        (r.lobby.state.members[&peer].status == Status::Lost).then_some(())
    });
    let resume = link(&mut room);
    ShadowClient::request_rules(&resume, RulesAccess::Resume(token)).unwrap();
    let required = wait(&mut room, |_| ShadowClient::poll_rules(&resume).unwrap());
    let mut back = ShadowClient::with_rules(
        world.clone(),
        resume,
        required,
        &room.lobby.state.scenario.rules().unwrap(),
    )
    .unwrap();
    back.resume(token, seq).unwrap();
    poll(&mut room, &mut back, |p| p.baselines == 1);
    assert_eq!(back.peer, Some(peer));
    assert_eq!(back.target, target);
    assert_eq!(back.shadow().unwrap().country_instance("GBR"), current);
    assert_eq!(room.lobby.state.members[&peer].seat, seat);
}
