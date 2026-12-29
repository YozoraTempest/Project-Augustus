// SPDX-License-Identifier: GPL-3.0-only

use crate::content::{ContentLayer, ContentStack, LayerKind, MountSource};
use crate::world::OpeningWorld;
use augustus_core::PolicySlotSourceRef;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

#[test]
fn preview_and_opening_follow_the_same_dated_idea_override() {
    use augustus_core::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation};
    use serde_json::json;
    let low = tempfile::tempdir().unwrap();
    let high = tempfile::tempdir().unwrap();
    for (root, path, text) in [
        (
            &low,
            "common/ideas/01.txt",
            "shadow = { free = yes trigger = { tag = ENG } }",
        ),
        (
            &high,
            "common/ideas/01.txt",
            "shadow = { free = yes trigger = { always = no } }",
        ),
        (
            &low,
            "common/ideas/80.txt",
            "charter = { free = yes trigger = { tag = ENG } start = { free_policy = 0.5 } }
            fallback = { free = yes }",
        ),
        (
            &high,
            "common/ideas/02.txt",
            "charter = { free = yes trigger = { is_year = 1500 signed_for = { NATION = ENG } } }",
        ),
        (
            &high,
            "common/ideas/99.txt",
            "missing = { free = yes trigger = { NOT = { culture_group = tundra } } }
            guild = { free = yes trigger = { tag = ENG technology_group = belt } }",
        ),
        (
            &high,
            "common/scripted_triggers/charter.txt",
            "signed_for = { ROOT = { tag = $NATION$ has_country_flag = signed } }",
        ),
        (
            &high,
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt 1500.1.1 = { set_country_flag = signed }",
        ),
    ] {
        let file = root.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    for (name, root) in [("low", &low), ("high", &high)] {
        layers.push(ContentLayer {
            id: name.into(),
            kind: LayerKind::Mod,
            source: MountSource::Directory(root.path().into()),
            replace_paths: vec![],
        });
    }
    let stack = ContentStack::from_layers(layers);
    let load = |day| {
        OpeningWorld::load_requested(&stack, Some(day), None, None)
            .unwrap()
            .0
    };
    let first = load("1444.11.11");
    for (day, expected) in [("1499.12.31", "guild"), ("1500.1.1", "charter")] {
        let opening = load(day);
        assert_eq!(
            first
                .country_card_at("ENG", day)
                .unwrap()
                .unwrap()
                .idea_group,
            Some(expected)
        );
        assert_eq!(opening.national_idea_group("ENG"), Some(expected));
        assert_eq!(opening.national_idea_group("FRA"), Some("fallback"));
        let content = opening.state();
        assert!(
            content
                .script_catalog()
                .policy_rules
                .slot_value_issues
                .is_empty()
        );
        let sim = Simulation::new(opening.start_date());
        let capture = |world| SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            rules_selection: content.rules_selection().clone(),
            module_id: "eu4".into(),
            content_root: "mini".into(),
            opening_date: opening.start_date(),
            debug_tainted: false,
            game: SavedGame::capture(world, &sim, "ENG"),
        };
        let mut legacy = json!(capture(content));
        legacy["schema_version"] = json!(25);
        let bytes = serde_json::to_vec(&legacy).unwrap();
        assert!(SaveCodec::decode_current_json(&bytes).is_err());
        let decoded = SaveCodec::decode_json(&bytes).unwrap();
        assert!(SaveCodec::encode_json(&decoded).is_err());
        let mut world = decoded.game.restore(content).unwrap().world;
        // The old path order used the lower layer's 80.txt after 02.txt.
        assert_eq!(world.effective_national_ideas("ENG").unwrap().id, "charter");
        let current = SaveCodec::encode_json(&capture(&world)).unwrap();
        world = SaveCodec::decode_current_json(&current)
            .unwrap()
            .game
            .restore(content)
            .unwrap()
            .world;
        assert_eq!(world.effective_national_ideas("ENG").unwrap().id, "charter");
        world.swap_free_idea_group("ENG");
        assert_eq!(world.effective_national_ideas("ENG").unwrap().id, expected);
    }
}

#[test]
fn dated_colony_and_legacy_absence_survive_idea_directory_replacement() {
    use augustus_core::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation};
    use serde_json::json;
    let original = tempfile::tempdir().unwrap();
    let overlay = tempfile::tempdir().unwrap();
    for (root, file, body) in [
        (&original, "common/ideas/base.txt", "old = { free = yes }"),
        (
            &overlay,
            "common/ideas/coast.txt",
            "harbour = { free = yes trigger = { is_colonial_nation = yes } }
             compact = { free = yes trigger = { tag = ENG dynasty = Glade } }",
        ),
        (
            &overlay,
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt
             1460.1.1 = { monarch = { name = Reed dynasty = Glade adm = 1 dip = 2 mil = 3 } }",
        ),
        (
            &overlay,
            "history/diplomacy/bay.txt",
            "dependency = { first = FRA second = ENG subject_type = colony start_date = 1450.1.1 end_date = 1460.1.1 }
             union = { first = FRA second = ENG start_date = 1460.1.1 }",
        ),
    ] {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    for (id, root, replace_paths) in [
        ("original", &original, vec![]),
        ("bay", &overlay, vec!["common/ideas".into()]),
    ] {
        layers.push(ContentLayer {
            id: id.into(),
            kind: LayerKind::Mod,
            source: MountSource::Directory(root.path().into()),
            replace_paths,
        });
    }
    let stack = ContentStack::from_layers(layers);
    let opening = OpeningWorld::load_requested(&stack, Some("1450.1.1"), None, None)
        .unwrap()
        .0;
    assert_eq!(opening.national_idea_group("ENG"), Some("harbour"));
    let union = OpeningWorld::load_requested(&stack, Some("1460.1.1"), None, None)
        .unwrap()
        .0;
    assert_eq!(union.national_idea_group("ENG"), Some("compact"));
    for (day, expected) in [
        ("1444.11.11", None),
        ("1450.1.1", Some("harbour")),
        ("1460.1.1", Some("compact")),
    ] {
        assert_eq!(
            opening
                .country_card_at("ENG", day)
                .unwrap()
                .unwrap()
                .idea_group,
            expected
        );
    }
    let content = opening.state();
    let sim = Simulation::new(opening.start_date());
    let capture = |world| SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        rules_selection: content.rules_selection().clone(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: opening.start_date(),
        debug_tainted: false,
        game: SavedGame::capture(world, &sim, "ENG"),
    };
    let mut old = json!(capture(content));
    old["schema_version"] = json!(24);
    old["game"].as_object_mut().unwrap().remove("lineage");
    let restored = SaveCodec::decode_json(&serde_json::to_vec(&old).unwrap())
        .unwrap()
        .game
        .restore(content)
        .unwrap()
        .world;
    assert!(restored.effective_national_ideas("ENG").is_none());
    let current = SaveCodec::encode_json(&capture(&restored)).unwrap();
    let mut resumed = SaveCodec::decode_current_json(&current)
        .unwrap()
        .game
        .restore(content)
        .unwrap()
        .world;
    assert!(resumed.effective_national_ideas("ENG").is_none());
    let mut invalid = json!(capture(&resumed));
    invalid["schema_version"] = json!(25);
    assert!(SaveCodec::decode_json(&serde_json::to_vec(&invalid).unwrap()).is_err());
    resumed.swap_free_idea_group("ENG");
    assert_eq!(
        resumed.effective_national_ideas("ENG").unwrap().id,
        "harbour"
    );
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
    assert_eq!(preview.idea_group, Some("known"));
    assert_eq!(opening.national_idea_group("FRA"), preview.idea_group);
    assert_eq!(w.effective_national_ideas("FRA").unwrap().id, "known");
    assert!(
        w.country_identity("FRA")
            .and_then(|c| c.definition_id.as_ref())
            .is_none()
    );
    // v25: FRA had no explicit selection, ENG made its choice before conversion.
    // Neither the new ROOT rule nor the current faith may replace those results.
    w.change_state_religion("ENG", "tide", date, FaithChangeOrigin::Script, None)
        .unwrap();
    let envelope = augustus_core::SaveEnvelope {
        schema_version: 25,
        rules_selection: content.rules_selection().clone(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: date,
        debug_tainted: false,
        game: SavedGame::capture(&w, &sim, "ENG"),
    };
    let bytes = serde_json::to_vec(&envelope).unwrap();
    w = augustus_core::SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(content)
        .unwrap()
        .world;
    assert_eq!(w.effective_national_ideas("ENG").unwrap().id, "celestial");
    assert_eq!(w.effective_national_ideas("FRA").unwrap().id, "fallback");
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
        ("history/countries/XYZ - Charter.txt", "religion = dawn"),
        (
            "common/religions/charters.txt",
            "sky = { dawn = { icon = 1 } }",
        ),
        (
            "common/ideas/00_charters.txt",
            "dormant = {
                free = yes
                trigger = { tag = XYZ religion_group = sky technology_group = belt }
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

#[test]
fn shared_charter_macros_and_legacy_faith_follow_the_same_opening() {
    use augustus_core::{
        AspectChange, Command, FaithBlock, FaithHistoryOp,
        FaithResourceKind::ChurchPower,
        SaveCodec, SaveEnvelope, SavedGame, Simulation, World,
        lockstep::{Checkpoint, FrameError, Host},
        script::{Evaluator, ScopeContext, TriBool},
    };
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let put = |path: &str, value: &str| {
        let file = tmp.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, value).unwrap();
    };
    put(
        "rules/common/defines/river.lua",
        "NDefines.NReligion = { MAX_CHURCH_POWER = 200, MAX_UNLOCKED_ASPECTS = 3,
        ASPECT_REMOVE_COST = 0, CHURCH_POWER_RATE_SCALE = 0.1, }",
    );
    put(
        "rules/history/countries/ENG - Ember.txt",
        "capital = 5 technology_group = belt religion = protestant set_country_flag = unlocked_church_aspect_ferry",
    );
    put(
        "rules/common/religions/river.txt",
        "christian = { protestant = { icon = 1 uses_church_power = yes aspects_name = river aspects = { ferry pier flood } } }",
    );
    put(
        "rules/common/ideas/river.txt",
        r#"
        charter = { free = yes trigger = { has_unlocked_church_aspect = { church_aspect = ferry } } }
        denied = { free = yes trigger = { NOT = { has_unlocked_church_aspect = { church_aspect = ferry } } } }
        legacy = { free = yes }
    "#,
    );
    put(
        "rules/common/event_modifiers/toll.txt",
        "toll = { discipline = 0.01 }",
    );
    put(
        "rules/decisions/sign.txt",
        "country_decisions = {
            sign = { effect = { unlock_church_aspect = { church_aspect = ferry } } }
            appoint = { effect = { add_church_aspect = ferry } }
        }",
    );
    put(
        "rules/common/church_aspects/river.txt",
        &format!(
            r#"
        flood = {{ cost = 5 modifier = {{ discipline = 0.01 }}
            effect = {{ enact = {{ guard = "always = yes" reward = "{}" }} }} }}
        ferry = {{ cost = 10 modifier = {{ discipline = 0.01 }}
            potential = {{ has_unlocked_church_aspect = {{ church_aspect = ferry }} }}
            effect = {{ enact = {{ guard = "has_church_aspect = ferry"
                reward = "add_country_modifier = {{ name = toll duration = 20 }} set_country_flag = collected" }} }} }}
        pier = {{ cost = 20 modifier = {{ discipline = 0.02 }}
            potential = {{ has_unlocked_church_aspect = {{ church_aspect = pier }} }} }}
    "#,
            "set_country_flag = extra ".repeat(4097)
        ),
    );
    for (layer, path, flag) in [
        ("east", "a", "unlocked_church_aspect"),
        ("west", "z", "western"),
    ] {
        put(
            &format!("{layer}/common/scripted_triggers/{path}.txt"),
            &format!(
                "has_unlocked_church_aspect = {{ has_country_flag = {flag}_$church_aspect$ }}"
            ),
        );
        put(
            &format!("{layer}/common/scripted_effects/sign.txt"),
            &format!(
                r#"
            unlock_church_aspect = {{ set_country_flag = {flag}_$church_aspect$ }}
            enact = {{ if = {{ limit = {{ $guard$ }} $reward$ }} }}
        "#
            ),
        );
    }
    fs::create_dir(tmp.path().join("empty")).unwrap();
    let open = |order: &[&str]| {
        let base = ContentStack::single_base(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ));
        let mut layers = base.layers().to_vec();
        layers.push(ContentLayer {
            id: "Common Sense".into(),
            kind: LayerKind::Dlc,
            source: MountSource::Directory(tmp.path().join("empty")),
            replace_paths: vec![],
        });
        for &name in order {
            layers.push(ContentLayer {
                id: name.into(),
                kind: LayerKind::Mod,
                source: MountSource::Directory(tmp.path().join(name)),
                replace_paths: if name == "empty" {
                    vec![
                        "common/scripted_effects".into(),
                        "common/scripted_triggers".into(),
                    ]
                } else {
                    vec![]
                },
            });
        }
        OpeningWorld::load_requested(
            &ContentStack::from_layers(layers),
            Some("1444.11.11"),
            None,
            None,
        )
        .unwrap()
        .0
    };
    let mut saved = None;
    for (layers, expected, truth) in [
        (&["rules", "west", "east"][..], "charter", TriBool::True),
        (&["rules", "east", "west"][..], "denied", TriBool::False),
        (
            &["rules", "east", "west", "empty"][..],
            "legacy",
            TriBool::Unknown,
        ),
    ] {
        let opening = open(layers);
        let date = opening.start_date();
        let content = opening.state();
        assert_eq!(opening.national_idea_group("ENG"), Some(expected));
        assert_eq!(
            opening
                .country_card_at("ENG", "1444.11.11")
                .unwrap()
                .unwrap()
                .idea_group,
            Some(expected)
        );
        let mut w = content.clone();
        w.install_opening_faith_history(
            "ENG",
            &[
                FaithHistoryOp::SetReligion("protestant".into()),
                FaithHistoryOp::Adjust {
                    kind: ChurchPower,
                    delta_micro: 100_000_000,
                },
            ],
        )
        .unwrap();
        let balance = |w: &World| w.faith_resource("ENG", ChurchPower).unwrap();
        let quote = |w: &World, id: &str| {
            w.quote_church_aspect(
                "ENG",
                &AspectChange::Add(id.into()),
                balance(w).revision,
                date,
            )
        };
        let sign = Command::EnactDecision {
            country: "ENG".into(),
            decision_id: "sign".into(),
        };
        let gate = &content.script_catalog().faith_rules.church.aspects["ferry"].potential;
        assert_eq!(
            Evaluator::new(&w, date, None).eval_tri(&ScopeContext::country("ENG"), gate),
            truth
        );
        assert_eq!(quote(&w, "ferry").is_ok(), truth == TriBool::True);
        if truth == TriBool::Unknown {
            assert!(w.execute(sign, date).is_err());
            w.swap_free_idea_group("ENG");
            assert_eq!(w.effective_national_ideas("ENG").unwrap().id, "legacy");
            continue;
        }
        if truth == TriBool::False {
            w.execute(sign, date).unwrap();
            assert!(w.script_state().country_flags["ENG"].contains("western_ferry"));
            w.swap_free_idea_group("ENG");
            assert_eq!(w.effective_national_ideas("ENG").unwrap().id, "charter");
        }
        assert_eq!(quote(&w, "flood"), Err(FaithBlock::UnsupportedEffect));
        assert_eq!(quote(&w, "ferry"), Ok(10_000_000));
        // Assignment grants only the permanent aspect. Purchase runs the quoted reward.
        let mut assigned = w.clone();
        assigned
            .execute(
                Command::EnactDecision {
                    country: "ENG".into(),
                    decision_id: "appoint".into(),
                },
                date,
            )
            .unwrap();
        assert!(
            assigned
                .church_account("ENG")
                .unwrap()
                .selected
                .contains("ferry")
        );
        assert_eq!(balance(&assigned).value_micro, 100_000_000);
        assert!(!assigned.script_state().country_flags["ENG"].contains("collected"));
        assert!(
            !assigned
                .script_state()
                .country_modifiers
                .contains_key("ENG")
        );
        w.change_church_aspect(
            "ENG",
            AspectChange::Add("ferry".into()),
            balance(&w).revision,
            date,
        )
        .unwrap();
        let flags = &w.script_state().country_flags["ENG"];
        assert!(flags.contains("collected") && !flags.contains("extra"));
        if truth == TriBool::True {
            assert_eq!(quote(&w, "pier"), Err(FaithBlock::ConditionFailed));
            saved = Some((opening, w));
        }
    }

    let (opening, mut world) = saved.unwrap();
    let start = opening.start_date();
    let mut sim = Simulation::new(start);
    sim.advance_days(&mut world, 7, None);
    let capture = |world: &World| SaveEnvelope {
        schema_version: augustus_core::SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        rules_selection: world.rules_selection().clone(),
        opening_date: start,
        debug_tainted: false,
        game: SavedGame::capture(world, &sim, "ENG"),
    };
    // v25 ignored trigger macros for implicit national ideas and kept a separate unlock set.
    let mut explicit = world.clone();
    explicit.swap_free_idea_group("ENG");
    assert_eq!(
        explicit
            .country_identity("ENG")
            .unwrap()
            .definition_id
            .as_deref(),
        Some("charter")
    );
    for (original, expected) in [(&world, "legacy"), (&explicit, "charter")] {
        let mut old = json!(capture(original));
        old["schema_version"] = json!(25);
        old["game"]["church"]["accounts"]["ENG"]["unlocked"] = json!(["ferry", "pier"]);
        let bytes = serde_json::to_vec(&old).unwrap();
        assert!(SaveCodec::decode_current_json(&bytes).is_err());
        let decoded = SaveCodec::decode_json(&bytes).unwrap();
        assert!(SaveCodec::encode_json(&decoded).is_err());
        let verify = |w: &World| {
            assert_eq!(w.effective_national_ideas("ENG").unwrap().id, expected);
            assert!(w.script_state().country_flags["ENG"].contains("unlocked_church_aspect_pier"));
            assert_eq!(
                w.script_state().country_flag_dates.get("ENG"),
                world.script_state().country_flag_dates.get("ENG")
            );
            assert_eq!(w.faith_resources("ENG"), world.faith_resources("ENG"));
            let account = w.church_account("ENG").unwrap();
            assert!(account.unlocked.is_empty() && account.selected.contains("ferry"));
            let mods = &w.script_state().country_modifiers["ENG"];
            assert_eq!(mods.len(), 1);
            assert_eq!(mods[0].expires_on, start.checked_add_days(20));
            let balance = w.faith_resource("ENG", ChurchPower).unwrap();
            assert_eq!(balance.value_micro, 90_000_000);
            assert_eq!(
                w.quote_church_aspect(
                    "ENG",
                    &AspectChange::Add("pier".into()),
                    balance.revision,
                    start.checked_add_days(7).unwrap()
                ),
                Ok(20_000_000)
            );
        };
        let migrated = decoded.game.restore(opening.state()).unwrap().world;
        verify(&migrated);
        let current = SaveCodec::encode_json(&capture(&migrated)).unwrap();
        let decoded = SaveCodec::decode_current_json(&current).unwrap();
        assert_eq!(decoded.schema_version, augustus_core::SAVE_SCHEMA_VERSION);
        let mut restored = decoded.game.restore(opening.state()).unwrap().world;
        verify(&restored);
        let host = Host::local(&mut restored, 1, Some("ENG")).unwrap();
        let checkpoint = host.checkpoint(&restored, &sim).unwrap();
        let mut old = json!(checkpoint);
        old["protocol"] = json!(28);
        let old: Checkpoint = serde_json::from_value(old).unwrap();
        assert!(matches!(
            old.restore(opening.state(), 1),
            Err(FrameError::Checkpoint)
        ));
        let (mut resumed, _, _) = checkpoint.restore(opening.state(), 1).unwrap();
        verify(&resumed);
        resumed.swap_free_idea_group("ENG");
        assert_eq!(
            resumed.effective_national_ideas("ENG").unwrap().id,
            "charter"
        );
    }
}
