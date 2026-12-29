// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::content::{ContentLayer, ContentStack, LayerKind, MountSource};
use crate::world::OpeningWorld;
use std::fs;

#[test]
fn preview_and_opening_follow_the_same_dated_idea_override() {
    let root = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/ideas/01.txt",
            "charter = { free = yes start = { free_policy = 0.5 } }
                 fallback = { free = yes }",
        ),
        (
            "common/ideas/02.txt",
            "charter = { free = yes trigger = { has_country_flag = signed } }",
        ),
        (
            "history/countries/ENG.txt",
            "1500.1.1 = { set_country_flag = signed }",
        ),
    ] {
        let file = root.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let stack = ContentStack::single_base(root.path());
    let content = ContentRoot::from_stack(&stack);
    let defines =
        crate::Defines::parse_base_and_patches((Path::new("defines.lua"), b""), &[]).unwrap();
    let ideas = catalog(&content, &defines).unwrap();
    let files = crate::world::history::country_files(&content).unwrap();
    let cultures = BTreeMap::new();
    for (day, expected) in [("1499.12.31", "fallback"), ("1500.1.1", "charter")] {
        let mut countries = BTreeMap::from([("ENG".to_owned(), Country::new("ENG"))]);
        let history = crate::world::history::apply_countries(
            &files,
            jomini::common::Date::parse(day).unwrap(),
            &mut countries,
            &BTreeSet::new(),
            &script::Macros::default(),
            &mut Vec::new(),
        )
        .unwrap();
        let preview = ideas
            .national(&countries["ENG"], &history, &cultures)
            .unwrap();
        let (assigned, rules, issues, _) = ideas.assign(&countries, &history, &cultures);
        assert_eq!(preview.id, expected);
        assert_eq!(assigned.get(expected), Some(preview));
        assert_eq!(rules.national["ENG"].id, expected);
        assert!(issues.is_empty());
    }
}

#[test]
fn bad_slot_source_values_track_selectable_packs_without_blocking_unrelated_countries() {
    let overlay = tempfile::tempdir().unwrap();
    let file = overlay.path().join("common/ideas/00_bad_slots.txt");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(
        &file,
        r#"bad_group = {
    category = ADM
    bonus = { }
    bad_group_idea = {
        possible_adm_policy = 0.5
    }
}
dormant_charters = {
    start = { free_dip_policy = 0.125 }
    trigger = { tag = XYZ }
    free = yes
}
ENG_bad_ideas = {
    start = {
        free_policy = 0.5
    }
    bonus = {
        possible_policy = yes
    }
    bad_note = {
        free_mil_policy = -1.5
    }
    trigger = {
        tag = ENG
    }
    free = yes
}
"#,
    )
    .unwrap();
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:bad-policy-slots".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let opening = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0;
    let world = opening.state();
    let mut catalog = world.script_catalog().clone();
    catalog.policy_rules.params = augustus_core::PolicyParams {
        possible_per_kind: Some(3),
        free_per_kind: Some(1),
        alternative_free: Some(1),
        total_limit: Some(5),
        monthly_cost: Some(1),
        minimum_years: Some(10),
    };
    let world = world.clone().with_script_catalog(catalog);
    assert_eq!(
        world.policy_capacity("ENG"),
        Err(augustus_core::PolicyBlock::InvalidParameter)
    );
    assert!(world.policy_capacity("FRA").is_ok());
    let issues = &world.script_catalog().policy_rules.slot_value_issues;
    assert_eq!(issues.len(), 5, "{issues:?}");
    assert!(issues.iter().any(|issue| issue.source
        == PolicySlotSourceRef::NationalTraditions {
            pack: "dormant_charters".into()
        }
        && issue.key == augustus_core::ModifierKey::FreeDipPolicy));
    assert!(
        !world
            .idea_rules()
            .national
            .values()
            .any(|p| p.id == "dormant_charters")
    );
    assert!(issues.iter().any(|issue| {
        issue.source
            == PolicySlotSourceRef::NationalTraditions {
                pack: "ENG_bad_ideas".into(),
            }
            && issue.key == augustus_core::ModifierKey::FreePolicy
            && issue.script_key == "free_policy"
            && issue.raw == "0.5"
            && issue.detail == "non_integer_policy_slot"
    }));
    assert!(issues.iter().any(|issue| {
        issue.source
            == PolicySlotSourceRef::NationalAmbition {
                pack: "ENG_bad_ideas".into(),
            }
            && issue.key == augustus_core::ModifierKey::PossiblePolicy
            && issue.raw == "yes"
    }));
    assert!(issues.iter().any(|issue| {
        issue.source
            == PolicySlotSourceRef::NationalIdea {
                pack: "ENG_bad_ideas".into(),
                idea: "bad_note".into(),
            }
            && issue.key == augustus_core::ModifierKey::FreeMilPolicy
            && issue.raw == "-1.5"
    }));
    assert!(issues.iter().any(|issue| {
        issue.source
            == PolicySlotSourceRef::Idea {
                group: "bad_group".into(),
                idea: "bad_group_idea".into(),
            }
            && issue.key == augustus_core::ModifierKey::PossibleAdmPolicy
            && issue.raw == "0.5"
    }));
    assert!(
        world
            .idea_rules()
            .national
            .get("ENG")
            .is_some_and(|national| national.id == "ENG_bad_ideas")
    );
    assert!(opening.script_diagnostics().iter().any(|diagnostic| {
        matches!(
            diagnostic,
            crate::ScriptDiagnostic::InvalidValue { key, value, .. }
                if key == "free_policy" && value == "0.5"
        )
    }));
}
