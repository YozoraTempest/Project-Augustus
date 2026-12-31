// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{Money, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation};
use augustus_eu4::{
    ScriptDiagnostic,
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn country_history_enacts_only_due_decisions_without_click_requirements() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, script) in [
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt
             decision = peat_charter
             1444.11.13 = { decision = later_charter }
             1444.11.12 = {
                 decision = peat_charter
                 decision = water_charter
                 decision = water_charter
                 decision = broken_charter
                 decision = missing_charter
             }
             1444.11.9 = { decision = temporary_charter }",
        ),
        (
            "decisions/charters.txt",
            "country_decisions = {
                peat_charter = {
                    potential = { always = no }
                    allow = { always = no }
                    effect = {
                        set_country_flag = peat_approved
                        add_corruption = 2
                        add_country_modifier = { name = peat_levy duration = -1 }
                    }
                }
                water_charter = {
                    potential = { always = no }
                    effect = {
                        if = {
                            limit = { has_country_flag = peat_approved }
                            add_corruption = 3
                            2 = { add_base_tax = 4 }
                        }
                    }
                }
                broken_charter = {
                    effect = {
                        2 = { add_base_tax = 20 }
                        add_corruption = 20
                        set_country_flag = broken_write
                        add_country_modifier = { name = peat_levy duration = 4294967295 }
                    }
                }
                later_charter = { effect = { add_corruption = 10 } }
                temporary_charter = {
                    effect = { add_country_modifier = { name = temporary_levy duration = 2 } }
                }
            }",
        ),
        (
            "common/event_modifiers/charters.txt",
            "peat_levy = { global_tax_modifier = 0.05 }
             temporary_levy = { global_tax_modifier = 0.1 }",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, script).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "history-enactments".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    let open = |date| {
        OpeningWorld::load_requested(&stack, Some(date), None, None)
            .unwrap()
            .0
    };

    let before = open("1444.11.11");
    let world = before.state();
    assert_eq!(world.corruption("FRA"), Some(Money::from(2)));
    let modifiers = &world.script_state().country_modifiers["FRA"];
    assert_eq!(modifiers.len(), 1);
    assert_eq!(modifiers[0].id, "peat_levy");
    assert!(world.script_state().enacted_decisions["FRA"].contains("temporary_charter"));
    assert!(!world.script_state().enacted_decisions["FRA"].contains("water_charter"));

    let opening = open("1444.11.12");
    let early = before
        .country_card_at("FRA", "1444.11.11")
        .unwrap()
        .unwrap();
    let due = before
        .country_card_at("FRA", "1444.11.12")
        .unwrap()
        .unwrap();
    assert_eq!(
        due.summary.development.unwrap(),
        early.summary.development.unwrap() + 4
    );
    assert_eq!(early.summary, before.country_summary("FRA").unwrap());
    assert_eq!(due.summary, opening.country_summary("FRA").unwrap());
    let world = opening.state();
    assert_eq!(world.corruption("FRA"), Some(Money::from(5)));
    let script = world.script_state();
    assert!(script.enacted_decisions["FRA"].contains("water_charter"));
    for absent in ["broken_charter", "missing_charter", "later_charter"] {
        assert!(!script.enacted_decisions["FRA"].contains(absent));
    }
    assert!(!script.country_flags["FRA"].contains("broken_write"));
    for (decision, error) in [
        ("broken_charter", "script.invalid_date"),
        ("missing_charter", "script.unknown_decision"),
    ] {
        assert!(opening.script_diagnostics().iter().any(|entry| {
            matches!(entry, ScriptDiagnostic::File { path, message }
                if path.ends_with("FRA - Fen.txt") && message.contains(decision) && message.contains(error))
        }));
    }

    let date = opening.start_date();
    let bytes = SaveCodec::encode_json(&SaveEnvelope {
        rules_selection: world.rules_selection().clone(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "eu4".into(),
        debug_tainted: false,
        opening_date: date,
        game: SavedGame::capture(world, &Simulation::new(date), "FRA"),
    })
    .unwrap();
    let mut restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(world)
        .unwrap()
        .world;
    assert_eq!(
        restored.script_state().enacted_decisions["FRA"],
        script.enacted_decisions["FRA"]
    );
    assert!(
        restored
            .replay_opening_decisions(date, [(None, "FRA", "peat_charter")])
            .is_empty()
    );
    assert_eq!(restored.corruption("FRA"), Some(Money::from(5)));
}

#[test]
fn opening_decision_opinions_expire_before_day_zero_restore() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt
            1444.11.11 = { decision = send_envoy }
            1564.8.15 = { decision = renew_envoy }",
        ),
        (
            "common/opinion_modifiers/envoy.txt",
            "envoy_visit = { opinion = 75 years = 20 }",
        ),
        (
            "decisions/envoy.txt",
            "country_decisions = {
            send_envoy = { effect = { add_opinion = { who = ENG modifier = envoy_visit } } }
            renew_envoy = { effect = { add_opinion = { who = ENG modifier = envoy_visit } } }
        }",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "history-opinion".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    for (day, expected) in [
        ("1444.11.11", 1),
        ("1584.8.14", 1),
        ("1584.8.15", 0),
        ("1618.5.23", 0),
    ] {
        let (opening, _) = OpeningWorld::load_requested(&stack, Some(day), None, None).unwrap();
        let world = opening.state();
        let game = SavedGame::capture_observing(world, &Simulation::new(opening.start_date()));
        let restored = game.restore_with_observer(world).unwrap();
        for state in [world, &restored.world] {
            assert_eq!(
                state.diplomacy().opinion_modifiers("FRA", "ENG").len(),
                expected,
                "{day}"
            );
        }
    }
}
