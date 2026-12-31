// SPDX-License-Identifier: GPL-3.0-only

use augustus_cli::content_args::ContentArgs;
use augustus_core::{
    EventSink, Simulation,
    campaign::CampaignOptions,
    lockstep::{Checkpoint, Control, Host},
};
use std::{fs, path::Path};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mini_eu4");

fn round_trip(root: &Path, with_mods: bool) {
    let dir = tempfile::tempdir().unwrap();
    let mut args = ContentArgs::default();
    if with_mods {
        for name in ["first", "second"] {
            let path = dir.path().join(name);
            fs::create_dir_all(path.join("common/static_modifiers")).unwrap();
            fs::write(
                path.join("common/static_modifiers")
                    .join(format!("{name}.txt")),
                "difficulty_hard_ai = { global_tax_income = 24 }",
            )
            .unwrap();
            let descriptor = dir.path().join(format!("{name}.mod"));
            fs::write(
                &descriptor,
                format!(
                    "name = \"{name}\"\npath = \"{}\"\n",
                    path.display().to_string().replace('\\', "/")
                ),
            )
            .unwrap();
            args.mods.push(descriptor);
        }
    }
    let rules = args.rules(root, false, None).unwrap();
    let opening = rules.opening(Some("1444.11.30"), None, None).unwrap();
    let content = opening.state();
    let selection = content.rules_selection();
    assert_eq!(selection.mods.len(), args.mods.len());
    if root != Path::new(ROOT) {
        assert!(!selection.dlcs.is_empty())
    }
    eprintln!(
        "opening DLC {} Mods {}",
        selection.dlcs.len(),
        selection.mods.len()
    );
    let mut w = content.clone();
    w.configure_campaign(CampaignOptions::parse("hard", "random", Some(19)).unwrap())
        .unwrap();
    let mut sim = Simulation::new(opening.start_date());
    let mut host = Host::new(&mut w, 1, Default::default(), true, 4).unwrap();
    let json = serde_json::to_vec(&host.checkpoint(&w, &sim).unwrap()).unwrap();
    let checkpoint = serde_json::from_slice::<Checkpoint>(&json).unwrap();
    if root == Path::new(ROOT) {
        let mut missing: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert!(missing["game"].get("rules_selection").is_none());
        assert_eq!(
            missing["schema_version"],
            augustus_core::SAVE_SCHEMA_VERSION
        );
        for version in [
            augustus_core::SAVE_SCHEMA_VERSION - 1,
            augustus_core::SAVE_SCHEMA_VERSION + 1,
        ] {
            let mut wrong = missing.clone();
            wrong["schema_version"] = version.into();
            assert!(
                serde_json::from_value::<Checkpoint>(wrong)
                    .unwrap()
                    .restore(content, 4)
                    .is_err()
            );
        }
        for path in [
            "/schema_version",
            "/game/campaign",
            "/game/campaign/control",
            "/game/naval",
            "/game/revolutionary_guard",
        ] {
            let mut invalid = missing.clone();
            let (parent, key) = path.rsplit_once('/').unwrap();
            invalid
                .pointer_mut(parent)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(key);
            assert!(
                serde_json::from_value::<Checkpoint>(invalid).is_err(),
                "{path}"
            );
        }
        for path in ["/game", "/game/naval"] {
            let mut invalid = missing.clone();
            invalid.pointer_mut(path).unwrap()["unknown_account"] = serde_json::json!([1]);
            assert!(
                serde_json::from_value::<Checkpoint>(invalid).is_err(),
                "{path}"
            );
        }
        missing.as_object_mut().unwrap().remove("rules_selection");
        assert!(serde_json::from_value::<Checkpoint>(missing).is_err());
        let mut old: serde_json::Value = serde_json::from_slice(&json).unwrap();
        old["protocol"] = serde_json::json!(augustus_core::lockstep::PROTOCOL_VERSION - 1);
        assert!(
            serde_json::from_value::<Checkpoint>(old)
                .unwrap()
                .restore(content, 4)
                .is_err()
        );
        let mut bad_seat: serde_json::Value = serde_json::from_slice(&json).unwrap();
        bad_seat["frame"]["ai_enabled"] = serde_json::json!(false);
        assert!(
            serde_json::from_value::<Checkpoint>(bad_seat)
                .unwrap()
                .restore(content, 4)
                .is_err()
        );
    }
    let mismatch = |selection: augustus_core::RulesSelection| {
        let mut other = content.clone();
        other.set_rules_selection(selection);
        assert!(matches!(
            checkpoint.clone().restore(&other, 4),
            Err(augustus_core::lockstep::FrameError::Save(
                augustus_core::SaveError::IncompatibleContent
            ))
        ));
    };
    let mut different = selection.clone();
    different.dlcs.push("extra".into());
    mismatch(different);
    if selection.dlcs.len() > 1 {
        let mut reordered = selection.clone();
        reordered.dlcs.reverse();
        mismatch(reordered);
    } else {
        let mut no_scripts = selection.clone();
        no_scripts.scripts = false;
        mismatch(no_scripts);
    }
    if with_mods {
        let mut reordered = selection.clone();
        reordered.mods.reverse();
        mismatch(reordered);
    }
    let (mut replica, mut clock, mut receiver) = checkpoint.restore(content, 4).unwrap();
    assert_eq!(replica.campaign_options(), w.campaign_options());
    let mut events = EventSink::new(100);
    let (frame, _) = host
        .seal(
            &mut w,
            &mut sim,
            vec![Control::Pause(false)],
            true,
            &mut events,
        )
        .unwrap();
    receiver.insert(frame).unwrap();
    receiver
        .apply_next(&mut replica, &mut clock, &mut events)
        .unwrap()
        .unwrap();
    assert_eq!(clock.clock().date().to_string(), "1444.12.1");
    let capture = |w: &augustus_core::World, s: &Simulation| {
        serde_json::to_vec(&augustus_core::SavedGame::capture_observing(w, s)).unwrap()
    };
    assert!(capture(&w, &sim) == capture(&replica, &clock));
}
#[test]
fn observer_checkpoint_default_and_mod_order() {
    round_trip(Path::new(ROOT), false);
    round_trip(Path::new(ROOT), true)
}
#[test]
#[ignore = "requires EU4 1.37.5 and built-in DLC"]
fn observer_checkpoint_installed_dlc_and_mods() {
    round_trip(Path::new(&std::env::var("EU4_GAME_DIR").unwrap()), true)
}
