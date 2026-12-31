// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, path::Path};

use augustus_core::{Money, WarGoalFactors, WarGoalRules, WarGoalSide};
use jomini::text::Operator;

use crate::{
    Error, ScriptDiagnostic,
    content::ContentStack,
    script::{self, Field},
};

const FALLBACK: &str = "fallback_wargoal";

pub(super) fn load(
    stack: &ContentStack,
    macros: &script::Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<WarGoalRules, Error> {
    let mut links = BTreeMap::from([(FALLBACK.to_owned(), FALLBACK.to_owned())]);
    script::for_file(
        stack,
        "common/cb_types",
        diagnostics,
        |path, fields, diagnostics| {
            for cb in fields.into_iter().filter(|cb| cb.key.starts_with("cb_")) {
                links.remove(&cb.key);
                let Some(field) = cb.get("war_goal") else {
                    continue;
                };
                if let Some(goal) = field.value.as_ref().filter(|id| !id.is_empty())
                    && object(&cb)
                    && field.op == Operator::Equal
                {
                    links.insert(cb.key.clone(), goal.clone());
                } else {
                    diagnostics.push(field.invalid(path.clone()));
                }
            }
        },
    );

    let mut goals = BTreeMap::new();
    script::for_file(
        stack,
        "common/wargoal_types",
        diagnostics,
        |path, fields, _| {
            for goal in fields {
                goals.insert(goal.key.clone(), (goal, path.clone()));
            }
        },
    );
    for (cb, goal) in &links {
        if cb != FALLBACK && !goals.contains_key(goal) {
            diagnostics.push(ScriptDiagnostic::File {
                path: "common/wargoal_types".into(),
                message: format!("{cb}: missing war goal {goal}"),
            });
        }
    }
    let mut rules = WarGoalRules::from_links(links);
    for (id, (definition, path)) in goals {
        if !object(&definition) {
            diagnostics.push(definition.invalid(path));
            continue;
        }
        let kind = definition.get("type").and_then(|field| {
            if field.op == Operator::Equal && field.value.as_ref().is_some_and(|s| !s.is_empty()) {
                field.value.clone()
            } else {
                diagnostics.push(field.invalid(path.clone()));
                None
            }
        });
        let attacker = side(definition.get("attacker"), &path, macros, diagnostics);
        let defender = side(definition.get("defender"), &path, macros, diagnostics);
        rules.insert_goal(id, kind, [attacker, defender]);
    }
    Ok(rules)
}

fn object(field: &Field) -> bool {
    field.op == Operator::Equal && !field.non_object
}

fn side(
    field: Option<&Field>,
    path: &Path,
    macros: &script::Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Option<WarGoalSide> {
    let field = field?;
    if !object(field) {
        diagnostics.push(field.invalid(path.to_owned()));
        return None;
    }
    let mut factor = |key| match field.get(key) {
        None => Some(1000),
        Some(value) => {
            let amount = value
                .value
                .as_deref()
                .filter(|_| value.op == Operator::Equal)
                .and_then(|text| text.parse::<Money>().ok())
                .filter(|n| *n >= Money::ZERO)
                .and_then(|n| n.checked_mul(Money::from(1000)))
                .filter(|n| n.fract().is_zero())
                .and_then(|n| i32::try_from(n).ok());
            if amount.is_none() {
                diagnostics.push(value.invalid(path.to_owned()));
            }
            amount
        }
    };
    let factors = WarGoalFactors {
        peace_cost_permille: factor("peace_cost_factor")?,
        prestige_permille: factor("prestige_factor")?,
        badboy_permille: factor("badboy_factor")?,
        transfer_trade_cost_permille: factor("transfer_trade_cost_factor")?,
    };
    let peace_options = match field.get("peace_options") {
        None => Vec::new(),
        Some(options)
            if options.op == Operator::Equal
                && options.value.is_none()
                && options.fields.is_empty()
                && options
                    .items
                    .iter()
                    .all(|id| id.starts_with("po_") && id.len() > 3) =>
        {
            options.items.clone()
        }
        Some(options) => {
            diagnostics.push(options.invalid(path.to_owned()));
            return None;
        }
    };
    let allowed_provinces = field.get("allowed_provinces").map(|block| {
        if !object(block) {
            diagnostics.push(block.invalid(path.to_owned()));
            return augustus_core::script::TriggerExpr::Unsupported;
        }
        script::Compiler {
            path: path.to_owned(),
            diagnostics,
            macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        }
        .conditions(block, &[], false)
    });
    Some(WarGoalSide {
        peace_options,
        allowed_provinces,
        factors,
        allow_annex: field.yes("allow_annex"),
        deny_annex: field.yes("deny_annex"),
    })
}
