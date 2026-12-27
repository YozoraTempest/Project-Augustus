// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    script::revolution::{Action, Domain, Role, compile, files},
};
use augustus_core::script::ScopeKind;

#[test]
fn winning_province_event_saves_targets_before_the_spawn_choice() {
    let base = files(&[
        (
            "events/z.txt",
            "country_event = { id = center_of_revolution.1000 immediate = { stale = yes } }",
        ),
        (
            "common/on_actions/h.txt",
            r#"
            on_dismantle_revolution = { events = { center_of_revolution.1500 } set_country_flag = former }
            on_embrace_revolution = { if = { limit = { is_great_power = yes } set_revolution_target = ROOT } }
        "#,
        ),
    ]);
    let overlay = files(&[(
        "events/a.txt",
        r#"
        province_event = {
            id = center_of_revolution.1000 fire_only_once = yes
            trigger = { owner = { has_institution = light } }
            mean_time_to_happen = {
                years = 17 modifier = { factor = 3 change_variable = { which = a which = b } }
            }
            immediate = { hidden_effect = { save_global_event_target_as = origin } }
            option = { name = ignite trigger = { is_capital = yes }
                spawn_center_of_revolution = root set_global_flag = started }
        }
        province_event = { id = center_of_revolution.1001
            trigger = { had_global_flag = { flag = started days = 77 } }
            option = { spawn_center_of_revolution = root }
        }
    "#,
    )]);
    let mut layers = ContentStack::single_base(base.path()).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:reform".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let rules = compile(&ContentStack::from_layers(layers));
    let id = "center_of_revolution.1000";
    assert_eq!(
        rules.report.sources[&(Domain::Event, id.into())],
        overlay.path().join("events/a.txt")
    );
    let first = &rules.events[id];
    assert!(first.kind == ScopeKind::Province && first.fire_only_once);
    assert_eq!(first.trigger[0].children[0].key, "has_institution");
    assert_eq!(first.mtth[1].children[1].role, Role::Trigger);
    let operands = &first.mtth[1].children[1].children;
    assert_eq!(
        operands
            .iter()
            .map(|x| x.value.as_deref())
            .collect::<Vec<_>>(),
        [Some("a"), Some("b")]
    );
    let [saved] = first.immediate.as_slice() else {
        panic!("only save the target")
    };
    assert_eq!(saved.children[0].key, "save_global_event_target_as");
    let choice = &first.options[0];
    assert_eq!(choice.trigger[0].role, Role::Trigger);
    assert_eq!(
        choice
            .effects
            .iter()
            .map(|f| f.key.as_str())
            .collect::<Vec<_>>(),
        ["spawn_center_of_revolution", "set_global_flag"]
    );
    let backup = &rules.events["center_of_revolution.1001"];
    assert_eq!(
        backup.trigger[0].children[0].value.as_deref(),
        Some("started")
    );
    assert_eq!(backup.options[0].effects.len(), 1);
    assert!(matches!(&rules.on_actions["on_dismantle_revolution"][..],
        [Action::Events(ids), Action::Effect(f)] if ids == &["center_of_revolution.1500"] && f.key == "set_country_flag"));
    let Action::Effect(branch) = &rules.on_actions["on_embrace_revolution"][0] else {
        panic!()
    };
    assert_eq!(branch.children[0].children[0].role, Role::Trigger);
    assert_eq!(branch.children[1].role, Role::Effect);
}

#[test]
fn comparisons_cannot_enable_event_flags() {
    let path = "events/flags.txt";
    let base = files(&[(
        path,
        r#"
        country_event = { id = revolution.1 fire_only_once = true is_triggered_only = yes }
        country_event = { id = revolution.2 fire_only_once != yes is_triggered_only != true }
    "#,
    )]);
    let d = compile(&ContentStack::single_base(base.path()));
    let valid = &d.events["revolution.1"];
    assert!(valid.fire_only_once && valid.is_triggered_only);
    let invalid = &d.events["revolution.2"];
    assert!(!invalid.fire_only_once && !invalid.is_triggered_only);
    for flag in ["fire_only_once", "is_triggered_only"] {
        assert!(d.report.diagnostics.iter().any(|issue| matches!(issue,
            crate::ScriptDiagnostic::InvalidValue { path: source, key, .. }
                if *source == base.path().join(path) && key == flag)));
    }
}
