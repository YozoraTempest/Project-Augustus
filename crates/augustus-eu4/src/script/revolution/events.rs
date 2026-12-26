// SPDX-License-Identifier: GPL-3.0-only

//! Ordered script dependencies, without expanding macros or running effects.

use super::{
    BTreeMap, ContentStack, Domain, Field, Operator, Report, ScriptDiagnostic, for_source_file,
};
use augustus_core::script::ScopeKind;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Trigger,
    Weight,
    Effect,
    Argument,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Timing {
    Immediate,
    Scheduled { days: u32, random: u32 },
}

#[derive(Debug)]
pub struct EventCall {
    pub kind: ScopeKind,
    pub id: String,
    pub timing: Timing,
}

/// Keep scopes, comparisons and repeated arguments (notably both "which"
/// operands of change_variable) in the order required by the script.
#[derive(Debug)]
pub struct Dependency {
    pub role: Role,
    pub key: String,
    pub op: Operator,
    pub value: Option<String>,
    pub items: Vec<String>,
    pub children: Vec<Dependency>,
    pub call: Option<EventCall>,
}

#[derive(Debug, Default)]
pub struct EventOption {
    pub name: Option<String>,
    pub trigger: Vec<Dependency>,
    pub ai_chance: Vec<Dependency>,
    pub effects: Vec<Dependency>,
}

#[derive(Debug)]
pub struct Event {
    pub kind: ScopeKind,
    pub fire_only_once: bool,
    pub is_triggered_only: bool,
    pub trigger: Vec<Dependency>,
    pub mtth: Vec<Dependency>,
    pub immediate: Vec<Dependency>,
    pub options: Vec<EventOption>,
    pub after: Vec<Dependency>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct WeightedEvent {
    pub weight: u32,
    /// The literal 0 participates in the draw and dispatches nothing.
    pub id: Option<String>,
}

#[derive(Debug)]
pub enum Action {
    Events(Vec<String>),
    RandomEvents(Vec<WeightedEvent>),
    Effect(Dependency),
}

fn scope(key: &str) -> Option<ScopeKind> {
    match key {
        "country_event" => Some(ScopeKind::Country),
        "province_event" => Some(ScopeKind::Province),
        _ => None,
    }
}

fn event_call(f: &Field, kind: ScopeKind) -> Option<EventCall> {
    if f.op != Operator::Equal
        || f.non_object
        || ["id", "days", "random"]
            .iter()
            .any(|key| f.named(key).nth(1).is_some())
        || f.get("id")?.op != Operator::Equal
    {
        return None;
    }
    let delay = |key| match f.get(key) {
        None => Some(0),
        Some(x) if x.op == Operator::Equal => x.value.as_ref()?.parse().ok(),
        _ => None,
    };
    let timing = if f.get("days").is_some() || f.get("random").is_some() {
        Timing::Scheduled {
            days: delay("days")?,
            random: delay("random")?,
        }
    } else {
        Timing::Immediate
    };
    Some(EventCall {
        kind,
        id: f.text("id")?.into(),
        timing,
    })
}

pub(super) struct Reader<'a> {
    pub path: &'a Path,
    pub diagnostics: &'a mut Vec<ScriptDiagnostic>,
}

impl Reader<'_> {
    pub fn invalid(&mut self, f: &Field) {
        self.diagnostics.push(f.invalid(self.path.to_owned()));
    }

    /// Optional flags default to false. A malformed declaration is distinct
    /// from absence so a bad scope marker cannot grant a country-wide bonus.
    pub fn flag(&mut self, root: &Field, key: &str) -> Option<bool> {
        let mut fields = root.named(key);
        let Some(f) = fields.next() else {
            return Some(false);
        };
        if let Some(duplicate) = fields.next() {
            self.invalid(duplicate);
            return None;
        }
        match (f.op, f.value.as_deref()) {
            (Operator::Equal, Some("yes" | "true")) => Some(true),
            (Operator::Equal, Some("no" | "false")) => Some(false),
            _ => {
                self.invalid(f);
                None
            }
        }
    }

    pub fn block(&mut self, f: &Field) -> bool {
        if f.non_object || f.op != Operator::Equal {
            self.invalid(f);
            return false;
        }
        true
    }

    pub fn dependency(&mut self, f: &Field, role: Role) -> Dependency {
        let call = if role == Role::Effect
            && let Some(kind) = scope(&f.key)
        {
            let call = event_call(f, kind);
            if call.is_none() {
                self.invalid(f);
            }
            call
        } else {
            None
        };
        let children = f
            .fields
            .iter()
            .map(|child| {
                let child_role = match child.key.as_str() {
                    "limit" | "trigger" => Role::Trigger,
                    "ai_chance" | "ai_will_do" => Role::Weight,

                    "factor" | "which" | "value" | "duration" | "name" | "id" | "days"
                    | "years" | "months" => Role::Argument,
                    _ if call.is_some() => Role::Argument,
                    _ if role == Role::Weight && f.key == "modifier" => Role::Trigger,
                    _ => role,
                };
                self.dependency(child, child_role)
            })
            .collect();
        Dependency {
            role,
            key: f.key.clone(),
            op: f.op,
            value: f.value.clone(),
            items: f.items.clone(),
            children,
            call,
        }
    }

    pub fn section(&mut self, root: &Field, key: &str, role: Role) -> Vec<Dependency> {
        let mut out = vec![];
        for block in root.named(key) {
            if self.block(block) {
                out.extend(block.fields.iter().map(|f| self.dependency(f, role)));
            }
        }
        out
    }

    fn event(&mut self, root: &Field, kind: ScopeKind) -> Event {
        let mut options = vec![];
        for o in root.named("option") {
            if !self.block(o) {
                continue;
            }
            options.push(EventOption {
                name: o.text("name").map(str::to_owned),
                trigger: self.section(o, "trigger", Role::Trigger),
                ai_chance: self.section(o, "ai_chance", Role::Weight),
                effects: o
                    .fields
                    .iter()
                    .filter(|f| {
                        !matches!(
                            f.key.as_str(),
                            "name" | "trigger" | "ai_chance" | "highlight"
                        )
                    })
                    .map(|f| self.dependency(f, Role::Effect))
                    .collect(),
            });
        }
        Event {
            kind,
            fire_only_once: self.flag(root, "fire_only_once").unwrap_or(false),
            is_triggered_only: self.flag(root, "is_triggered_only").unwrap_or(false),
            trigger: self.section(root, "trigger", Role::Trigger),
            mtth: self.section(root, "mean_time_to_happen", Role::Weight),
            immediate: self.section(root, "immediate", Role::Effect),
            options,
            after: self.section(root, "after", Role::Effect),
        }
    }

    pub fn actions(&mut self, block: &Field) -> Vec<Action> {
        let mut actions = vec![];
        for f in &block.fields {
            match f.key.as_str() {
                "events" => {
                    if f.op != Operator::Equal || f.value.is_some() || !f.fields.is_empty() {
                        self.invalid(f);
                    } else {
                        actions.push(Action::Events(f.items.clone()));
                    }
                }
                "random_events" => {
                    if !self.block(f) {
                        continue;
                    }
                    let mut entries = vec![];
                    for entry in &f.fields {
                        if entry.op == Operator::Equal
                            && let Ok(weight) = entry.key.parse()
                            && let Some(id) = &entry.value
                        {
                            entries.push(WeightedEvent {
                                weight,
                                id: (id != "0").then(|| id.clone()),
                            });
                        } else {
                            self.invalid(entry);
                        }
                    }
                    actions.push(Action::RandomEvents(entries));
                }
                _ => actions.push(Action::Effect(self.dependency(f, Role::Effect))),
            }
        }
        actions
    }
}

impl Report {
    pub(super) fn reader(&mut self, domain: Domain, key: &str) -> Reader<'_> {
        Reader {
            path: &self.sources[&(domain, key.into())],
            diagnostics: &mut self.diagnostics,
        }
    }
}

const NAMESPACES: &[&str] = &[
    "center_of_revolution",
    "revolution",
    "french_revolution",
    "napoleon",
];

const HOOKS: &[&str] = &[
    "on_embrace_revolution",
    "on_dismantle_revolution",
    "on_change_revolution_target",
    "on_gain_great_power_status",
    "on_lose_great_power_status",
    "on_battle_won_province",
    "on_siege_won_province",
    "on_revolutionary_guard_raised",
    "on_bi_yearly_pulse",
    "on_thri_yearly_pulse",
    "on_bi_yearly_pulse_4",
    "on_four_year_pulse",
];

pub(super) fn compile(stack: &ContentStack, result: &mut super::Declarations) {
    let report = &mut result.report;
    let mut winners = BTreeMap::new();
    let mut errors = vec![];
    for_source_file(
        stack,
        Domain::Event.directory(),
        &mut errors,
        |file, fields, _| {
            let relevant = fields.iter().any(|f| {
                f.key == "namespace"
                    && f.value
                        .as_deref()
                        .is_some_and(|name| NAMESPACES.contains(&name))
            });
            for f in fields {
                let Some(id) = f.text("id") else {
                    if relevant && scope(&f.key).is_some() {
                        report.diagnostics.push(f.invalid(file.path.clone()));
                    }
                    continue;
                };
                if !id
                    .split_once('.')
                    .is_some_and(|(name, _)| NAMESPACES.contains(&name))
                {
                    continue;
                }
                report.record(Domain::Event, id, file.path.clone());
                winners.insert(id.to_owned(), f);
            }
        },
    );
    report.diagnostics.extend(errors);
    for (id, field) in winners {
        let mut read = report.reader(Domain::Event, &id);
        let Some(kind) = scope(&field.key) else {
            read.invalid(&field);
            continue;
        };
        if field.named("id").count() != 1
            || field.get("id").is_some_and(|f| f.op != Operator::Equal)
        {
            read.invalid(&field);
        } else if read.block(&field) {
            result.events.insert(id, read.event(&field, kind));
        }
    }
    for id in [
        "center_of_revolution.1000",
        "center_of_revolution.1001",
        "center_of_revolution.1500",
        "center_of_revolution.1600",
        "center_of_revolution.2950",
        "center_of_revolution.3000",
        "center_of_revolution.3001",
        "revolution.1",
        "french_revolution.1",
        "french_revolution.2",
        "french_revolution.9",
        "french_revolution.302",
        "french_revolution.303",
        "french_revolution.18",
        "napoleon.1",
        "napoleon.2",
    ] {
        if !result.events.contains_key(id) {
            report.missing.push(id.into());
        }
    }
    for (key, block) in report.blocks(stack, Domain::OnAction, HOOKS) {
        let actions = report.reader(Domain::OnAction, &key).actions(&block);
        result.on_actions.insert(key, actions);
    }
    for &key in HOOKS {
        if !result.on_actions.contains_key(key) {
            report.missing.push(key.into());
        }
    }
}

#[cfg(test)]
mod f03_events {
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
}
