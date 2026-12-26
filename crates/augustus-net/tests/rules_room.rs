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
    for reason in [
        "version_mismatch",
        "invalid_password",
        "layer_order_mismatch",
        "scripts_mismatch",
        "content_mismatch",
    ] {
        let link = link(&mut room);
        let mut versions = serde_json::to_value(Versions::default()).unwrap();
        if reason == "version_mismatch" {
            versions["protocol"] = 0.into();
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
