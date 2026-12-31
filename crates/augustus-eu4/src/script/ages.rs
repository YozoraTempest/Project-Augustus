// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, Field, Macros, ScriptDiagnostic, declarations};
use crate::world::static_modifiers::base_field;
use crate::{Defines, Error, content::ContentStack};
use augustus_core::{
    AbsolutismAction, AgeAbilityDef, AgeDef, AgeModifierHook, AgeObjectiveDef, AgeRules,
    ModifierKey, script::EffectStmt,
};
use jomini::text::Operator;
use std::collections::BTreeSet;

pub(crate) fn compile(
    stack: &ContentStack,
    defines: &Defines,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<AgeRules, Error> {
    let duration = |section, key| -> Result<u16, Error> {
        defines
            .u32(section, key)?
            .unwrap_or_default()
            .try_into()
            .map_err(|_| {
                Error::invalid(
                    defines.source_path(section, key),
                    format!("{key} exceeds u16"),
                )
            })
    };
    let mut rules = AgeRules {
        usher_in_months: duration("NGame", "AGE_USHER_IN_TIME")?,
        golden_era_years: duration("NCountry", "GOLDEN_ERA_YEARS")?,
        ability_cost: defines
            .u32("NCountry", "SPLENDOR_ABILITY_COST")?
            .unwrap_or_default(),
        ..Default::default()
    };
    declarations(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |c, f| {
            let apply_points = |field: Option<&Field>, target: &mut i32| {
                if let Some(value) = field.and_then(|v| v.number(1)) {
                    *target = value;
                }
            };
            match f.key.as_str() {
                "base_values" => {
                    apply_points(
                        base_field(f, ModifierKey::MaxAbsolutism),
                        &mut rules.base_max_absolutism,
                    );
                    apply_points(
                        base_field(f, ModifierKey::MonthlySplendor),
                        &mut rules.base_monthly_splendor,
                    );
                }
                "num_objectives_fullfilled" => {
                    apply_points(
                        f.get("monthly_splendor"),
                        &mut rules.objective_monthly_splendor,
                    );
                }
                "in_golden_era" => {
                    rules.golden_era_zeal_milli = f
                        .fields
                        .iter()
                        .rev()
                        .find(|v| v.key == "max_revolutionary_zeal")
                        .and_then(|v| {
                            let amount =
                                (v.op == Operator::Equal).then(|| v.number(1000)).flatten();
                            if amount.is_none() {
                                c.invalid(v);
                            }
                            amount
                        });
                    let mut ordinary = f.clone();
                    ordinary
                        .fields
                        .retain(|v| v.key != "max_revolutionary_zeal");
                    rules.golden_era_modifiers = c.modifiers(&ordinary);
                }
                "absolutism" => rules.absolutism_modifiers = c.modifiers(f),
                _ => (),
            }
        },
    );
    declarations(stack, "common/ages", macros, diagnostics, |c, f| {
        let Some(age) = definition(c, f) else {
            c.invalid(f);
            return;
        };
        if let Some(old) = rules.definitions.iter_mut().find(|a| a.id == age.id) {
            *old = age;
        } else {
            rules.definitions.push(age);
        }
    });
    declarations(stack, "common/on_actions", macros, diagnostics, |c, f| {
        let hooks = match f.key.as_str() {
            "on_startup" => &mut rules.startup_modifiers,
            "on_new_age" => &mut rules.new_age_modifiers,
            _ => return,
        };
        hooks.extend(modifier_hooks(c, f));
    });
    // 同一钩子也会清理事件、任务等来源的修正，只执行已识别的机制组。
    let grants: BTreeSet<_> = rules
        .startup_modifiers
        .iter()
        .chain(&rules.new_age_modifiers)
        .flat_map(|hook| &hook.effects)
        .filter_map(|effect| match effect {
            EffectStmt::AddModifier { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    for hooks in [&mut rules.startup_modifiers, &mut rules.new_age_modifiers] {
        hooks.retain(|hook| {
            hook.effects.iter().all(|effect| match effect {
                EffectStmt::RemoveModifier(id) => grants.contains(id),
                EffectStmt::AddModifier { duration: None, .. } => true,
                _ => false,
            })
        });
    }
    Ok(rules)
}

fn modifier_hooks(c: &mut Compiler<'_>, block: &Field) -> Vec<AgeModifierHook> {
    let mut hooks = Vec::new();
    for (i, f) in block.fields.iter().enumerate() {
        if f.op != Operator::Equal {
            continue;
        }
        if f.value.as_deref() == Some("yes")
            && let Some(def) = c.macros.effects.get(&f.key)
        {
            if let Some(expanded) = c.expand(f, def, modifier_hooks) {
                hooks.extend(expanded);
            }
            continue;
        }
        if f.key != "if"
            || f.non_object
            || block
                .fields
                .get(i + 1)
                .is_some_and(|next| matches!(next.key.as_str(), "else" | "else_if"))
        {
            continue;
        }
        let Some((limit, body)) = f.fields.split_first() else {
            continue;
        };
        if limit.key != "limit"
            || limit.non_object
            || limit.op != Operator::Equal
            || body.is_empty()
        {
            continue;
        }
        let scalar = |x: &Field| {
            x.op == Operator::Equal && x.value.as_deref().is_some_and(|v| !v.is_empty())
        };
        let grant = limit.fields.len() == 2
            && limit.fields.iter().all(scalar)
            && limit.get("has_government_mechanic").is_some()
            && limit.get("current_age").is_some()
            && body.iter().all(|x| {
                x.key == "add_country_modifier"
                    && x.op == Operator::Equal
                    && !x.non_object
                    && x.text("duration") == Some("-1")
                    && x.named("name").count() == 1
                    && x.named("duration").count() == 1
                    && x.fields.iter().all(|p| {
                        scalar(p)
                            && matches!(p.key.as_str(), "name" | "duration" | "desc" | "hidden")
                    })
            });
        if !grant {
            let cleanup = match limit.fields.as_slice() {
                [gate] if gate.key == "OR" && gate.op == Operator::Equal && !gate.non_object => {
                    &gate.fields
                }
                [gate] if gate.key == "has_country_modifier" => &limit.fields,
                _ => continue,
            };
            if cleanup.is_empty()
                || !cleanup
                    .iter()
                    .all(|x| x.key == "has_country_modifier" && scalar(x))
                || !body
                    .iter()
                    .all(|x| x.key == "remove_country_modifier" && scalar(x))
            {
                continue;
            }
        }
        hooks.push(AgeModifierHook {
            limit: c.condition(f, "limit"),
            effects: c.effects_fields(body, &[]),
        });
    }
    hooks
}

fn definition(c: &mut Compiler<'_>, f: &Field) -> Option<AgeDef> {
    let mut absolutism_actions = std::collections::BTreeMap::new();
    for action in f.get("absolutism").into_iter().flat_map(|b| &b.fields) {
        use AbsolutismAction::*;
        let kind = match action.key.as_str() {
            "harsh_treatment" => HarshTreatment,
            "stability" => Stability,
            "decrease_autonomy_command" => DecreaseAutonomy,
            "increase_autonomy_command" => IncreaseAutonomy,
            "execute_rebel_acceptance_command" => AcceptRebelDemands,
            "war_exhaustion" => ReduceWarExhaustion,
            "strengthen_government" => StrengthenGovernment,
            "debase_currency" => DebaseCurrency,
            "automatic_seat_in_parliament" => AutomaticSeatInParliament,
            "manual_seat_in_parliament" => ManualSeatInParliament,
            _ => {
                c.unknown(action);
                continue;
            }
        };
        if let Some(n) = action.number(1) {
            absolutism_actions.insert(kind, n);
        } else {
            c.invalid(action);
        }
    }
    let objectives = f
        .get("objectives")
        .into_iter()
        .flat_map(|b| &b.fields)
        .map(|o| AgeObjectiveDef {
            id: o.key.clone(),
            allow: c.condition(o, "allow"),
            condition: c.conditions(o, &["allow"], false),
        })
        .collect();
    let abilities = f
        .get("abilities")
        .into_iter()
        .flat_map(|b| &b.fields)
        .map(|a| AgeAbilityDef {
            id: a.key.clone(),
            allow: c.condition(a, "allow"),
            modifiers: a
                .get("modifier")
                .map(|m| c.modifiers(m))
                .unwrap_or_default(),
            effects: c.effect_block(a, "effect"),
            ai_will_do: c.weight(a.get("ai_will_do")),
        })
        .collect();
    Some(AgeDef {
        id: f.key.clone(),
        start_year: f.get("start")?.number(1)?,
        can_start: c.condition(f, "can_start"),
        religious_conflicts: f.yes("religious_conflicts"),
        papacy_factor_permille: f.get("papacy").and_then(|v| v.number(1000)).unwrap_or(1000),
        absolutism_actions,
        objectives,
        abilities,
    })
}
