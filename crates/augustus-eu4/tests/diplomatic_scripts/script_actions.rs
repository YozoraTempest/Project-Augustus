// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Command, EventSink, MissionStatus, script::Evaluator};
use augustus_eu4::{
    assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    },
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn mod_mission_migrates_the_reward_and_queue_only_on_success() {
    let overlay = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "common/country_tags/union.txt",
            r#"LUM = "countries/Lumen.txt""#,
        ),
        ("common/countries/Lumen.txt", "color = { 190 140 30 }"),
        (
            "events/union.txt",
            "country_event = { id = union.1 is_triggered_only = yes hidden = yes immediate = { set_country_flag = welcomed } }",
        ),
        (
            "missions/union.txt",
            r#"
            union_series = {
                slot = 1
                found_union = {
                    trigger = { always = yes }
                    effect = {
                        add_treasury = -5
                        set_country_flag = committed
                        random = { chance = 50 set_country_flag = lucky }
                        country_event = { id = union.1 days = 2 }
                        change_tag = LUM
                        if = { limit = { NOT = { has_country_flag = charter_signed } } release = ROOT }
                    }
                }
            }"#,
        ),
    ] {
        let file = overlay.path().join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, source).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "union".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let (opening, _) = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap();
    let date = opening.start_date();
    let mut w = opening.into_world();
    let claim = Command::CompleteMission {
        country: "FRA".into(),
        mission_id: "found_union".into(),
    };
    let before = serde_json::to_value(w.script_state()).unwrap();
    let balance = w.country("FRA").unwrap().finances.treasury();
    let instance = w.country_instance("FRA");
    let mut sink = EventSink::for_commit();
    assert!(matches!(
        w.country_mission_tree("FRA", date)[0].status,
        MissionStatus::Locked(_)
    ));
    assert!(
        w.execute_with_events(claim.clone(), date, Some(&mut sink))
            .is_err()
    );
    assert_eq!(sink.drain().count(), 0);
    assert_eq!(w.country_instance("FRA"), instance);
    assert!(!w.was_tag("LUM", "FRA"));
    assert!(!w.missions().contains("FRA", "found_union"));
    assert_eq!(w.country("FRA").unwrap().finances.treasury(), balance);
    assert_eq!(serde_json::to_value(w.script_state()).unwrap(), before);

    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "ratify_charter".into(),
        },
        date,
    )
    .unwrap();
    assert_eq!(
        w.country_mission_tree("FRA", date)[0].status,
        MissionStatus::Available
    );
    w.execute(claim, date).unwrap();
    assert!(w.was_tag("LUM", "FRA"));
    assert!(w.missions().contains("LUM", "found_union"));
    assert!(w.script_state().country_flags["LUM"].contains("committed"));
    assert_eq!(w.script_state().scheduled_events.len(), 1);
    assert_eq!(w.script_state().scheduled_events[0].target_country, "LUM");
    assert_eq!(
        w.country_mission_tree("LUM", date)[0].status,
        MissionStatus::Completed
    );
}

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5 Base1375Free)"]
fn real_decision_and_mission_lists_match_independent_commands() {
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mounted = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let opening = mounted.opening(None, None, None).unwrap();
    let date = opening.start_date();
    let w = opening.state();
    let before = serde_json::to_value(w.script_state()).unwrap();
    for tag in ["FRA", "ENG", "TUR"] {
        let eval = Evaluator::new(w, date, None);
        let start = std::time::Instant::now();
        let decisions: Vec<_> = w
            .script_catalog()
            .decisions
            .values()
            .filter_map(|d| {
                let (visible, available) = eval.decision_status(tag, d);
                visible.then_some((&d.id, available))
            })
            .collect();
        let missions = eval.mission_tree(tag);
        eprintln!(
            "{tag}: {} decisions, {} missions, {:?}",
            decisions.len(),
            missions.len(),
            start.elapsed()
        );
        assert!(!decisions.is_empty() && !missions.is_empty());
        for (id, available) in decisions {
            assert_eq!(
                w.clone()
                    .execute(
                        Command::EnactDecision {
                            country: tag.into(),
                            decision_id: id.clone()
                        },
                        date
                    )
                    .is_ok(),
                available,
                "{tag} {id}"
            );
        }
        for node in missions {
            assert_eq!(
                w.clone()
                    .execute(
                        Command::CompleteMission {
                            country: tag.into(),
                            mission_id: node.mission_id.into()
                        },
                        date
                    )
                    .is_ok(),
                node.status == MissionStatus::Available,
                "{tag} {}",
                node.mission_id
            );
        }
    }
    assert_eq!(serde_json::to_value(w.script_state()).unwrap(), before);
}
