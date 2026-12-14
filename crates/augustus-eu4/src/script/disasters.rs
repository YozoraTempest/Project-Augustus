// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, Field, ScriptDiagnostic, parse_modifier_value};
use crate::content::ContentStack;
use crate::encoding::Eu4Tape;
use augustus_core::{DisasterDef, DisasterProgressRule, DisasterRules, Money};

/// Additive monthly progress rules from one `progress` or `down_progress` block.
fn progress_rules(c: &mut Compiler<'_>, f: Option<&Field>) -> Vec<DisasterProgressRule> {
    let Some(f) = f else {
        return vec![];
    };
    f.named("modifier")
        .filter_map(|m| {
            let factor = m.get("factor")?;
            let n = factor
                .value
                .as_deref()?
                .parse::<Money>()
                .ok()?
                .checked_mul(Money::from(1000))?;
            let monthly_milli = i32::try_from(n.round()).ok()?;
            Some(DisasterProgressRule {
                monthly_milli,
                trigger: c.conditions(m, &["factor"], false),
            })
        })
        .collect()
}

fn compile(c: &mut Compiler<'_>, f: &Field) -> DisasterDef {
    let mut monthly_random = vec![];
    if let Some(block) = f.get("on_monthly").and_then(|b| b.get("random_events")) {
        for entry in &block.fields {
            let weight = entry
                .key
                .parse::<Money>()
                .ok()
                .and_then(|n| n.checked_mul(Money::from(1000)))
                .and_then(|n| u32::try_from(n.round()).ok())
                .unwrap_or(0);
            let event = entry.value.as_deref().and_then(|v| match v {
                "0" | "" => None,
                other => Some(other.to_owned()),
            });
            monthly_random.push((weight, event));
        }
    }
    DisasterDef {
        id: f.key.clone(),
        potential: c.condition(f, "potential"),
        can_start: c.condition(f, "can_start"),
        can_stop: c.condition(f, "can_stop"),
        progress: progress_rules(c, f.get("progress")),
        down_progress: progress_rules(c, f.get("down_progress")),
        can_end: c.condition(f, "can_end"),
        modifiers: f
            .get("modifier")
            .into_iter()
            .flat_map(|b| &b.fields)
            .filter_map(|m| {
                m.value
                    .as_deref()
                    .and_then(|raw| parse_modifier_value(&m.key, raw))
            })
            .collect(),
        on_start_event: f.text("on_start").map(str::to_owned),
        on_end_event: f.text("on_end").map(str::to_owned),
        on_start_effect: f
            .get("on_start_effect")
            .map_or_else(Vec::new, |e| c.effects(e, &[])),
        on_progress_effect: f
            .get("on_progress_effect")
            .map_or_else(Vec::new, |e| c.effects(e, &[])),
        monthly_events: f
            .get("on_monthly")
            .and_then(|b| b.get("events"))
            .map_or_else(Vec::new, |b| {
                // jomini exposes `events = { id1 id2 }` as a bare array; the
                // ids land in items, with fields only for keyed entries.
                b.items
                    .iter()
                    .cloned()
                    .chain(b.fields.iter().filter_map(|e| e.value.clone()))
                    .collect()
            }),
        monthly_random_events: monthly_random,
        ended_by_rebel_break: f.yes("ended_by_country_breaking_to_rebels"),
        stability_hit_on_war: f.yes("stability_hit_on_war"),
    }
}

/// Reads `common/disasters` in file and declaration order.
pub(crate) fn load(
    stack: &ContentStack,
    macros: &super::compiler::Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<DisasterRules, crate::Error> {
    let mut definitions = vec![];
    for path in stack.list_files("common/disasters", "txt", false)? {
        let file = stack.read(&path)?;
        if file.virtual_path.ends_with("_documentation.txt") {
            continue;
        }
        let tape = super::parse(&file)?;
        let fields = match Field::read(tape.eu4_reader(), 0) {
            Ok(fields) => fields,
            Err(message) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: file.virtual_path.clone(),
                    message,
                });
                continue;
            }
        };
        let mut c = Compiler {
            path: file.virtual_path.clone(),
            diagnostics,
            macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        };
        for f in fields {
            definitions.push(compile(&mut c, &f));
        }
    }
    Ok(DisasterRules { definitions })
}
