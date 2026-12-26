// SPDX-License-Identifier: GPL-3.0-only

use super::{
    BTreeMap, ContentStack, Domain, Field, Money, Report, ScriptDiagnostic, UnknownContext, decimal,
};
use crate::script::{event_modifiers::parse_modifier_key, parse_modifier_value};
use augustus_core::ModifierKey;
use std::path::Path;

#[derive(Debug)]
pub struct Modifier {
    pub key: String,
    /// Unscaled script units, even when the simulation lacks this modifier.
    pub value: Money,
    pub supported_key: Option<ModifierKey>,
}

pub(super) fn modifiers(
    block: &Field,
    path: &Path,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Vec<Modifier> {
    let mut values = vec![];
    for f in &block.fields {
        if let Some(value) = decimal(f) {
            let supported_key = f
                .value
                .as_deref()
                .and_then(|v| parse_modifier_value(&f.key, v))
                .map(|(key, _)| key);
            if supported_key.is_none() {
                if parse_modifier_key(&f.key).is_some() {
                    diagnostics.push(f.invalid(path.into()));
                    continue;
                }
                diagnostics.push(ScriptDiagnostic::UnknownStatement {
                    context: UnknownContext::EventModifier,
                    path: path.into(),
                    key: format!("{}.{}", block.key, f.key),
                });
            }
            values.push(Modifier {
                key: f.key.clone(),
                value,
                supported_key,
            });
        } else {
            diagnostics.push(f.invalid(path.into()));
        }
    }
    values
}

pub(super) fn compile(
    stack: &ContentStack,
    report: &mut Report,
) -> BTreeMap<String, Vec<Modifier>> {
    let blocks = report.blocks(
        stack,
        Domain::StaticModifier,
        &[
            "is_great_power",
            "revolution_target",
            "at_peace_revolutionary",
            "revolutionary_guard_regiment",
            "in_golden_era",
            "revolutionary_guard",
            "golden_era",
        ],
    );
    for (name, alternate) in [
        ("is_great_power", None),
        ("revolution_target", None),
        ("at_peace_revolutionary", None),
        ("revolutionary_guard_regiment", Some("revolutionary_guard")),
        ("in_golden_era", Some("golden_era")),
    ] {
        if !blocks.contains_key(name) && !alternate.is_some_and(|key| blocks.contains_key(key)) {
            report.missing.push(name.into());
        }
    }
    blocks
        .into_iter()
        .map(|(key, block)| {
            let path = &report.sources[&(Domain::StaticModifier, key.clone())];
            let values = modifiers(&block, path, &mut report.diagnostics);
            let expected = match key.as_str() {
                "in_golden_era" | "golden_era" => Some("max_revolutionary_zeal"),
                "at_peace_revolutionary" => Some("yearly_revolutionary_zeal"),
                _ => None,
            };
            if let Some(name) = expected
                && !values.iter().any(|m| m.key == name)
            {
                report.missing.push(format!("{key}.{name}"));
            }
            (key, values)
        })
        .collect()
}
