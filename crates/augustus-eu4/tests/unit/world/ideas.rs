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

#[test]
fn active_ideas_use_live_mod_groups_without_reassigning_opening_ideas() {
    use augustus_core::{
        FaithChangeOrigin, SavedGame, Simulation,
        debug::{DebugCommand, DebugContext, execute_debug},
        script::{Evaluator, ScopeContext, TriBool, TriggerExpr},
    };
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt religion = dawn",
        ),
        (
            "events/group.txt",
            "namespace = groups
          country_event = { id = groups.1 is_triggered_only = yes
            option = { name = groups.1.a if = { limit = { tag = FRA } swap_free_idea_group = yes } }
          }",
        ),
        (
            "common/religions/groups.txt",
            "sky = { dawn = { icon = 1 } } sea = { tide = { icon = 2 } }",
        ),
        (
            "common/ideas/groups.txt",
            "
           celestial = { free = yes trigger = { tag = ENG religion_group = sky } }
           other = { free = yes trigger = { tag = ENG NOT = { religion_group = sky } } }
           known = { free = yes trigger = { religion_group = ROOT } }
           fallback = { free = yes trigger = { NOT = { has_country_flag = retired } } }",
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
        id: "mod:groups".into(),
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
    let content = opening.state();
    let date = opening.start_date();
    let sim = Simulation::new(date);
    let mut w = content.clone();
    for (faith, expected, id) in [
        (None, TriBool::Unknown, "fallback"),
        (Some("tide"), TriBool::False, "other"),
        (Some("dawn"), TriBool::True, "celestial"),
    ] {
        let before = w.effective_national_ideas("ENG").unwrap().id.clone();
        if let Some(faith) = faith {
            w.change_state_religion("ENG", faith, date, FaithChangeOrigin::Script, None)
                .unwrap();
        }
        w = SavedGame::capture(&w, &sim, "ENG")
            .restore(content)
            .unwrap()
            .world;
        assert_eq!(w.effective_national_ideas("ENG").unwrap().id, before);
        assert_eq!(
            Evaluator::new(&w, date, None).eval_tri(
                &ScopeContext::country("ENG"),
                &TriggerExpr::ReligionGroup("sky".into())
            ),
            expected
        );
        w.swap_free_idea_group("ENG");
        assert_eq!(w.effective_national_ideas("ENG").unwrap().id, id);
    }
    // An existing faith without a loaded definition remains unknown. If no
    // declaration matches, the opening assignment cannot override a choice.
    let mut missing = w
        .clone()
        .with_religion_rules(Default::default())
        .with_initial_country_flags(BTreeMap::from([(
            "ENG".into(),
            BTreeSet::from(["retired".into()]),
        )]));
    assert_eq!(
        Evaluator::new(&missing, date, None).eval_tri(
            &ScopeContext::country("ENG"),
            &TriggerExpr::ReligionGroup("sky".into())
        ),
        TriBool::Unknown
    );
    missing.swap_free_idea_group("ENG");
    assert_eq!(
        missing.effective_national_ideas("ENG").unwrap().id,
        "celestial"
    );
    let preview = opening
        .country_card_at("FRA", "1444.11.11")
        .unwrap()
        .unwrap();
    assert_eq!(preview.country.religion.as_deref(), Some("dawn"));
    assert_eq!(preview.idea_group, Some("fallback"));
    assert_eq!(opening.national_idea_group("FRA"), preview.idea_group);
    assert_eq!(w.effective_national_ideas("FRA").unwrap().id, "fallback");
    assert!(
        w.country_identity("FRA")
            .and_then(|c| c.definition_id.as_ref())
            .is_none()
    );
    let mut sim = sim;
    execute_debug(
        &mut DebugContext {
            world: &mut w,
            simulation: &mut sim,
            player: &mut Some("ENG".into()),
            debug_tainted: &mut false,
        },
        DebugCommand::Event {
            event_id: "groups.1".into(),
            target: Some("FRA".into()),
        },
    )
    .unwrap();
    sim.advance_days(&mut w, 1, Some("ENG"));
    assert_eq!(w.effective_national_ideas("FRA").unwrap().id, "known");
}

#[test]
fn reselecting_mod_religion_activates_only_its_policy_slot_issues() {
    use augustus_core::{FaithChangeOrigin, PolicyBlock, PolicyParams};
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/country_tags/charters.txt",
            r#"XYZ = "countries/Ember.txt""#,
        ),
        (
            "history/countries/XYZ - Charter.txt",
            "technology_group = belt",
        ),
        (
            "common/religions/charters.txt",
            "sky = { dawn = { icon = 1 } }",
        ),
        (
            "common/ideas/00_charters.txt",
            "dormant = {
                free = yes
                trigger = { tag = XYZ religion_group = sky }
                start = { free_policy = 0.125 }
            }
            initial = { free = yes trigger = { tag = ENG } }",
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
        id: "mod:charters".into(),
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
    let day = opening.start_date();
    let mut catalog = opening.state().script_catalog().clone();
    catalog.policy_rules.params = PolicyParams {
        possible_per_kind: Some(3),
        free_per_kind: Some(1),
        alternative_free: Some(1),
        total_limit: Some(5),
        monthly_cost: Some(1),
        minimum_years: Some(10),
    };
    let mut world = opening.state().clone().with_script_catalog(catalog);
    assert!(
        !world
            .idea_rules()
            .national
            .values()
            .any(|p| p.id == "dormant")
    );
    world
        .change_state_religion("ENG", "dawn", day, FaithChangeOrigin::Script, None)
        .unwrap();
    world.change_tag_atomic("ENG", "XYZ", day).unwrap();
    assert_eq!(world.effective_national_ideas("XYZ").unwrap().id, "initial");
    assert!(world.policy_capacity("XYZ").is_ok());
    let other = world.policy_capacity("FRA").unwrap();
    world.swap_free_idea_group("XYZ");
    assert_eq!(world.effective_national_ideas("XYZ").unwrap().id, "dormant");
    assert_eq!(
        world.policy_capacity("XYZ"),
        Err(PolicyBlock::InvalidParameter)
    );
    assert_eq!(world.policy_capacity("FRA").unwrap(), other);
}
