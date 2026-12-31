// SPDX-License-Identifier: GPL-3.0-only

use super::{rules_world::*, *};
use augustus_net::{
    lobby::{Action, Lobby},
    v4::room::RoomOptions,
};
use clap::Parser;
#[derive(Parser)]
struct Args {
    #[command(flatten)]
    content: Content,
}

#[test]
fn rules_listing_ignores_missing_archives_and_room_capacity() {
    let dir = installation();
    fs::remove_file(dir.path().join(SPECIAL)).unwrap();
    let args = Args::try_parse_from([
        "server",
        "--game-dir",
        dir.path().to_str().unwrap(),
        "--list-rules-dlc",
    ])
    .unwrap();
    let mut output = Vec::new();
    args.content.list(&mut output).unwrap();
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains(COURT) && output.contains("Mandate of Heaven"));
    assert!(!output.contains(SPECIAL));
    let list = |capacity: &str| {
        let cli = crate::Cli::try_parse_from([
            "server",
            "serve",
            "--game-dir",
            dir.path().to_str().unwrap(),
            "--list-rules-dlc",
            "--max-humans",
            capacity,
        ])
        .unwrap();
        let crate::Mode::Serve(opts) = cli.command else {
            unreachable!()
        };
        crate::serve::run(*opts)
    };
    list("2").unwrap();
    list("0").unwrap();
}

#[test]
fn rules_descriptor_matches_script_gate_after_path_normalization() {
    let dir = installation();
    fs::write(
        dir.path().join("dlc/a/court.dlc"),
        r#"name = "Expansion - Mandate of Heaven" archive = "./dlc//a/./court.zip""#,
    )
    .unwrap();
    let args = Args::try_parse_from([
        "server",
        "--game-dir",
        dir.path().to_str().unwrap(),
        "--rules-dlc",
        COURT,
    ])
    .unwrap();
    let opening = args.content.mount().unwrap().initial(false).unwrap();
    assert_eq!(opening.scenario.rules().unwrap().dlcs, [COURT]);
    assert_eq!(opening.world.celestial_emperor(), Some("ENG"));
}

#[test]
fn dedicated_rules_cli_playset_save_and_missing_archives() {
    let dir = installation();
    let root = dir.path();
    let parse = |args: &[&str]| {
        Args::try_parse_from(
            ["server", "--game-dir", root.to_str().unwrap()]
                .into_iter()
                .chain(args.iter().copied()),
        )
    };
    let mount = |args: &[&str]| parse(args).unwrap().content.mount();
    assert!(parse(&["--rules-dlc", COURT, "--no-scripts"]).is_err());
    assert!(parse(&["--rules-dlc", COURT, "--rules-dlc-from-playset"]).is_err());
    assert!(mount(&[]).is_err());
    assert!(
        mount(&["--pure-files"])
            .unwrap()
            .rules
            .selection
            .dlcs
            .is_empty()
    );
    let base = mount(&["--playset"]).unwrap().initial(false).unwrap();
    assert!(base.scenario.rules().unwrap().dlcs.is_empty());
    assert!(base.world.celestial_emperor().is_none());
    let imported = mount(&["--rules-dlc-from-playset"])
        .unwrap()
        .initial(false)
        .unwrap();
    assert_eq!(imported.scenario.rules().unwrap().dlcs, [COURT, COUNCIL]);
    let disabled = mount(&["--no-scripts"]).unwrap().initial(false).unwrap();
    assert!(!disabled.scenario.rules().unwrap().scripts);
    fs::create_dir_all(root.join("mod/blank")).unwrap();
    fs::write(
        root.join("mod/clear.mod"),
        r#"name="Reset" path="mod/blank" replace_path="common/government_reforms""#,
    )
    .unwrap();
    let replaced = mount(&["--rules-dlc", COUNCIL, "--mods", "mod/clear.mod"])
        .unwrap()
        .initial(false)
        .unwrap();
    assert!(
        replaced
            .world
            .ordinary_parliament_status("FRA", replaced.scenario.date, None)
            .is_err()
    );
    assert_eq!(replaced.scenario.rules().unwrap().mods, ["mod/clear.mod"]);
    let assets = mount(&[
        "--rules-dlc",
        COUNCIL,
        "--rules-dlc",
        COURT,
        "--rules-dlc",
        COURT,
    ])
    .unwrap();
    let opening = assets.initial(false).unwrap();
    assert_eq!(
        opening.scenario.rules().unwrap(),
        imported.scenario.rules().unwrap()
    );
    let lobby = Lobby::new_dedicated(opening.scenario, Default::default(), "Dedicated".into());
    let mut room = AuthorityRoom::new(
        lobby,
        &opening.world,
        None,
        RoomOptions {
            password: Some("orchid".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let mut client = join(&mut room, &imported.world);
    for action in [Action::SelectCountry("ENG".into()), Action::Ready(true)] {
        client.action(action).unwrap();
        poll(&mut room, &mut client, |p| p.room_changed);
    }
    room.start().unwrap();
    poll(&mut room, &mut client, |p| p.baselines == 1);
    assert_eq!(room.world().celestial_emperor(), Some("ENG"));
    assert!(
        room.world()
            .ordinary_parliament_status("FRA", room.simulation().clock().date(), None)
            .is_ok()
    );
    let save = root.join("match.json");
    assets.write(&room, &save).unwrap();
    let current = fs::read(&save).unwrap();
    let mut header: serde_json::Value = serde_json::from_slice(&current).unwrap();
    assert_eq!(header["schema_version"], SAVE_SCHEMA_VERSION);
    for version in [SAVE_SCHEMA_VERSION - 1, SAVE_SCHEMA_VERSION + 1] {
        let incompatible = root.join("incompatible.json");
        header["schema_version"] = version.into();
        let bytes = serde_json::to_vec(&header).unwrap();
        fs::write(&incompatible, &bytes).unwrap();
        assert!(mount(&["--save", incompatible.to_str().unwrap()]).is_err());
        assert_eq!(fs::read(incompatible).unwrap(), bytes);
    }
    assert_eq!(fs::read(&save).unwrap(), current);
    let path = save.to_str().unwrap();
    let restored = mount(&["--save", path]).unwrap().initial(false).unwrap();
    assert_eq!(
        restored.scenario.rules().unwrap(),
        room.lobby.state.scenario.rules().unwrap()
    );
    assert!(
        mount(&["--save", path, "--rules-dlc", COURT])
            .unwrap()
            .initial(false)
            .is_err()
    );
    assert!(mount(&["--rules-dlc", "missing"]).is_err());
    fs::write(root.join(COURT), b"broken").unwrap();
    assert!(
        mount(&["--rules-dlc", COURT])
            .err()
            .unwrap()
            .to_string()
            .contains("damaged DLC")
    );
    fs::remove_file(root.join(COURT)).unwrap();
    assert!(
        mount(&["--save", path])
            .err()
            .unwrap()
            .to_string()
            .contains("missing DLC")
    );
    assert!(mount(&["--rules-dlc", COUNCIL]).is_ok());
}
