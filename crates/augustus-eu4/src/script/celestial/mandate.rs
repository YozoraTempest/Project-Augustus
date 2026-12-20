// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, ContentStack, Defines, Field, Macros, Money, Operator, ScriptDiagnostic};
use crate::script::declarations;
use augustus_core::{
    MandateWarRules,
    script::{EffectStmt, TriggerExpr},
};

fn one<'a>(root: &'a Field, key: &str) -> Option<&'a Field> {
    let mut fields = root.fields.iter().filter(|f| f.key == key);
    let field = fields.next()?;
    (field.op == Operator::Equal && fields.next().is_none()).then_some(field)
}

fn casus_belli(c: &mut Compiler<'_>, root: &Field) -> Option<(String, TriggerExpr)> {
    if root.non_object
        || root.op != Operator::Equal
        || root.fields.len() != 4
        || one(root, "valid_for_subject")?.value.as_deref() != Some("no")
    {
        return None;
    }
    let goal = one(root, "war_goal")?.value.clone()?;
    let before = c.diagnostics.len();
    let mut conditions = vec![];
    for key in ["prerequisites_self", "prerequisites"] {
        let body = one(root, key)?;
        if body.fields.is_empty() {
            return None;
        }
        conditions.push(c.conditions(body, &[], false));
    }
    let expr = TriggerExpr::And(conditions);
    let mut unknown = vec![];
    expr.unsupported_trigger_keys(&mut unknown);
    (before == c.diagnostics.len() && unknown.is_empty()).then_some((goal, expr))
}

fn price(root: &Field, defines: &Defines) -> Option<(i64, i32)> {
    if root.op != Operator::Equal
        || root.non_object
        || one(root, "type")?.value.as_deref() != Some("take_capital")
    {
        return None;
    }
    let attacker = one(root, "attacker")?;
    let options = one(attacker, "peace_options")?;
    if attacker.non_object
        || !options.fields.is_empty()
        || !options.items.iter().any(|id| id == "po_take_mandate")
    {
        return None;
    }
    // 与独立和约相同，按攻方系数计价。仅支持无需向观察国分摊 AE 的条款。
    let scaled = |name, factor| {
        let base = defines.money("NDiplomacy", name).ok()??;
        let multiplier = one(attacker, factor)?
            .value
            .as_ref()?
            .parse::<Money>()
            .ok()?;
        if base < Money::ZERO || multiplier < Money::ZERO {
            return None;
        }
        let milli = base
            .checked_mul(multiplier)?
            .checked_mul(Money::from(1000))?;
        milli.fract().is_zero().then_some(milli)
    };
    let cost = i64::try_from(scaled("PEACE_COST_TAKE_MANDATE", "peace_cost_factor")?).ok()?;
    let prestige = i32::try_from(scaled("PO_TAKE_MANDATE_PRESTIGE", "prestige_factor")?).ok()?;
    let ae = scaled("PO_TAKE_MANDATE_AE", "badboy_factor")?;
    (cost > 0 && ae.is_zero()).then_some((cost, prestige))
}

// 仅投影任期、政府、国家修正和事件调度。任务、兵种、地理批处理和派系尚无完整消费者。
fn hook(c: &mut Compiler<'_>, root: &Field) -> Option<Vec<EffectStmt>> {
    if root.non_object || root.op != Operator::Equal {
        return None;
    }
    let mut body = root.without_children();
    for field in &root.fields {
        match field.key.as_str() {
            "save_global_event_target_as"
            | "add_government_reform"
            | "remove_government_reform"
            | "add_country_modifier"
            | "remove_country_modifier"
            | "country_event"
            | "add_stability" => (),
            "if" if field.fields.iter().any(|x| {
                matches!(
                    x.key.as_str(),
                    "change_government_to_monarchy" | "remove_country_modifier"
                )
            }) =>
            {
                ()
            }
            "if" if field.fields.iter().any(|x| {
                matches!(
                    x.key.as_str(),
                    "change_technology_group" | "swap_non_generic_missions" | "remove_faction"
                )
            }) =>
            {
                continue;
            }
            "set_mandate" | "set_meritocracy" | "set_government_rank" | "china_superregion" => {
                continue;
            }
            key if key.parse::<u32>().is_ok() => continue,
            _ => return None,
        }
        body.fields.push(field.clone());
    }
    let before = c.diagnostics.len();
    let effects = c.effects(&body, &[]);
    (before == c.diagnostics.len()).then_some(effects)
}

fn account(root: &Field, key: &str) -> Option<Money> {
    let value = one(root, key)?.value.as_ref()?.parse().ok()?;
    (Money::ZERO..=Money::from(100))
        .contains(&value)
        .then_some(value)
}

// 项目只比较正确 CB 下的夺位意愿和普通省份基础意愿，不推断人格或威胁的额外权重。
fn ai_preference(defines: &Defines) -> Option<bool> {
    let read = |key| {
        defines
            .money("NAI", key)
            .ok()?
            .filter(|n| *n >= Money::ZERO)
    };
    let base = read("PEACE_TERMS_BASE_SCORE")?;
    let mandate = base
        .checked_mul(read("PEACE_TERMS_TAKE_MANDATE_BASE_MULT")?)?
        .checked_mul(read("PEACE_TERMS_CB_MULT")?)?;
    let land = base.checked_mul(read("PEACE_TERMS_PROVINCE_BASE_MULT")?)?;
    Some(mandate > land && mandate >= read("PEACE_TERMS_MIN_SCORE")?)
}

pub(in crate::script) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    defines: &Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Option<MandateWarRules> {
    let mut cb = None;
    declarations(stack, "common/cb_types", macros, diagnostics, |c, f| {
        if f.key == "cb_take_mandate" {
            cb = casus_belli(c, f);
        }
    });
    let (goal, prerequisites) = cb?;
    let mut terms = None;
    declarations(
        stack,
        "common/wargoal_types",
        macros,
        diagnostics,
        |_, f| {
            if f.key == goal {
                terms = price(f, defines).map(|(cost, prestige)| {
                    (cost, prestige, f.text("war_name").map(str::to_owned))
                });
            }
        },
    );
    let (cost_milli, prestige_milli, war_name) = terms?;
    let mut gained = None;
    let mut lost = None;
    declarations(
        stack,
        "common/on_actions",
        macros,
        diagnostics,
        |c, f| match f.key.as_str() {
            "on_mandate_of_heaven_gained" => {
                gained = hook(c, f).and_then(|effects| {
                    Some((
                        effects,
                        account(f, "set_mandate")?,
                        account(f, "set_meritocracy")?,
                    ))
                })
            }
            "on_mandate_of_heaven_lost" => {
                lost = hook(c, f).and_then(|effects| {
                    let rank = if f.get("set_government_rank").is_some() {
                        Some(
                            one(f, "set_government_rank")?
                                .number::<u8>(1)
                                .filter(|v| *v > 0)?,
                        )
                    } else {
                        None
                    };
                    Some((effects, rank))
                })
            }
            _ => (),
        },
    );
    let (gained, mandate, meritocracy) = gained?;
    let (lost, lost_rank) = lost?;
    Some(MandateWarRules {
        ai_prefers_mandate: ai_preference(defines).unwrap_or(false),
        war_goal: goal,
        war_name,
        prerequisites,
        cost_milli,
        prestige_milli,
        mandate,
        meritocracy,
        lost_rank,
        lost,
        gained,
    })
}
