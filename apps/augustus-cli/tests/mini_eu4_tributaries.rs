// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Command, DevelopmentKind, DiplomaticAction, MonarchPowerKind, SAVE_SCHEMA_VERSION, SaveCodec,
    SaveEnvelope, SavedGame, Simulation,
    debug::{DebugCommand, DebugContext, execute_debug},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

fn opening(enabled: bool, date: &str) -> OpeningWorld {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    for (file, data) in [
        (
            "common/subject_types/special.txt",
            r#"
            gift = { can_send_tribute = yes }
            tributary_state = { copy_from = gift }
        "#,
        ),
        (
            "history/diplomacy/ties.txt",
            r#"
            dependency = { first = FRA second = ENG subject_type = tributary_state start_date = 1444.11.11 end_date = 1453.5.29 }
            dependency = { first = FRA second = ENG subject_type = tributary_state start_date = 1444.11.11 end_date = 1453.5.29 }
            vassal = { first = FRA second = ENG start_date = 1453.5.28 end_date = 1453.5.29 }
            dependency = { first = ENG second = FRA subject_type = gift start_date = 1444.1.1 }
            dependency = { first = FRA second = AAA subject_type = tributary_state start_date = 1444.1.1 }
            dependency = { first = ENG second = FRA subject_type = tributary_state start_date = 1453.5.29 }
        "#,
        ),
    ] {
        let path = overlay.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: if enabled {
            LayerKind::Dlc
        } else {
            LayerKind::Mod
        },
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(&ContentStack::from_layers(layers), Some(date), None, None)
        .unwrap()
        .0
}

#[test]
fn opening_tributaries_follow_history_without_ordinary_subject_rights() {
    let first = opening(true, "1444.11.11");
    let world = first.state();
    assert_eq!(world.direct_tributaries("FRA").collect::<Vec<_>>(), ["ENG"]);
    assert_eq!(world.diplomacy().tributary_overlord("ENG"), Some("FRA"));
    assert_eq!(world.tributary_development("ENG"), 0);
    assert!(world.diplomacy().subject("ENG").is_none());
    assert_eq!(world.diplomacy().used_relation_slots("FRA"), 0);
    assert_eq!(world.liberty_desire("ENG"), None);
    assert!(
        !world
            .quote_diplomatic_action(
                "FRA",
                "ENG",
                DiplomaticAction::StartAnnexation,
                first.start_date()
            )
            .allowed
    );
    let overlap = opening(true, "1453.5.28");
    let ties = overlap.state().diplomacy();
    assert_eq!(ties.tributary_overlord("ENG"), None);
    assert_eq!(ties.subject("ENG").unwrap().overlord, "FRA");
    assert_eq!(ties.used_relation_slots("FRA"), 1);
    let later = opening(true, "1453.5.29");
    assert_eq!(later.state().diplomacy().tributary_overlord("ENG"), None);
    assert_eq!(
        later.state().diplomacy().tributary_overlord("FRA"),
        Some("ENG")
    );
    assert_eq!(
        opening(false, "1444.11.11")
            .state()
            .diplomacy()
            .tributary_overlord("ENG"),
        None
    );
}

#[test]
fn tributary_development_tracks_ownership_and_extinction_across_saves() {
    let first = opening(true, "1444.11.11");
    let date = first.start_date();
    let mut sim = Simulation::new(date);
    let mut world = first.state().clone();
    let mut player = Some("FRA".into());
    let mut tainted = false;
    let mut debug = |world: &mut augustus_core::World, command| {
        let mut ctx =
            DebugContext::when_enabled(true, world, &mut sim, &mut player, &mut tainted).unwrap();
        execute_debug(&mut ctx, command).unwrap();
    };
    let reload = |world: &augustus_core::World| {
        let save = SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            content_root: "mini".into(),
            debug_tainted: true,
            opening_date: date,
            game: SavedGame::capture(world, &Simulation::new(date), "FRA"),
        };
        SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap())
            .unwrap()
            .game
            .restore(first.state())
            .unwrap()
            .world
    };
    assert_eq!(world.tributary_development("FRA"), 57);
    debug(
        &mut world,
        DebugCommand::AddPower {
            country: Some("ENG".into()),
            kind: MonarchPowerKind::Adm,
            amount: 200,
        },
    );
    world
        .execute(
            Command::DevelopProvince {
                country: "ENG".into(),
                province: 4,
                kind: DevelopmentKind::Tax,
            },
            date,
        )
        .unwrap();
    assert_eq!(world.tributary_development("FRA"), 58);
    let transfer = |province, tag: &str| DebugCommand::OwnProvince {
        province,
        country: Some(tag.into()),
        with_core: true,
    };
    debug(&mut world, transfer(5, "FRA"));
    world = reload(&world);
    assert_eq!(world.tributary_development("FRA"), 39);
    for province in [4, 6] {
        debug(&mut world, transfer(province, "FRA"));
    }
    assert_eq!(world.diplomacy().tributary_overlord("ENG"), None);
    debug(&mut world, transfer(4, "ENG"));
    assert_eq!(reload(&world).tributary_development("FRA"), 0);
    let mut other = first.state().clone();
    for province in 1..=3 {
        debug(&mut other, transfer(province, "ENG"));
    }
    assert_eq!(other.diplomacy().tributary_overlord("ENG"), None);
}
