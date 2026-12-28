// SPDX-License-Identifier: GPL-3.0-only

use super::{rules_installation::*, *};
use augustus_eu4::content::{ContentLayer, LayerKind, MountSource, ZipLayer};
use std::fs;

#[test]
fn listen_rules_prejoin_retries_without_reserving_a_seat() {
    let host = installation();
    let guest = installation();
    let mod_id = "mod/island.mod";
    let install_mod = |game: &Path| {
        let root = game.join("mod/island");
        fs::create_dir_all(root.join("localisation")).unwrap();
        fs::create_dir_all(root.join("common/bookmarks")).unwrap();
        fs::write(game.join(mod_id), r#"name="Island" path="mod/island""#).unwrap();
        fs::write(
            root.join("localisation/mini_l_english.yml"),
            "l_english:\n FRA:0 \"Island League\"\n ISLAND:0 \"Island Charter\"\n",
        )
        .unwrap();
        fs::write(
            root.join("common/bookmarks/mini.txt"),
            "bookmark = { name = ISLAND date = 1444.11.11 default = yes country = FRA }",
        )
        .unwrap();
    };
    let art_dlcs = |game: &Path| {
        vec![ContentLayer {
            id: COUNCIL.into(),
            kind: LayerKind::Dlc,
            source: MountSource::Zip(Arc::new(ZipLayer::open(game.join(COUNCIL)).unwrap())),
            replace_paths: vec![],
        }]
    };
    let check_preview = |preview: &RoomPreview| {
        let view = &preview.view;
        assert_eq!(preview.world.display_name("FRA"), "Island League");
        let text = view.ui_text.load(&view.stack).unwrap();
        assert_eq!(text.raw("FRA"), Some("Island League"));
        let catalog = augustus_eu4::assets::load_bookmarks(&view.stack).unwrap();
        assert_eq!(catalog.default_bookmark().unwrap().name, "ISLAND");
        assert_eq!(&catalog, preview.world.bookmark_catalog());
        assert!(view.art_stack.layers().iter().any(|l| l.id == COUNCIL));
        assert!(view.stack.layers().iter().all(|l| l.id != COUNCIL));
    };
    install_mod(host.path());
    fs::remove_file(guest.path().join(COURT)).unwrap();
    let (actions, inputs) = mpsc::channel();
    let config = Config {
        art_dlcs: art_dlcs(host.path()),
        inputs,
        interactive: true,
        name: "Island".into(),
        game: host.path().into(),
        profile: None,
        cache: host.path().join("cache"),
        endpoint: ConnectEndpoint::Direct {
            host: "127.0.0.1".into(),
            port: 0,
        },
        tls_ca: None,
        host: true,
        nick: "Host".into(),
        admin_password: String::new(),
        password: Some("orchid".into()),
        country: String::new(),
        seats: vec![],
        spectator: false,
        save: String::new(),
        rules: RoomRules {
            dlcs: vec![COURT.into()],
            mods: vec![mod_id.into()],
            scripts: true,
        },
        bookmark: String::new(),
        manual: false,
    };
    let initial = OpeningWorld::load(guest.path()).unwrap();
    assert_eq!(initial.display_name("FRA"), "Fen Republic");
    let preview = prepare(&config, &config.rules, initial.start_date()).unwrap();
    check_preview(&preview);
    let later = GameDate::new(1453, 5, 29).unwrap();
    let dated =
        prepare_history(&config, &config.rules, later, &preview.world, &preview.view).unwrap();
    assert_eq!(dated.world.start_date(), later);
    assert_eq!(dated.view.id, preview.view.id);
    check_preview(&dated);
    let mut server = Server::new(&config, &preview, None).unwrap();
    let initial_admission = server.state().admitted_dlcs;
    let listener = server.listener.as_ref().unwrap();
    let guest_config = Config {
        art_dlcs: art_dlcs(guest.path()),
        game: guest.path().into(),
        cache: guest.path().join("cache"),
        endpoint: ConnectEndpoint::Direct {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
        },
        host: false,
        nick: "Guest".into(),
        rules: RoomRules::default(),
        ..config
    };
    let client = Runtime::room(guest_config, initial).unwrap();
    let mut wait = |loaded: bool| {
        let mut received_preview = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok((socket, _)) = listener.accept() {
                server.room.attach(V4Link::new(socket, true).unwrap());
            }
            server.room.poll().unwrap();
            if let Some(batch) = client.poll() {
                if let Some(candidate) = batch.notices.preview {
                    assert!(loaded);
                    check_preview(&candidate);
                    received_preview = true;
                }
                for event in batch.notices.events {
                    assert_ne!(event["terminal"], true, "{event}");
                    if event["code"] == "rules_retry" {
                        assert!(!loaded && batch.notices.room.is_none());
                        assert_eq!(server.room.lobby.state.members.len(), 1);
                        return event;
                    }
                }
                if let Some(room) = batch.notices.room {
                    assert!(loaded);
                    if room["members"][room["peer"].to_string()]["loaded"] == true {
                        assert!(received_preview);
                        return room;
                    }
                }
            }
            assert!(Instant::now() < deadline, "waiting for loaded={loaded}");
            thread::yield_now();
        }
    };
    let missing_dlc = wait(false);
    assert_eq!(missing_dlc["rules"]["dlcs"], json!([COURT]));
    assert!(missing_dlc["message"].as_str().unwrap().contains(COURT));
    fs::copy(host.path().join(COURT), guest.path().join(COURT)).unwrap();
    actions.send((0, Input::RetryRules)).unwrap();
    let missing_mod = wait(false);
    assert_eq!(missing_mod["rules"]["mods"], json!([mod_id]));
    assert!(missing_mod["message"].as_str().unwrap().contains(mod_id));
    install_mod(guest.path());
    actions.send((0, Input::RetryRules)).unwrap();
    let loaded = wait(true);
    assert_eq!(loaded["admitted_dlcs"], json!([COURT]));
    assert_eq!(initial_admission, [COURT]);
    assert_eq!(server.room.lobby.state.members.len(), 2);
}
