// SPDX-License-Identifier: GPL-3.0-only

//! Read-only declarations from the effective content stack. Loading declarations
//! neither enables a DLC nor installs rules in the simulation.

mod defines;
mod events;
mod france;
pub(crate) mod great_powers;
mod guard;
mod static_sources;
mod war_terms;
mod weights;

use super::{Compiler, Field, Macros, ScriptDiagnostic, UnknownContext, for_file, for_source_file};
use crate::content::ContentStack;
use augustus_core::{Money, script::TriggerExpr};
use jomini::text::Operator;
use std::{collections::BTreeMap, path::PathBuf};

pub use defines::Define;
pub use events::{Action, Dependency, Event, EventCall, EventOption, Role, Timing, WeightedEvent};
pub use france::{France, FrenchDisaster};
pub use guard::{GuardRules, GuardValue, TrainingDecision};
pub use static_sources::Modifier;
pub use war_terms::{CasusBelli, Extinguish, Side, WarGoal, WarTerms};
pub use weights::{ProvinceWeights, WeightModifier};

#[derive(Debug, Default)]
pub struct Declarations {
    pub defines: BTreeMap<String, Define>,
    pub target_province_weights: Option<ProvinceWeights>,
    pub at_full_absolutism: Vec<Modifier>,
    pub at_full_zeal: Vec<Modifier>,
    pub static_modifiers: BTreeMap<String, Vec<Modifier>>,
    pub war: WarTerms,
    pub events: BTreeMap<String, Event>,
    pub on_actions: BTreeMap<String, Vec<Action>>,
    pub france: France,
    pub guard: GuardRules,
    pub report: Report,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Domain {
    Revolution,
    StaticModifier,
    CasusBelli,
    WarGoal,
    PeaceTreaty,
    Event,
    OnAction,
    Disaster,
    Decision,
    EventModifier,
}

impl Domain {
    fn directory(self) -> &'static str {
        match self {
            Self::Event => "events",
            Self::OnAction => "common/on_actions",
            Self::Disaster => "common/disasters",
            Self::Decision => "decisions",
            Self::EventModifier => "common/event_modifiers",
            Self::Revolution => "common/revolution",
            Self::StaticModifier => "common/static_modifiers",
            Self::CasusBelli => "common/cb_types",
            Self::WarGoal => "common/wargoal_types",
            Self::PeaceTreaty => "common/peace_treaties",
        }
    }
}

pub type DeclarationId = (Domain, String);

#[derive(Debug, Default)]
pub struct Report {
    /// Winning physical file (including archive entry) per top-level declaration.
    pub sources: BTreeMap<DeclarationId, PathBuf>,
    pub overridden: Vec<(DeclarationId, PathBuf)>,
    /// Layer ID and replace_path for domains hidden before declarations are read.
    pub replacements: Vec<(String, PathBuf)>,
    pub missing: Vec<String>,
    pub diagnostics: Vec<ScriptDiagnostic>,
}

/// Diagnostics stay with the branch, so an unsupported condition cannot be
/// mistaken for an unconditional factor or silently dropped from the sequence.
#[derive(Debug)]
pub struct Condition {
    pub trigger: TriggerExpr,
    pub diagnostics: Vec<ScriptDiagnostic>,
}

impl Condition {
    fn compile(c: &mut Compiler<'_>, body: &Field, skip: &[&str]) -> Self {
        let start = c.diagnostics.len();
        let trigger = c.conditions(body, skip, false);
        // Some AST nodes are recognized by the parser but still unevaluable.
        let mut gaps = vec![];
        trigger.unsupported_trigger_keys(&mut gaps);
        for key in gaps {
            if key != "unsupported_trigger" || c.diagnostics.len() == start {
                c.diagnostics.push(ScriptDiagnostic::UnknownStatement {
                    context: UnknownContext::Trigger,
                    path: c.path.clone(),
                    key,
                });
            }
        }
        Self {
            trigger,
            diagnostics: c.diagnostics[start..].to_vec(),
        }
    }
}

pub fn compile(stack: &ContentStack) -> Declarations {
    let mut result = Declarations::default();
    for layer in stack.layers() {
        for path in &layer.replace_paths {
            let normalized = PathBuf::from(path.as_os_str().to_ascii_lowercase());
            if [
                "common/defines",
                "common/defines.lua",
                "common/scripted_triggers",
                Domain::StaticModifier.directory(),
                Domain::Event.directory(),
                Domain::OnAction.directory(),
                Domain::Disaster.directory(),
                Domain::Decision.directory(),
                Domain::EventModifier.directory(),
                Domain::Revolution.directory(),
                Domain::CasusBelli.directory(),
                Domain::WarGoal.directory(),
                Domain::PeaceTreaty.directory(),
            ]
            .iter()
            .any(|dir| {
                let domain = std::path::Path::new(dir);
                domain.starts_with(&normalized) || normalized.starts_with(domain)
            }) {
                result
                    .report
                    .replacements
                    .push((layer.id.clone(), path.clone()));
            }
        }
    }
    let mut macros = Macros::default();
    for_file(
        stack,
        "common/scripted_triggers",
        &mut result.report.diagnostics,
        |_, fields, _| {
            for field in fields {
                macros.triggers.insert(field.key.clone(), field);
            }
        },
    );
    result.defines = defines::load(stack, &mut result.report);
    weights::compile(stack, &macros, &mut result);
    result.static_modifiers = static_sources::compile(stack, &mut result.report);
    events::compile(stack, &mut result);
    result.france = france::compile(stack, &mut result.report);
    guard::compile(stack, &mut result);
    result.war = war_terms::compile(stack, &macros, &mut result.report);
    result
}

impl Report {
    fn record(&mut self, domain: Domain, name: &str, path: PathBuf) {
        if let Some(old) = self.sources.insert((domain, name.into()), path) {
            self.overridden.push(((domain, name.into()), old));
        }
    }

    // Choose whole blocks before inspecting children. A partial replacement
    // must never acquire omitted members from a lower-priority declaration.
    fn blocks(
        &mut self,
        stack: &ContentStack,
        domain: Domain,
        names: &[&str],
    ) -> BTreeMap<String, Field> {
        let mut blocks = BTreeMap::new();
        let mut diagnostics = vec![];
        for_source_file(
            stack,
            domain.directory(),
            &mut diagnostics,
            |file, fields, _| {
                for field in fields {
                    if names.contains(&field.key.as_str()) {
                        self.record(domain, &field.key, file.path.clone());
                        blocks.insert(field.key.clone(), field);
                    }
                }
            },
        );
        self.diagnostics.extend(diagnostics);
        blocks.retain(|key, field| {
            if field.non_object || field.op != Operator::Equal {
                self.diagnostics
                    .push(field.invalid(self.sources[&(domain, key.clone())].clone()));
                return false;
            }
            true
        });
        blocks
    }

    fn compiler<'a>(&'a mut self, domain: Domain, key: &str, macros: &'a Macros) -> Compiler<'a> {
        Compiler {
            path: self.sources[&(domain, key.into())].clone(),
            diagnostics: &mut self.diagnostics,
            macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        }
    }
}

fn decimal(field: &Field) -> Option<Money> {
    if field.op != Operator::Equal {
        return None;
    }
    field.value.as_ref()?.parse().ok()
}

#[cfg(test)]
fn files(entries: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in entries {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

#[cfg(test)]
mod diagnostics {
    use super::{ContentStack, Domain, ScriptDiagnostic, compile, files};

    #[test]
    fn fractional_policy_slots_are_invalid_but_new_modifiers_are_unknown() {
        let base = files(&[(
            "common/static_modifiers/policies.txt",
            "is_great_power = { possible_policy = 1.5 new_bonus = 2 possible_adm_policy = 1 }",
        )]);
        let rules = compile(&ContentStack::single_base(base.path()));
        let diagnostics = &rules.report.diagnostics;
        assert!(diagnostics.iter().any(|d| matches!(d,
            ScriptDiagnostic::UnknownStatement { key, .. } if key == "is_great_power.new_bonus")));
        assert!(diagnostics.iter().any(|d| matches!(d,
            ScriptDiagnostic::InvalidValue { key, value, .. } if key == "possible_policy" && value == "1.5")));
        assert!(!diagnostics.iter().any(|d| matches!(d,
            ScriptDiagnostic::UnknownStatement { key, .. } if key.ends_with("possible_policy"))));
        assert!(
            rules.static_modifiers["is_great_power"]
                .iter()
                .any(|m| m.key == "possible_adm_policy" && m.supported_key.is_some())
        );
    }

    #[test]
    fn malformed_grace_period_aliases_are_distinct_from_absence() {
        let read = |fields: &str| {
            let lua = format!("NDefines = {{ NDiplomacy = {{ {fields} }} }}");
            let base = files(&[("common/defines.lua", &lua)]);
            compile(&ContentStack::single_base(base.path())).report
        };
        let missing = String::from("NDiplomacy.LEAVING_GREAT_POWER_YEARS");
        assert!(read("").missing.contains(&missing));
        for alias in ["GREAT_POWER_YEARS_TO_DROP", "LEAVING_GREAT_POWER_YEARS"] {
            let report = read(&format!("{alias} = false"));
            assert!(report.diagnostics.iter().any(|d| matches!(d,
                ScriptDiagnostic::File { message, .. } if message.contains(alias))));
            assert!(!report.missing.contains(&missing), "{alias}");
        }
    }

    const CB: (&str, &str) = (
        "common/cb_types/self.txt",
        r#"
        cb_spread_the_revolution = {
            valid_for_subject = no war_goal = cb_spread_the_revolution
            prerequisites_self = { always = yes } prerequisites = { always = yes }
        }"#,
    );
    const GOAL: (&str, &str) = (
        "common/wargoal_types/self.txt",
        r#"
        cb_spread_the_revolution = {
            type = superiority
            attacker = { prestige_factor = 2 badboy_factor = 1 peace_cost_factor = 1 peace_options = { po_gold } }
            defender = { prestige_factor = 1 badboy_factor = 1 peace_cost_factor = 1 peace_options = { po_gold } }
        }"#,
    );

    #[test]
    fn broken_war_goal_identifies_the_file_and_leaves_other_goals_readable() {
        let broken = "common/wargoal_types/broken.txt";
        let base = files(&[CB, GOAL, (broken, "invalid_goal = { type = }")]);
        let rules = compile(&ContentStack::single_base(base.path()));
        assert!(rules.war.goals.contains_key("cb_spread_the_revolution"));
        assert!(
            rules.report.diagnostics.iter().any(|d| matches!(d,
            ScriptDiagnostic::File { path, .. } if *path == base.path().join(broken))),
            "{:?}",
            rules.report.diagnostics
        );
    }

    #[test]
    fn shared_casus_belli_and_goal_id_only_overrides_within_its_domain() {
        let replacement = "common/wargoal_types/z.txt";
        let base = files(&[CB, GOAL, (replacement, GOAL.1)]);
        let report = compile(&ContentStack::single_base(base.path())).report;
        let cb = (Domain::CasusBelli, "cb_spread_the_revolution".into());
        let goal = (Domain::WarGoal, "cb_spread_the_revolution".into());
        assert_eq!(report.sources[&cb], base.path().join(CB.0));
        assert_eq!(report.sources[&goal], base.path().join(replacement));
        assert_eq!(report.overridden, [(goal, base.path().join(GOAL.0))]);
    }
}
