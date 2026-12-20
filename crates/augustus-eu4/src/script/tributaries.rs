// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, Field, Macros, ScriptDiagnostic, declarations};
use crate::{Defines, content::ContentStack};
use augustus_core::{
    OpinionModifier, OpinionModifierKind,
    script::{TributaryConditions, TributaryRules, TriggerExpr},
};
use jomini::text::Operator;
use std::collections::BTreeMap;

fn gate(c: &mut Compiler<'_>, field: &Field) -> Option<TriggerExpr> {
    if field.non_object || field.op != Operator::Equal {
        return None;
    }
    Some(c.conditions(field, &[], false))
}

fn action(c: &mut Compiler<'_>, root: &Field) -> Option<TributaryConditions> {
    let [condition] = root.fields.as_slice() else {
        return None;
    };
    if condition.key != "condition" || condition.non_object || condition.fields.len() != 2 {
        return None;
    }
    Some(TributaryConditions {
        potential: gate(c, condition.get("potential")?)?,
        allow: gate(c, condition.get("allow")?)?,
    })
}

fn opinion(root: &Field, kind: OpinionModifierKind) -> Option<OpinionModifier> {
    if root.fields.len() != 3 || root.fields.iter().any(|f| f.op != Operator::Equal) {
        return None;
    }
    let value_milli: i32 = root.get("opinion")?.number(1000)?;
    let yearly_decay_milli: u32 = root.get("yearly_decay")?.number(1000)?;
    let min: i32 = root.get("min")?.number(1000)?;
    (min <= value_milli && value_milli <= 0 && yearly_decay_milli <= min.unsigned_abs()).then_some(
        OpinionModifier {
            kind,
            value_milli,
            yearly_decay_milli,
            max_abs_milli: min.unsigned_abs(),
        },
    )
}

pub(super) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    defines: &Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> TributaryRules {
    let mut int = |section: &str, key: &str| {
        defines
            .i64(section, key)
            .inspect_err(|err| {
                diagnostics.push(ScriptDiagnostic::File {
                    path: defines.source_path(section, key).into(),
                    message: err.to_string(),
                })
            })
            .ok()
            .flatten()
    };
    let mut rules = TributaryRules {
        decline_trust: int("NDiplomacy", "DECLINED_TRIBUTARY_TRUST")
            .and_then(|x| i32::try_from(x).ok())
            .filter(|x| *x <= 0),
        break_stability: int("NCountry", "BREAK_TRIBUTARY_STABILITY_PENALTY")
            .and_then(|x| i8::try_from(x).ok())
            .filter(|x| *x <= 0),
        truce_years: int("NDiplomacy", "TRUCE_YEARS").and_then(|x| u32::try_from(x).ok()),
        cooldown_months: int("NDiplomacy", "DIPLOMAT_COOLDOWN_TIME")
            .and_then(|x| u32::try_from(x).ok()),
        empire_factor: int("NAI", "DIPLOMATIC_ACTION_TRIBUTARY_EMPIRE_FACTOR")
            .and_then(|x| i32::try_from(x).ok()),
        acceptance_per_dev: defines
            .money(
                "NAI",
                "DIPLOMATIC_ACTION_TRIBUTARY_ACCEPTANCE_PER_DEVELOPMENT",
            )
            .ok()
            .flatten(),
        ..Default::default()
    };
    #[derive(Clone, Default)]
    struct Subject {
        voluntary: bool,
        tribute: bool,
        overlord: Option<Field>,
    }
    let mut types = BTreeMap::<String, Subject>::new();
    for dir in [
        "common/subject_types",
        "common/diplomatic_actions",
        "common/opinion_modifiers",
    ] {
        declarations(stack, dir, macros, diagnostics, |c, root| {
            match (dir, root.key.as_str()) {
                ("common/subject_types", _) => {
                    let mut definition = Subject::default();
                    for f in &root.fields {
                        match f.key.as_str() {
                            "copy_from" => {
                                definition = f
                                    .value
                                    .as_ref()
                                    .and_then(|parent| types.get(parent))
                                    .cloned()
                                    .unwrap_or_default()
                            }
                            "is_voluntary" => definition.voluntary = root.yes("is_voluntary"),
                            "can_send_tribute" => definition.tribute = root.yes("can_send_tribute"),
                            "is_potential_overlord" => definition.overlord = Some(f.clone()),
                            _ => {}
                        }
                    }
                    if root.key == "tributary_state" {
                        rules.voluntary = definition.voluntary && definition.tribute;
                        rules.overlord = definition.overlord.as_ref().and_then(|f| gate(c, f));
                    }
                    types.insert(root.key.clone(), definition);
                }
                ("common/diplomatic_actions", "tributary_state_action") => {
                    rules.offer = action(c, root)
                }
                ("common/diplomatic_actions", "ask_for_tributary_state_action") => {
                    rules.ask = action(c, root)
                }
                ("common/opinion_modifiers", "tributary_state_broke_free") => {
                    rules.broke_free = opinion(root, OpinionModifierKind::TributaryBrokeFree)
                }
                ("common/opinion_modifiers", "tributary_state_abandoned") => {
                    rules.abandoned = opinion(root, OpinionModifierKind::TributaryAbandoned)
                }
                _ => {}
            }
        });
    }
    rules
}
