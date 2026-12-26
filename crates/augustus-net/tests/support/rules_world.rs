// SPDX-License-Identifier: GPL-3.0-only
use augustus_core::{World, lockstep::content_fingerprint};
use augustus_net::{
    lobby::Role,
    v4::{
        AuthorityRoom, ShadowClient, V4Link,
        client::Poll,
        wire::{Hello, RulesAccess, RulesManifest},
    },
};
use std::{
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

#[path = "rules_installation.rs"]
mod rules_installation;
pub use rules_installation::*;

pub fn link(room: &mut AuthorityRoom) -> V4Link {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    room.attach(V4Link::new(listener.accept().unwrap().0, true).unwrap());
    V4Link::new(client, false).unwrap()
}
pub fn wait<T>(room: &mut AuthorityRoom, mut check: impl FnMut(&AuthorityRoom) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        room.poll().unwrap();
        if let Some(value) = check(room) {
            return value;
        }
        assert!(Instant::now() < deadline, "room timed out");
        std::thread::yield_now();
    }
}
pub fn negotiate(room: &mut AuthorityRoom) -> (V4Link, RulesManifest) {
    let link = link(room);
    ShadowClient::request_rules(
        &link,
        RulesAccess::Join {
            password: Some("orchid".into()),
            role: Role::Human,
        },
    )
    .unwrap();
    let manifest = wait(room, |_| ShadowClient::poll_rules(&link).unwrap());
    (link, manifest)
}
pub fn poll(
    room: &mut AuthorityRoom,
    client: &mut ShadowClient,
    mut ready: impl FnMut(&Poll) -> bool,
) -> Poll {
    wait(room, |_| {
        let poll = client.poll().unwrap();
        assert!(
            !poll.disconnected && poll.rejected.is_empty(),
            "{:?}",
            poll.rejected
        );
        ready(&poll).then_some(poll)
    })
}
pub fn join(room: &mut AuthorityRoom, world: &World) -> ShadowClient {
    let (link, manifest) = negotiate(room);
    let rules = room.lobby.state.scenario.rules().unwrap();
    assert_eq!(manifest.rules, rules);
    let mut client = ShadowClient::with_rules(world.clone(), link, manifest, &rules).unwrap();
    client
        .hello(Hello {
            versions: Default::default(),
            nickname: "Juniper".into(),
            role: Role::Human,
            password: Some("orchid".into()),
            admin_password: None,
            content: content_fingerprint(world).unwrap(),
        })
        .unwrap();
    poll(room, &mut client, |p| p.room_changed);
    client.loaded(world.clone()).unwrap();
    poll(room, &mut client, |p| p.room_changed);
    client
}
