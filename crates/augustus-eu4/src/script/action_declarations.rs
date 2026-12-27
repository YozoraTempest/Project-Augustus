// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::espionage::CovertScript;
use augustus_core::script::{
    DiplomaticAiEntry, DiplomaticScore, DiplomaticScoreArithmetic, DiplomaticScoreOp,
    DiplomaticScoreValue, EffectStmt, ScriptCatalog, ScriptedDiplomaticAction, TriggerExpr,
};
use jomini::text::Operator;

use super::{Compiler, Field, diplomatic_actions::trigger};

#[derive(Debug)]
pub struct DiplomaticActionAlert {
    pub index: u32,
    pub tooltip: String,
}

#[derive(Debug, Default)]
pub struct DiplomaticAlerts {
    pub static_actions: std::collections::BTreeMap<String, DiplomaticActionAlert>,
    pub scripted_actions: std::collections::BTreeMap<String, DiplomaticActionAlert>,
}

pub(super) fn compile(
    c: &mut Compiler<'_>,
    action: &Field,
    catalog: &mut ScriptCatalog,
    alerts: &mut DiplomaticAlerts,
) {
    if action.key == "static_actions" {
        if object(c, action) {
            for field in &action.fields {
                alerts.static_actions.remove(&field.key);
                if fields(c, field, &["alert_index", "alert_tooltip"])
                    && let Some(alert) = alert(field)
                {
                    alerts.static_actions.insert(field.key.clone(), alert);
                } else {
                    c.invalid(field);
                }
            }
        }
        return;
    }
    catalog.scripted_diplomatic_actions.remove(&action.key);
    alerts.scripted_actions.remove(&action.key);
    if action.text("category") == Some("covert") && CovertScript::handles_action(&action.key) {
        // A malformed replacement must not revive the old rule or bypass the spy network.
        if action.text("require_acceptance") != Some("no")
            || !action
                .named("on_accept")
                .any(|block| !block.fields.is_empty())
        {
            c.invalid(action);
        }
        return;
    }
    if let Some((rule, alert)) = read_action(c, action) {
        if let Some(alert) = alert {
            alerts.scripted_actions.insert(action.key.clone(), alert);
        }
        catalog
            .scripted_diplomatic_actions
            .insert(action.key.clone(), rule);
    } else {
        c.invalid(action);
    }
}

fn read_action(
    c: &mut Compiler<'_>,
    f: &Field,
) -> Option<(ScriptedDiplomaticAction, Option<DiplomaticActionAlert>)> {
    if !fields(
        c,
        f,
        &[
            "category",
            "alert_index",
            "alert_tooltip",
            "require_acceptance",
            "is_visible",
            "is_allowed",
            "on_accept",
            "on_decline",
            "ai_will_do",
            "ai_acceptance",
        ],
    ) {
        return None;
    }
    let alert = if f.get("alert_index").is_some() || f.get("alert_tooltip").is_some() {
        Some(alert(f)?)
    } else {
        None
    };
    let mut ai_acceptance = Vec::new();
    if let Some(block) = f.get("ai_acceptance") {
        if !object(c, block) {
            return None;
        }
        for entry in &block.fields {
            if entry.key != "add_entry" || !object(c, entry) || entry.named("name").count() != 1 {
                c.invalid(entry);
                return None;
            }
            let name = scalar(entry.get("name")?)?.to_owned();
            ai_acceptance.push(DiplomaticAiEntry {
                name,
                score: score(c, entry, true),
            });
        }
    }
    let rule = ScriptedDiplomaticAction {
        category: scalar(f.get("category")?)?.to_owned(),
        require_acceptance: boolean(f.get("require_acceptance")?)?,
        is_visible: trigger(c, f.get("is_visible")?),
        is_allowed: trigger(c, f.get("is_allowed")?),
        on_accept: effect(c, f.get("on_accept")?)?,
        on_decline: match f.get("on_decline") {
            Some(decline) => effect(c, decline)?,
            None => Vec::new(),
        },
        ai_will_do: f
            .get("ai_will_do")
            .map_or(TriggerExpr::Always(false), |field| trigger(c, field)),
        ai_acceptance,
    };
    Some((rule, alert))
}

fn alert(f: &Field) -> Option<DiplomaticActionAlert> {
    let index = scalar(f.get("alert_index")?)?.parse().ok()?;
    Some(DiplomaticActionAlert {
        index,
        tooltip: scalar(f.get("alert_tooltip")?)?.to_owned(),
    })
}

pub(super) fn object(c: &mut Compiler<'_>, f: &Field) -> bool {
    if f.non_object || f.op != Operator::Equal {
        c.invalid(f);
        false
    } else {
        true
    }
}

pub(super) fn fields(c: &mut Compiler<'_>, f: &Field, known: &[&str]) -> bool {
    if !object(c, f) {
        return false;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut valid = true;
    for field in &f.fields {
        if !known.contains(&field.key.as_str()) {
            c.unknown(field);
            valid = false;
        } else if field.op != Operator::Equal || !seen.insert(field.key.as_str()) {
            c.invalid(field);
            valid = false;
        }
    }
    valid
}

pub(super) fn scalar(f: &Field) -> Option<&str> {
    f.value
        .as_deref()
        .filter(|raw| f.op == Operator::Equal && !raw.is_empty())
}

pub(super) fn boolean(f: &Field) -> Option<bool> {
    match scalar(f)? {
        "yes" | "true" => Some(true),
        "no" | "false" => Some(false),
        _ => None,
    }
}

pub(super) fn effect(c: &mut Compiler<'_>, f: &Field) -> Option<Vec<EffectStmt>> {
    object(c, f).then(|| c.effects(f, &[]))
}

pub(super) fn score(c: &mut Compiler<'_>, f: &Field, named: bool) -> DiplomaticScore {
    let mut result = DiplomaticScore {
        limit: TriggerExpr::Always(true),
        operations: Vec::new(),
    };
    if !object(c, f) {
        result
            .operations
            .push(DiplomaticScoreOp::Unsupported(f.key.clone()));
        return result;
    }
    if let Some(limit) = f.get("limit") {
        result.limit = trigger(c, limit);
        if f.named("limit").count() > 1 {
            c.invalid(limit);
            result.limit = TriggerExpr::Unsupported;
        }
    }
    for field in &f.fields {
        if field.key == "limit" || (named && field.key == "name") {
            continue;
        }
        let operation = score_operation(c, field).unwrap_or_else(|| {
            c.invalid(field);
            DiplomaticScoreOp::Unsupported(field.key.clone())
        });
        result.operations.push(operation);
    }
    if !result.operations.iter().any(|op| matches!(op,
        DiplomaticScoreOp::Export { variable, .. } |
        DiplomaticScoreOp::Arithmetic { variable, operation: DiplomaticScoreArithmetic::Set, .. }
            if variable == "ai_value"
    )) {
        c.invalid(f);
        result.operations.push(DiplomaticScoreOp::Unsupported("ai_value".into()));
    }
    result
}

fn score_operation(c: &mut Compiler<'_>, f: &Field) -> Option<DiplomaticScoreOp> {
    if f.key == "export_to_variable" {
        if !fields(c, f, &["variable_name", "value", "who", "with"]) {
            return None;
        }
        let value = scalar(f.get("value")?)?;
        return Some(DiplomaticScoreOp::Export {
            variable: scalar(f.get("variable_name")?)?.to_owned(),
            value: value.parse().map_or_else(
                |_| DiplomaticScoreValue::Query(value.to_owned()),
                DiplomaticScoreValue::Literal,
            ),
            who: match f.get("who") {
                Some(who) => Some(scalar(who)?.to_owned()),
                None => None,
            },
            with: match f.get("with") {
                Some(with) => Some(scalar(with)?.to_owned()),
                None => None,
            },
        });
    }
    let operation = match f.key.as_str() {
        "set_variable" => DiplomaticScoreArithmetic::Set,
        "change_variable" => DiplomaticScoreArithmetic::Add,
        "subtract_variable" => DiplomaticScoreArithmetic::Subtract,
        "multiply_variable" => DiplomaticScoreArithmetic::Multiply,
        "divide_variable" => DiplomaticScoreArithmetic::Divide,
        _ => return None,
    };
    if !object(c, f) {
        return None;
    }
    let [variable, operand] = f.fields.as_slice() else {
        return None;
    };
    let (variable, operand) = if variable.key == "value" {
        (operand, variable)
    } else {
        (variable, operand)
    };
    if variable.key != "which" {
        return None;
    }
    let raw = scalar(operand)?;
    let operand = match operand.key.as_str() {
        "which" => DiplomaticScoreValue::Variable(raw.to_owned()),
        "value" => DiplomaticScoreValue::Literal(raw.parse().ok()?),
        _ => return None,
    };
    Some(DiplomaticScoreOp::Arithmetic {
        variable: scalar(variable)?.to_owned(),
        operation,
        operand,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/script/action_declarations.rs"]
mod tests;
