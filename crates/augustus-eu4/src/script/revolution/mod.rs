// SPDX-License-Identifier: GPL-3.0-only

//! Read-only declarations from the effective content stack. Loading declarations
//! neither enables a DLC nor installs rules in the simulation.

mod defines;
mod static_sources;
mod war_terms;
mod weights;

use super::{Compiler, Field, Macros, ScriptDiagnostic, UnknownContext, for_file, for_source_file};
use crate::content::ContentStack;
use augustus_core::{Money, script::TriggerExpr};
use jomini::text::Operator;
use std::{collections::BTreeMap, path::PathBuf};

pub use defines::Define;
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
    pub report: Report,
}

#[derive(Debug, Default)]
pub struct Report {
    /// Winning physical file (including archive entry) per top-level declaration.
    pub sources: BTreeMap<String, PathBuf>,
    pub overridden: Vec<(String, PathBuf)>,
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
                "defines",
                "defines.lua",
                "scripted_triggers",
                "static_modifiers",
                "revolution",
                "cb_types",
                "wargoal_types",
                "peace_treaties",
            ]
            .iter()
            .any(|dir| {
                let domain = PathBuf::from("common").join(dir);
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
    result.war = war_terms::compile(stack, &macros, &mut result.report);
    result
}

impl Report {
    fn record(&mut self, name: &str, path: PathBuf) {
        if let Some(old) = self.sources.insert(name.into(), path) {
            self.overridden.push((name.into(), old));
        }
    }

    // Choose whole blocks before inspecting children. A partial replacement
    // must never acquire omitted members from a lower-priority declaration.
    fn blocks(
        &mut self,
        stack: &ContentStack,
        dir: &str,
        names: &[&str],
    ) -> BTreeMap<String, Field> {
        let mut blocks = BTreeMap::new();
        let mut diagnostics = vec![];
        for_source_file(stack, dir, &mut diagnostics, |file, fields, _| {
            for field in fields {
                if names.contains(&field.key.as_str()) {
                    self.record(&field.key, file.path.clone());
                    blocks.insert(field.key.clone(), field);
                }
            }
        });
        self.diagnostics.extend(diagnostics);
        blocks.retain(|key, field| {
            if field.non_object || field.op != Operator::Equal {
                self.diagnostics
                    .push(field.invalid(self.sources[key].clone()));
                return false;
            }
            true
        });
        blocks
    }

    fn compiler<'a>(&'a mut self, key: &str, macros: &'a Macros) -> Compiler<'a> {
        Compiler {
            path: self.sources[key].clone(),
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
