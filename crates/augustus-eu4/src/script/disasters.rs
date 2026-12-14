// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, Field, Macros, ScriptDiagnostic, declarations};
use crate::content::ContentStack;
use augustus_core::{DisasterDef, DisasterProgressRule, DisasterRules};

pub(crate) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> DisasterRules {
    let mut rules = DisasterRules::default();
    declarations(stack, "common/disasters", macros, diagnostics, |c, f| {
        let disaster = definition(c, f);
        if let Some(old) = rules.definitions.iter_mut().find(|d| d.id == disaster.id) {
            *old = disaster;
        } else {
            rules.definitions.push(disaster);
        }
    });
    rules
}
fn progress(c: &mut Compiler<'_>, f: &Field, key: &str) -> Vec<DisasterProgressRule> {
    f.get(key)
        .into_iter()
        .flat_map(|b| b.named("modifier"))
        .filter_map(|m| {
            let Some(monthly_milli) = m.get("factor").and_then(|x| x.number(1000)) else {
                c.invalid(m);
                return None;
            };
            Some(DisasterProgressRule {
                monthly_milli,
                trigger: c.conditions(m, &["factor"], false),
            })
        })
        .collect()
}

fn definition(c: &mut Compiler<'_>, f: &Field) -> DisasterDef {
    let monthly = f.get("on_monthly");
    let monthly_events = monthly
        .and_then(|b| b.get("events"))
        .map(|b| b.items.clone())
        .unwrap_or_default();
    let monthly_random_events = monthly
        .and_then(|b| b.get("random_events"))
        .into_iter()
        .flat_map(|b| &b.fields)
        .filter_map(|event| {
            let (Ok(weight), Some(id)) = (event.key.parse(), event.value.as_deref()) else {
                c.invalid(event);
                return None;
            };
            Some((weight, (id != "0").then(|| id.into())))
        })
        .collect();
    DisasterDef {
        id: f.key.clone(),
        potential: c.condition(f, "potential"),
        can_start: c.condition(f, "can_start"),
        can_stop: c.condition(f, "can_stop"),
        can_end: c.condition(f, "can_end"),
        progress: progress(c, f, "progress"),
        down_progress: progress(c, f, "down_progress"),
        modifiers: f
            .get("modifier")
            .map(|b| c.modifiers(b))
            .unwrap_or_default(),
        on_start_event: f.text("on_start").map(str::to_owned),
        on_end_event: f.text("on_end").map(str::to_owned),
        on_start_effect: c.effect_block(f, "on_start_effect"),
        on_progress_effect: c.effect_block(f, "on_progress_effect"),
        monthly_events,
        monthly_random_events,
        ended_by_rebel_break: f.yes("ended_by_country_breaking_to_rebels"),
        stability_hit_on_war: f.yes("stability_hit_on_war"),
    }
}
