// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Command, World, lockstep::content_fingerprint};
use augustus_eu4::world::OpeningWorld;
use augustus_net::{
    lobby::{Action, Capacity, Lobby, Role, Scenario, Source, Status},
    relay::{self, ConnectEndpoint, RelayHost, RelayServer},
    v4::{
        AuthorityRoom, ShadowClient, V4Link,
        client::Poll,
        wire::{CommandResult, Hello},
    },
};
use std::{
    net::TcpListener,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

fn wait(
    room: &mut AuthorityRoom,
    c: &mut ShadowClient,
    done: impl Fn(&AuthorityRoom, &ShadowClient, &Poll) -> bool,
) {
    let start = Instant::now();
    loop {
        room.poll().unwrap();
        let out = c.poll().unwrap();
        assert!(!out.disconnected && out.rejected.is_empty());
        if done(room, c, &out) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timed out at tick {}",
            room.tick()
        );
        thread::sleep(Duration::from_millis(2));
    }
}

fn connect(
    host: &RelayHost,
    ca: Option<&Path>,
    room: &mut AuthorityRoom,
    world: &World,
) -> ShadowClient {
    let endpoint = host
        .join_uri()
        .to_ascii_lowercase()
        .parse::<ConnectEndpoint>()
        .unwrap();
    let stream = endpoint.connect(ca).unwrap();
    let start = Instant::now();
    loop {
        if let Some(s) = host.try_accept().unwrap() {
            room.attach(V4Link::new(s, true).unwrap());
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(2));
    }
    ShadowClient::new(world.clone(), V4Link::new(stream, false).unwrap()).unwrap()
}

fn play(host: &RelayHost, ca: Option<&Path>) {
    let opening = OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let world = opening.state();
    let content = content_fingerprint(world).unwrap();
    let scenario = Scenario {
        source: Source::History,
        date: opening.start_date(),
        bookmark: None,
        ai: false,
        content_hint: String::new(),
        scenario_rev: 1,
        content: content.clone(),
        countries: vec!["FRA".into(), "ENG".into()],
    };
    let lobby = Lobby::new_dedicated(scenario, Capacity::default(), "Relay".into());
    let mut room = AuthorityRoom::new(lobby, world, None, Default::default()).unwrap();
    let mut join = |tag: &str| {
        let mut c = connect(host, ca, &mut room, world);
        c.hello(Hello {
            versions: Default::default(),
            nickname: tag.into(),
            role: Role::Human,
            password: None,
            admin_password: None,
            content: content.clone(),
        })
        .unwrap();
        wait(&mut room, &mut c, |_, c, _| c.state.is_some());
        for action in [
            Action::Loaded {
                scenario_rev: 1,
                content: content.clone(),
            },
            Action::SelectCountry(tag.into()),
            Action::Ready(true),
        ] {
            c.action(action).unwrap();
            wait(&mut room, &mut c, |_, _, p| p.room_changed);
        }
        c
    };
    let mut fra = join("FRA");
    let mut eng = join("ENG");
    room.start().unwrap();
    let tick = room.tick();
    for (c, tag) in [(&mut fra, "FRA"), (&mut eng, "ENG")] {
        wait(&mut room, c, |_, c, _| c.shadow().is_some());
        let seq = c
            .send_command(Command::SetArmyMaintenance {
                country: tag.into(),
                ratio_permille: 700,
            })
            .unwrap();
        wait(&mut room, c, |_, _, p| {
            p.receipts
                .iter()
                .any(|r| r.sequence == seq && matches!(r.result, CommandResult::Applied(_)))
        });
    }
    assert!(room.tick() > tick);
    let (peer, token, seq) = (eng.peer.unwrap(), eng.token.unwrap(), eng.last_event_seq);
    drop(eng);
    wait(&mut room, &mut fra, |r, _, _| {
        r.lobby.state.members[&peer].status == Status::Lost
    });
    room.set_clock(false, 5).unwrap();
    assert!(room.advance(Duration::from_secs(1)).unwrap());
    let mut back = connect(host, ca, &mut room, world);
    back.resume(token, seq).unwrap();
    wait(&mut room, &mut back, |r, c, _| {
        c.shadow().is_some() && c.server_tick == r.tick() && c.state.is_some()
    });
    assert_eq!(back.peer, Some(peer));
    assert_eq!(back.date, Some(room.simulation().clock().date()));
    assert_eq!(
        back.shadow()
            .unwrap()
            .country("ENG")
            .unwrap()
            .finances
            .army_maintenance_permille(),
        700
    );
    let seq = back
        .send_command(Command::SetArmyMaintenance {
            country: "ENG".into(),
            ratio_permille: 800,
        })
        .unwrap();
    wait(&mut room, &mut back, |_, _, p| {
        p.receipts
            .iter()
            .any(|r| r.sequence == seq && matches!(r.result, CommandResult::Applied(_)))
    });
}

#[test]
fn relay_plain_and_tls_roundtrip_multi_client_commands_and_resume() {
    for tls in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ca.pem");
        let config = tls.then(|| {
            let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
            std::fs::write(&path, cert.cert.pem()).unwrap();
            let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der());
            Arc::new(relay::server_config(vec![cert.cert.der().clone()], key.into()).unwrap())
        });
        let ca = tls.then_some(path.as_path());
        let listener = TcpListener::bind("localhost:0").unwrap();
        let url = format!(
            "relay{}://localhost:{}",
            if tls { "s" } else { "" },
            listener.local_addr().unwrap().port()
        );
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let server =
            thread::spawn(move || RelayServer::new(Default::default(), config).run(listener, flag));
        let host = RelayHost::register(url.parse().unwrap(), ca).unwrap();
        assert_eq!(host.code().len(), 6);
        let wrong = if host.code() == "AAAAAA" {
            "BBBBBB"
        } else {
            "AAAAAA"
        };
        assert!(
            format!("{url}/{wrong}")
                .parse::<ConnectEndpoint>()
                .unwrap()
                .connect(ca)
                .is_err()
        );
        play(&host, ca);
        drop(host);
        stop.store(true, Ordering::Relaxed);
        server.join().unwrap().unwrap();
    }
}
