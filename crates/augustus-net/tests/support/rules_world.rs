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
    fs,
    net::{TcpListener, TcpStream},
    path::Path,
    time::{Duration, Instant},
};

pub const COURT: &str = "dlc/a/court.zip";
pub const COUNCIL: &str = "dlc/b/council.zip";
pub const SPECIAL: &str = "dlc/c/special.zip";

pub fn installation() -> tempfile::TempDir {
    fn copy(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let target = dst.join(entry.file_name());
            if entry.path().is_dir() {
                copy(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let root = tempfile::tempdir().unwrap();
    copy(
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        )),
        root.path(),
    );
    let write = |file: &str, text: &str| {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    for (id, name) in [
        (COURT, "Mandate of Heaven"),
        (COUNCIL, "Common Sense"),
        (SPECIAL, "Domination"),
        ("builtin_dlc/art.zip", "Portraits"),
    ] {
        write(
            &id.replace(".zip", ".dlc"),
            &format!(r#"name = "Expansion - {name}" archive = "{id}""#),
        );
        // Original empty ZIP. All gameplay gates are in the base declarations.
        write(id, "PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    }
    write(
        "dlc_load.json",
        r#"{"enabled_dlcs":["Common Sense","Mandate of Heaven"],"enabled_mods":[]}"#,
    );
    write(
        "history/countries/FRA - Fen.txt",
        "capital = 2 technology_group = belt government = monarchy add_government_reform = assembly",
    );
    write(
        "history/countries/ENG - Ember.txt",
        "capital = 5 technology_group = belt government = monarchy add_government_reform = court",
    );
    write(
        "history/diplomacy/celestial_empire.txt",
        "1444.1.1 = { celestial_emperor = ENG }",
    );
    write(
        "common/governments/order.txt",
        "monarchy = { basic_reform = throne reform_levels = { tier = { reforms = { court assembly } } } }",
    );
    write(
        "common/government_reforms/order.txt",
        r#"
        throne = { basic_reform = yes monarchy = yes }
        court = { has_meritocracy = yes }
        assembly = {
            conditional = { allow = { has_dlc = "Common Sense" NOT = { has_dlc = "Domination" } } has_parliament = yes }
            conditional = { allow = { has_dlc = "Domination" } has_parliament = yes custom_attributes = { english_parliament = yes } }
        }
    "#,
    );
    write(
        "common/defines/mandate.lua",
        "NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = 57",
    );
    write(
        "common/decrees/order.txt",
        "fund_new_centers_of_education_decree = { cost = 12 duration = 40 modifier = { technology_cost = -0.01 } }",
    );
    let map = fs::read_to_string(root.path().join("map/default.map")).unwrap();
    write(
        "map/default.map",
        &format!("{map}\ncontinent = \"continent.txt\""),
    );
    write("map/continent.txt", "island = { 1 2 3 4 5 6 }");
    write(
        "common/parliament_issues/island.txt",
        "roads = { category = 2 allow = {} }",
    );
    write(
        "common/static_modifiers/assembly.txt",
        "seat_in_parliament = { local_tax_modifier = 0.07 }",
    );
    write(
        "common/scripted_triggers/assembly.txt",
        "has_reached_seat_threshold = { current_size_of_parliament = 2 }",
    );
    root
}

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
