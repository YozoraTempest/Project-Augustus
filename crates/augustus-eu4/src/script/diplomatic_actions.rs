// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::script::{
    DiplomaticActionScript, DiplomaticCondition, ScriptCatalog, TriggerExpr,
};
use jomini::text::Operator;

use super::{Compiler, Field};

pub(super) fn trigger(c: &mut Compiler<'_>, field: &Field) -> TriggerExpr {
    if field.non_object || field.op != Operator::Equal {
        c.invalid(field);
        TriggerExpr::Unsupported
    } else {
        c.conditions(field, &[], false)
    }
}

pub(super) fn compile(c: &mut Compiler<'_>, action: &Field, catalog: &mut ScriptCatalog) {
    if action.non_object || action.op != Operator::Equal {
        c.invalid(action);
        return;
    }
    let mut rule = DiplomaticActionScript::default();
    for field in &action.fields {
        match field.key.as_str() {
            "condition" if !field.non_object && field.op == Operator::Equal => {
                let potential = field
                    .get("potential")
                    .map_or(TriggerExpr::Always(true), |part| trigger(c, part));
                let allow = field
                    .get("allow")
                    .map_or(TriggerExpr::Always(true), |part| trigger(c, part));
                rule.conditions.push(DiplomaticCondition {
                    localisation_key: field.text("tooltip").map(str::to_owned),
                    potential,
                    allow,
                });
            }
            "pre_effect" | "effect" if !field.non_object && field.op == Operator::Equal => {
                let effects = c.effects(field, &[]);
                if field.key == "pre_effect" {
                    rule.pre_effect = effects;
                } else {
                    rule.effect = effects;
                }
            }
            "condition" | "pre_effect" | "effect" => c.invalid(field),
            _ => c.unknown(field),
        }
    }
    catalog
        .diplomatic_action_scripts
        .insert(action.key.clone(), rule);
}

#[cfg(test)]
#[path = "../../tests/unit/script/diplomatic_actions.rs"]
mod tests;
