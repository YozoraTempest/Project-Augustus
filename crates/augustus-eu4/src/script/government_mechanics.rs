// SPDX-License-Identifier: GPL-3.0-only

//! 解析 `common/government_mechanics` 的资源、交互与修正窗口声明。

use super::compiler::{Compiler, Field, UnknownContext};
use super::{ScriptDiagnostic, parse_modifier_value, parse_power_modifier_amount};
use augustus_core::{
    GovernmentAssemblyIssue, GovernmentMechanicDef, GovernmentRules, MechanicInteraction,
    MechanicIssueReason, MechanicPower, MonarchPowerKind, Money, PowerModifier, PowerModifierKind,
    PowerModifierValue,
    script::{EffectStmt, TriggerExpr},
};
use jomini::text::Operator;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// 机制修正载荷中待最终资源索引判定的生成修正键。
pub(crate) struct DeferredPowerModifierKey {
    pub power_index: usize,
    pub modifier_index: usize,
    pub key: String,
    pub raw: Option<String>,
    pub path: PathBuf,
}

/// 单个机制声明的解析结果；覆盖后只保留最终定义的诊断与待判定项。
pub(crate) struct MechanicParse {
    pub definition: GovernmentMechanicDef,
    pub issues: Vec<GovernmentAssemblyIssue>,
    pub deferred: Vec<DeferredPowerModifierKey>,
}

pub(crate) fn mechanic_definition(c: &mut Compiler<'_>, f: &Field) -> MechanicParse {
    let mechanic = f.key.clone();
    let mut definition = GovernmentMechanicDef {
        id: mechanic.clone(),
        declared_available: false,
        available: TriggerExpr::Always(true),
        unsupported_keys: Vec::new(),
        powers: Vec::new(),
        interactions: Vec::new(),
        alert_icon_gfx: None,
        alert_icon_index: None,
    };
    let mut issues = Vec::new();
    let mut deferred = Vec::new();
    if f.op != Operator::Equal {
        c.invalid(f);
        issues.push(GovernmentAssemblyIssue::InvalidMechanic {
            mechanic,
            reason: MechanicIssueReason::NonEqualOperator,
        });
        return MechanicParse {
            definition,
            issues,
            deferred,
        };
    }
    if !object_block(f) {
        c.invalid(f);
        issues.push(GovernmentAssemblyIssue::InvalidMechanic {
            mechanic,
            reason: MechanicIssueReason::NotObject,
        });
        return MechanicParse {
            definition,
            issues,
            deferred,
        };
    }

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut raw_power_ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut raw_interaction_ids: BTreeMap<String, usize> = BTreeMap::new();
    for child in &f.fields {
        let key = child.key.as_str();
        let repeatable = matches!(key, "powers" | "interactions");
        let duplicate = !repeatable && !seen.insert(key);
        if duplicate {
            c.invalid(child);
            issues.push(GovernmentAssemblyIssue::InvalidMechanic {
                mechanic: mechanic.clone(),
                reason: MechanicIssueReason::DuplicateField,
            });
            if !is_display_mechanic_key(key) {
                definition.unsupported_keys.push(key.to_owned());
            }
        }
        if child.op != Operator::Equal {
            c.invalid(child);
            issues.push(GovernmentAssemblyIssue::InvalidMechanic {
                mechanic: mechanic.clone(),
                reason: MechanicIssueReason::NonEqualOperator,
            });
            if !is_display_mechanic_key(key) {
                definition.unsupported_keys.push(key.to_owned());
            }
            continue;
        }
        match key {
            "alert_icon_gfx" => match scalar_text(child) {
                Some(value) => definition.alert_icon_gfx = Some(value),
                None => c.invalid(child),
            },
            "alert_icon_index" => match fixed_u32(child) {
                Some(index) => definition.alert_icon_index = Some(index),
                None => c.invalid(child),
            },
            "available" => {
                if object_block(child) {
                    definition.declared_available = true;
                    definition.available = normalize_trigger(c.conditions(child, &[], false));
                } else {
                    c.invalid(child);
                    definition.declared_available = false;
                    definition.available = TriggerExpr::Always(true);
                    issues.push(GovernmentAssemblyIssue::InvalidMechanic {
                        mechanic: mechanic.clone(),
                        reason: MechanicIssueReason::InvalidAvailable,
                    });
                }
            }
            "powers" => {
                if !object_block(child) {
                    c.invalid(child);
                    definition.unsupported_keys.push(key.to_owned());
                    issues.push(GovernmentAssemblyIssue::InvalidMechanic {
                        mechanic: mechanic.clone(),
                        reason: MechanicIssueReason::InvalidList,
                    });
                    continue;
                }
                for entry in &child.fields {
                    let power_id = entry.key.clone();
                    *raw_power_ids.entry(power_id.clone()).or_insert(0) += 1;
                    if raw_power_ids[&power_id] > 1 {
                        c.invalid(entry);
                        issues.push(GovernmentAssemblyIssue::DuplicateMechanicPower {
                            mechanic: mechanic.clone(),
                            power: power_id.clone(),
                        });
                    }
                    let power_index = definition.powers.len();
                    let deferred_start = deferred.len();
                    match power_definition(
                        c,
                        &mechanic,
                        power_index,
                        entry,
                        &mut issues,
                        &mut deferred,
                    ) {
                        Some(power) => definition.powers.push(power),
                        None => deferred.truncate(deferred_start),
                    }
                }
            }
            "interactions" => {
                if !object_block(child) {
                    c.invalid(child);
                    definition.unsupported_keys.push(key.to_owned());
                    issues.push(GovernmentAssemblyIssue::InvalidMechanic {
                        mechanic: mechanic.clone(),
                        reason: MechanicIssueReason::InvalidList,
                    });
                    continue;
                }
                for entry in &child.fields {
                    let interaction_id = entry.key.clone();
                    *raw_interaction_ids
                        .entry(interaction_id.clone())
                        .or_insert(0) += 1;
                    if raw_interaction_ids[&interaction_id] > 1 {
                        c.invalid(entry);
                        issues.push(GovernmentAssemblyIssue::DuplicateMechanicInteraction {
                            mechanic: mechanic.clone(),
                            interaction: interaction_id.clone(),
                        });
                    }
                    if let Some(interaction) =
                        interaction_definition(c, &mechanic, entry, &mut issues)
                    {
                        definition.interactions.push(interaction);
                    }
                }
            }
            _ => {
                c.unknown(child);
                definition.unsupported_keys.push(child.key.clone());
            }
        }
    }
    for interaction in &definition.interactions {
        if let Some(cost_type) = &interaction.cost_type
            && !definition.powers.iter().any(|power| power.id == *cost_type)
        {
            c.diagnostics.push(ScriptDiagnostic::InvalidValue {
                path: c.path.clone(),
                key: "cost_type".into(),
                value: cost_type.clone(),
            });
        }
    }
    MechanicParse {
        definition,
        issues,
        deferred,
    }
}

/// 在最终覆盖与最终资源 ID 集确定后判定机制修正载荷中的生成键。
pub(crate) fn finalize_power_modifier_keys(
    rules: &mut GovernmentRules,
    deferred: &BTreeMap<String, Vec<DeferredPowerModifierKey>>,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) {
    for (mechanic_id, keys) in deferred {
        for candidate in keys {
            let resolved = rules.resolve_generated_power_key(&candidate.key);
            let Some(mechanic) = rules.mechanics.get_mut(mechanic_id) else {
                continue;
            };
            let Some(power) = mechanic.powers.get_mut(candidate.power_index) else {
                continue;
            };
            let Some(modifier) = power.modifiers.get_mut(candidate.modifier_index) else {
                continue;
            };
            match resolved {
                Some(generated) => {
                    let amount = candidate
                        .raw
                        .as_deref()
                        .and_then(parse_power_modifier_amount);
                    match amount {
                        Some(amount) => modifier.power_values.push(PowerModifierValue {
                            power_id: generated.power_id,
                            kind: generated.kind,
                            amount,
                        }),
                        None => {
                            diagnostics.push(ScriptDiagnostic::InvalidValue {
                                path: candidate.path.clone(),
                                key: candidate.key.clone(),
                                value: candidate.raw.clone().unwrap_or_else(|| "{...}".into()),
                            });
                            modifier.unsupported_keys.push(candidate.key.clone());
                        }
                    }
                }
                None => {
                    diagnostics.push(ScriptDiagnostic::UnknownStatement {
                        context: UnknownContext::EventModifier,
                        path: candidate.path.clone(),
                        key: candidate.key.clone(),
                    });
                    modifier.unsupported_keys.push(candidate.key.clone());
                }
            }
        }
    }
}

fn power_definition(
    c: &mut Compiler<'_>,
    mechanic: &str,
    power_index: usize,
    f: &Field,
    issues: &mut Vec<GovernmentAssemblyIssue>,
    deferred: &mut Vec<DeferredPowerModifierKey>,
) -> Option<MechanicPower> {
    let power_id = f.key.clone();
    macro_rules! issue {
        ($reason:expr) => {
            issues.push(GovernmentAssemblyIssue::InvalidMechanicPower {
                mechanic: mechanic.to_owned(),
                power: power_id.clone(),
                reason: $reason,
            })
        };
    }
    if f.op != Operator::Equal {
        c.invalid(f);
        issue!(MechanicIssueReason::NonEqualOperator);
        return None;
    }
    if !object_block(f) {
        c.invalid(f);
        issue!(MechanicIssueReason::NotObject);
        return None;
    }
    let mut min = None;
    let mut max = None;
    let mut default = None;
    let mut base_monthly_growth = None;
    let mut monarch_power = None;
    let mut development_scaled_monthly_growth = None;
    let mut development_scaled_capped_monthly_growth = None;
    let mut development_scale_cap = None;
    let mut reset_on_new_ruler = None;
    let mut increases_with_global = None;
    let mut is_good = None;
    let mut modifiers = Vec::new();
    let mut on_max_reached = Vec::new();
    let mut on_min_reached = Vec::new();
    let mut gui = None;
    let mut show_before_interactions = None;
    let mut unsupported_keys = Vec::new();
    let mut max_invalid = false;
    let mut min_field: Option<&Field> = None;
    let mut default_field: Option<&Field> = None;
    let mut scaled_field: Option<&Field> = None;
    let mut capped_field: Option<&Field> = None;
    let mut cap_field: Option<&Field> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();

    for child in &f.fields {
        let key = child.key.as_str();
        let repeatable = matches!(
            key,
            "scaled_modifier" | "reverse_scaled_modifier" | "range_modifier"
        );
        let duplicate = !repeatable && !seen.insert(key);
        if duplicate {
            c.invalid(child);
            issue!(MechanicIssueReason::DuplicateField);
            if !is_display_power_key(key) {
                unsupported_keys.push(key.to_owned());
            }
        }
        if child.op != Operator::Equal {
            c.invalid(child);
            issue!(MechanicIssueReason::NonEqualOperator);
            if !is_display_power_key(key) {
                unsupported_keys.push(key.to_owned());
            }
            continue;
        }
        match key {
            "min" => {
                min_field = Some(child);
                match fixed_i64(child, 1000) {
                    Some(value) => min = Some(value),
                    None => {
                        c.invalid(child);
                        issue!(MechanicIssueReason::InvalidNumber);
                        unsupported_keys.push(key.to_owned());
                        min = None;
                    }
                }
            }
            "max" => match fixed_i64(child, 1000) {
                Some(value) => max = Some(value),
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidNumber);
                    max_invalid = true;
                }
            },
            "default" => {
                default_field = Some(child);
                match fixed_i64(child, 1000) {
                    Some(value) => default = Some(value),
                    None => {
                        c.invalid(child);
                        issue!(MechanicIssueReason::InvalidNumber);
                        unsupported_keys.push(key.to_owned());
                        default = None;
                    }
                }
            }
            "base_monthly_growth" => match fixed_i64(child, 1_000_000) {
                Some(value) => base_monthly_growth = Some(value),
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidNumber);
                    unsupported_keys.push(key.to_owned());
                }
            },
            "monarch_power" => match scalar_text(child) {
                Some(raw) => match parse_monarch_power(&raw) {
                    Some(kind) => monarch_power = Some(kind),
                    None => {
                        c.invalid(child);
                        issue!(MechanicIssueReason::UnknownMonarchPower);
                        unsupported_keys.push(key.to_owned());
                    }
                },
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::UnknownMonarchPower);
                    unsupported_keys.push(key.to_owned());
                }
            },
            "development_scaled_monthly_growth" => {
                scaled_field = Some(child);
                match fixed_i64(child, 1_000_000) {
                    Some(value) => development_scaled_monthly_growth = Some(value),
                    None => {
                        c.invalid(child);
                        issue!(MechanicIssueReason::InvalidNumber);
                        unsupported_keys.push(key.to_owned());
                    }
                }
            }
            "development_scaled_capped_monthly_growth" => {
                capped_field = Some(child);
                match fixed_i64(child, 1_000_000) {
                    Some(value) => development_scaled_capped_monthly_growth = Some(value),
                    None => {
                        c.invalid(child);
                        issue!(MechanicIssueReason::InvalidNumber);
                        unsupported_keys.push(key.to_owned());
                    }
                }
            }
            "development_scale_cap" => {
                cap_field = Some(child);
                match fixed_i64(child, 1_000_000) {
                    Some(value) => development_scale_cap = Some(value),
                    None => {
                        c.invalid(child);
                        issue!(MechanicIssueReason::InvalidNumber);
                        unsupported_keys.push(key.to_owned());
                    }
                }
            }
            "reset_on_new_ruler" => match declared_bool(child) {
                Some(value) => reset_on_new_ruler = Some(value),
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidBoolean);
                    unsupported_keys.push(key.to_owned());
                }
            },
            "increases_with_global" => match declared_bool(child) {
                Some(value) => increases_with_global = Some(value),
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidBoolean);
                    unsupported_keys.push(key.to_owned());
                }
            },
            "is_good" => match declared_bool(child) {
                Some(value) => is_good = Some(value),
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidBoolean);
                }
            },
            "scaled_modifier" | "reverse_scaled_modifier" | "range_modifier" => {
                let kind = match key {
                    "scaled_modifier" => PowerModifierKind::Scaled,
                    "reverse_scaled_modifier" => PowerModifierKind::ReverseScaled,
                    _ => PowerModifierKind::Range,
                };
                let modifier_index = modifiers.len();
                let path = ModifierPath {
                    mechanic,
                    power: &power_id,
                    power_index,
                    modifier_index,
                    kind,
                };
                let modifier = power_modifier(c, &path, child, issues, deferred);
                modifiers.push(modifier);
            }
            "on_max_reached" => {
                parse_effect_block(c, mechanic, &power_id, child, &mut on_max_reached, issues)
            }
            "on_min_reached" => {
                parse_effect_block(c, mechanic, &power_id, child, &mut on_min_reached, issues)
            }
            "gui" => match scalar_text(child) {
                Some(value) => gui = Some(value),
                None => c.invalid(child),
            },
            "show_before_interactions" => match declared_bool(child) {
                Some(value) => show_before_interactions = Some(value),
                None => c.invalid(child),
            },
            _ => {
                c.unknown(child);
                unsupported_keys.push(child.key.clone());
            }
        }
    }

    if max_invalid {
        return None;
    }
    let Some(max_value) = max else {
        push_invalid(c, "max", "{missing}");
        issue!(MechanicIssueReason::MissingMax);
        return None;
    };
    let effective_min = min.unwrap_or(0);
    let effective_default = default.unwrap_or(0);
    if effective_min > max_value {
        match min_field {
            Some(field) => c.invalid(field),
            None => push_invalid(c, "min", "{out_of_range}"),
        }
        issue!(MechanicIssueReason::InvalidPowerRange);
    }
    if effective_default < effective_min || effective_default > max_value {
        match default_field {
            Some(field) => c.invalid(field),
            None => push_invalid(c, "default", "{out_of_range}"),
        }
        issue!(MechanicIssueReason::DefaultOutOfRange);
    }
    if development_scaled_monthly_growth.is_some()
        && development_scaled_capped_monthly_growth.is_some()
    {
        c.invalid(capped_field.or(scaled_field).unwrap_or(f));
        issue!(MechanicIssueReason::ConflictingDevelopmentGrowth);
    }
    if development_scaled_capped_monthly_growth.is_some() != development_scale_cap.is_some() {
        c.invalid(cap_field.or(capped_field).or(scaled_field).unwrap_or(f));
        issue!(MechanicIssueReason::UnpairedDevelopmentScaleCap);
    }
    Some(MechanicPower {
        id: power_id,
        min,
        max: max_value,
        default,
        base_monthly_growth,
        monarch_power,
        development_scaled_monthly_growth,
        development_scaled_capped_monthly_growth,
        development_scale_cap,
        reset_on_new_ruler,
        increases_with_global,
        is_good,
        modifiers,
        on_max_reached,
        on_min_reached,
        gui,
        show_before_interactions,
        unsupported_keys,
    })
}

struct ModifierPath<'a> {
    mechanic: &'a str,
    power: &'a str,
    power_index: usize,
    modifier_index: usize,
    kind: PowerModifierKind,
}

fn power_modifier(
    c: &mut Compiler<'_>,
    path: &ModifierPath<'_>,
    f: &Field,
    issues: &mut Vec<GovernmentAssemblyIssue>,
    deferred: &mut Vec<DeferredPowerModifierKey>,
) -> PowerModifier {
    let mechanic = path.mechanic;
    let power = path.power;
    let power_index = path.power_index;
    let modifier_index = path.modifier_index;
    let kind = path.kind;
    let kind_key = match kind {
        PowerModifierKind::Scaled => "scaled_modifier",
        PowerModifierKind::ReverseScaled => "reverse_scaled_modifier",
        PowerModifierKind::Range => "range_modifier",
    };
    macro_rules! issue {
        ($reason:expr) => {
            issues.push(GovernmentAssemblyIssue::InvalidMechanicPowerModifier {
                mechanic: mechanic.to_owned(),
                power: power.to_owned(),
                modifier: kind,
                reason: $reason,
            })
        };
    }
    let mut modifier = PowerModifier {
        kind,
        start_value: None,
        end_value: None,
        extend_beyond_value: None,
        trigger: TriggerExpr::Always(true),
        values: Vec::new(),
        power_values: Vec::new(),
        unsupported_keys: Vec::new(),
    };
    if f.op != Operator::Equal {
        c.invalid(f);
        issue!(MechanicIssueReason::NonEqualOperator);
        modifier.unsupported_keys.push(kind_key.to_owned());
        return modifier;
    }
    if !object_block(f) {
        c.invalid(f);
        issue!(MechanicIssueReason::NotObject);
        modifier.unsupported_keys.push(kind_key.to_owned());
        return modifier;
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut start_field: Option<&Field> = None;
    for child in &f.fields {
        let key = child.key.as_str();
        let duplicate = !seen.insert(key);
        if duplicate {
            c.invalid(child);
            issue!(MechanicIssueReason::DuplicateField);
            modifier.unsupported_keys.push(key.to_owned());
        }
        if child.op != Operator::Equal {
            c.invalid(child);
            issue!(MechanicIssueReason::NonEqualOperator);
            modifier.unsupported_keys.push(key.to_owned());
            continue;
        }
        match key {
            "trigger" => {
                let is_object = object_block(child);
                // 仅在政府资源窗口中求本月贸易收入占比，避免把预算依赖引入普通触发器。
                modifier.trigger = if let [not] = child.fields.as_slice()
                    && not.key == "NOT"
                    && let [income] = not.fields.as_slice()
                    && income.key == "trade_income_percentage"
                    && income.op == Operator::Equal
                    && let Some(limit) = income.number::<i64>(1000)
                {
                    TriggerExpr::Compare(
                        augustus_core::script::Metric::TradeIncomePercentage,
                        augustus_core::script::CompareOp::Lt,
                        limit,
                    )
                } else {
                    normalize_trigger(c.conditions(child, &[], false))
                };
                if !is_object {
                    issue!(MechanicIssueReason::InvalidShape);
                }
            }
            "modifier" => {
                if object_block(child) {
                    parse_modifier_payload(
                        c,
                        child,
                        &mut modifier,
                        power_index,
                        modifier_index,
                        deferred,
                    );
                } else {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidShape);
                    modifier.unsupported_keys.push(key.to_owned());
                }
            }
            "start_value" => {
                start_field = Some(child);
                match fixed_i64(child, 1000) {
                    Some(value) => modifier.start_value = Some(value),
                    None => {
                        c.invalid(child);
                        issue!(MechanicIssueReason::InvalidNumber);
                        modifier.unsupported_keys.push(key.to_owned());
                    }
                }
            }
            "end_value" => match fixed_i64(child, 1000) {
                Some(value) => modifier.end_value = Some(value),
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidNumber);
                    modifier.unsupported_keys.push(key.to_owned());
                }
            },
            "extend_beyond_value" => match declared_bool(child) {
                Some(value) => modifier.extend_beyond_value = Some(value),
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidBoolean);
                    modifier.unsupported_keys.push(key.to_owned());
                }
            },
            _ => {
                c.unknown(child);
                modifier.unsupported_keys.push(child.key.clone());
            }
        }
    }
    let start = modifier.start_value.unwrap_or(0);
    let end = modifier
        .end_value
        .unwrap_or(augustus_core::DEFAULT_MODIFIER_END_MILLI);
    match kind {
        PowerModifierKind::Range if start > end => {
            c.invalid(start_field.unwrap_or(f));
            issue!(MechanicIssueReason::InvalidModifierRange);
        }
        PowerModifierKind::Scaled | PowerModifierKind::ReverseScaled if start == end => {
            c.invalid(start_field.unwrap_or(f));
            issue!(MechanicIssueReason::ZeroDenominator);
        }
        _ => {}
    }
    modifier
}

fn parse_modifier_payload(
    c: &mut Compiler<'_>,
    wrapper: &Field,
    modifier: &mut PowerModifier,
    power_index: usize,
    modifier_index: usize,
    deferred: &mut Vec<DeferredPowerModifierKey>,
) {
    for entry in &wrapper.fields {
        if entry.key == "num_of_age_rewards" {
            continue;
        }
        if entry.op != Operator::Equal {
            c.invalid(entry);
            modifier.unsupported_keys.push(entry.key.clone());
            continue;
        }
        let generated_like =
            entry.key.starts_with("monthly_") || entry.key.ends_with("_gain_modifier");
        if generated_like && super::event_modifiers::parse_modifier_key(&entry.key).is_none() {
            deferred.push(DeferredPowerModifierKey {
                power_index,
                modifier_index,
                key: entry.key.clone(),
                raw: entry.value.clone().filter(|_| entry.fields.is_empty()),
                path: c.path.clone(),
            });
            continue;
        }
        let value = entry
            .value
            .as_deref()
            .and_then(|raw| match entry.key.as_str() {
                // 政体窗口中的国家下限由省份既有的国家 + 本地合计消费。
                "min_autonomy" => parse_modifier_value("min_local_autonomy", raw),
                "can_not_declare_war" => super::event_modifiers::modifier_value(
                    augustus_core::ModifierKey::CannotDeclareWar,
                    &entry.key,
                    raw,
                ),
                _ => parse_modifier_value(&entry.key, raw),
            });
        if let Some(value) = value {
            modifier.values.push(value);
        } else if super::event_modifiers::parse_modifier_key(&entry.key).is_some() {
            c.invalid(entry);
            modifier.unsupported_keys.push(entry.key.clone());
        } else {
            c.unknown(entry);
            modifier.unsupported_keys.push(entry.key.clone());
        }
    }
}

fn parse_effect_block(
    c: &mut Compiler<'_>,
    mechanic: &str,
    power: &str,
    f: &Field,
    out: &mut Vec<EffectStmt>,
    issues: &mut Vec<GovernmentAssemblyIssue>,
) {
    if f.op != Operator::Equal {
        c.invalid(f);
        issues.push(GovernmentAssemblyIssue::InvalidMechanicPower {
            mechanic: mechanic.to_owned(),
            power: power.to_owned(),
            reason: MechanicIssueReason::NonEqualOperator,
        });
        out.push(EffectStmt::Unsupported);
        return;
    }
    if !object_block(f) {
        c.invalid(f);
        issues.push(GovernmentAssemblyIssue::InvalidMechanicPower {
            mechanic: mechanic.to_owned(),
            power: power.to_owned(),
            reason: MechanicIssueReason::InvalidShape,
        });
        out.push(EffectStmt::Unsupported);
        return;
    }
    out.extend(c.effects(f, &[]));
}

fn interaction_definition(
    c: &mut Compiler<'_>,
    mechanic: &str,
    f: &Field,
    issues: &mut Vec<GovernmentAssemblyIssue>,
) -> Option<MechanicInteraction> {
    let interaction = f.key.clone();
    macro_rules! issue {
        ($reason:expr) => {
            issues.push(GovernmentAssemblyIssue::InvalidMechanicInteraction {
                mechanic: mechanic.to_owned(),
                interaction: interaction.clone(),
                reason: $reason,
            })
        };
    }
    if f.op != Operator::Equal {
        c.invalid(f);
        issue!(MechanicIssueReason::NonEqualOperator);
        return None;
    }
    if !object_block(f) {
        c.invalid(f);
        issue!(MechanicIssueReason::NotObject);
        return None;
    }
    let mut parsed = MechanicInteraction {
        id: interaction.clone(),
        cost_type: None,
        cost: None,
        cooldown_years: None,
        cooldown_token: None,
        cooldown_desc: None,
        trigger: TriggerExpr::Always(true),
        effect: Vec::new(),
        ai_chance: None,
        ai_empty: false,
        gui: None,
        icon: None,
        center: None,
        unsupported_keys: Vec::new(),
    };
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut cost_field: Option<&Field> = None;
    for child in &f.fields {
        let key = child.key.as_str();
        let duplicate = !seen.insert(key);
        if duplicate {
            c.invalid(child);
            issue!(MechanicIssueReason::DuplicateField);
            if !is_display_interaction_key(key) {
                parsed.unsupported_keys.push(key.to_owned());
            }
        }
        if child.op != Operator::Equal {
            c.invalid(child);
            issue!(MechanicIssueReason::NonEqualOperator);
            if !is_display_interaction_key(key) {
                parsed.unsupported_keys.push(key.to_owned());
            }
            continue;
        }
        match key {
            "icon" => match scalar_text(child) {
                Some(value) => parsed.icon = Some(value),
                None => c.invalid(child),
            },
            "gui" => match scalar_text(child) {
                Some(value) => parsed.gui = Some(value),
                None => c.invalid(child),
            },
            "center" => match declared_bool(child) {
                Some(value) => parsed.center = Some(value),
                None => c.invalid(child),
            },
            "cooldown_desc" => match scalar_text(child) {
                Some(value) => parsed.cooldown_desc = Some(value),
                None => c.invalid(child),
            },
            "cooldown_token" => match scalar_text(child) {
                Some(value) => parsed.cooldown_token = Some(value),
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidString);
                    parsed.unsupported_keys.push(key.to_owned());
                }
            },
            "cost_type" => match scalar_text(child) {
                Some(value) => parsed.cost_type = Some(value),
                None => {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidString);
                    parsed.unsupported_keys.push(key.to_owned());
                }
            },
            "cost" => {
                cost_field = Some(child);
                match fixed_i64(child, 1000) {
                    Some(value) => {
                        parsed.cost = Some(value);
                        if value < 0 {
                            c.invalid(child);
                            issue!(MechanicIssueReason::NegativeCost);
                        }
                    }
                    None => {
                        c.invalid(child);
                        issue!(MechanicIssueReason::InvalidNumber);
                        parsed.cost = None;
                        parsed.unsupported_keys.push(key.to_owned());
                    }
                }
            }
            "cooldown_years" => match parse_cooldown_years(child) {
                Ok(value) => parsed.cooldown_years = Some(value),
                Err(reason) => {
                    c.invalid(child);
                    issue!(reason);
                    parsed.cooldown_years = None;
                    parsed.unsupported_keys.push(key.to_owned());
                }
            },
            "trigger" => {
                let is_object = object_block(child);
                parsed.trigger = normalize_trigger(c.conditions(child, &[], false));
                if !is_object {
                    issue!(MechanicIssueReason::InvalidShape);
                }
            }
            "effect" => {
                if object_block(child) {
                    parsed.effect = c.effects(child, &[]);
                } else {
                    c.invalid(child);
                    issue!(MechanicIssueReason::InvalidShape);
                    parsed.effect = vec![EffectStmt::Unsupported];
                }
            }
            "ai_chance" => {
                if object_block(child) {
                    if child.fields.is_empty() {
                        parsed.ai_empty = true;
                        parsed.ai_chance = None;
                    } else {
                        parsed.ai_empty = false;
                        // The AI checks this neighbor comparison against the land
                        // graph in World::ai_militarization. Keep all other factors
                        // in the ordinary WeightSpec, including the MIL reserve.
                        let mut weight = child.clone();
                        if mechanic == "militarization_mechanic"
                            && interaction == "boost_militarization"
                        {
                            weight.fields.retain(|field| {
                                !(field.key == "modifier"
                                    && field.fields.len() == 2
                                    && field.fields.iter().any(|f| {
                                        f.key == "factor" && fixed_i64(f, 1000) == Some(0)
                                    })
                                    && field.fields.iter().any(|f| {
                                        f.key == "neighbors_tech_discount"
                                            && f.op == Operator::Equal
                                            && fixed_i64(f, 1000) == Some(50)
                                    }))
                            });
                        }
                        parsed.ai_chance = Some(c.weight(Some(&weight)));
                    }
                } else {
                    c.invalid(child);
                    parsed.ai_chance = None;
                    parsed.ai_empty = false;
                }
            }
            _ => {
                c.unknown(child);
                parsed.unsupported_keys.push(child.key.clone());
            }
        }
    }
    if parsed.cost.is_some() && parsed.cost_type.is_none() {
        c.invalid(cost_field.unwrap_or(f));
        issue!(MechanicIssueReason::CostWithoutType);
    }
    Some(parsed)
}

fn is_display_mechanic_key(key: &str) -> bool {
    matches!(key, "alert_icon_gfx" | "alert_icon_index")
}

fn is_display_power_key(key: &str) -> bool {
    matches!(key, "gui" | "show_before_interactions" | "is_good")
}

fn is_display_interaction_key(key: &str) -> bool {
    matches!(
        key,
        "gui" | "icon" | "center" | "cooldown_desc" | "ai_chance"
    )
}

fn object_block(field: &Field) -> bool {
    field.value.is_none() && !field.non_object
}

fn scalar_text(field: &Field) -> Option<String> {
    if !field.fields.is_empty() {
        return None;
    }
    field.value.clone().filter(|value| !value.is_empty())
}

fn declared_bool(field: &Field) -> Option<bool> {
    if !field.fields.is_empty() {
        return None;
    }
    match field.value.as_deref()? {
        "yes" | "true" => Some(true),
        "no" | "false" => Some(false),
        _ => None,
    }
}

fn fixed_i64(field: &Field, scale: i64) -> Option<i64> {
    if !field.fields.is_empty() {
        return None;
    }
    let value = field.value.as_deref()?.parse::<Money>().ok()?;
    let scaled = value.checked_mul(Money::from(scale))?;
    if scaled != scaled.trunc() {
        return None;
    }
    i64::try_from(scaled).ok()
}

fn fixed_u32(field: &Field) -> Option<u32> {
    if !field.fields.is_empty() {
        return None;
    }
    let value = field.value.as_deref()?.parse::<Money>().ok()?;
    if value < Money::ZERO || value != value.trunc() {
        return None;
    }
    let whole = i64::try_from(value).ok()?;
    u32::try_from(whole).ok()
}

fn parse_cooldown_years(field: &Field) -> Result<u32, MechanicIssueReason> {
    if !field.fields.is_empty() {
        return Err(MechanicIssueReason::InvalidCooldown);
    }
    let raw = field
        .value
        .as_deref()
        .ok_or(MechanicIssueReason::InvalidCooldown)?;
    let value = raw
        .parse::<Money>()
        .map_err(|_| MechanicIssueReason::InvalidCooldown)?;
    if value < Money::ZERO {
        return Err(MechanicIssueReason::NegativeCooldown);
    }
    if value != value.trunc() {
        return Err(MechanicIssueReason::InvalidCooldown);
    }
    let whole = i64::try_from(value.trunc()).map_err(|_| MechanicIssueReason::InvalidCooldown)?;
    u32::try_from(whole).map_err(|_| MechanicIssueReason::InvalidCooldown)
}

fn push_invalid(c: &mut Compiler<'_>, key: &str, value: &str) {
    c.diagnostics.push(ScriptDiagnostic::InvalidValue {
        path: c.path.clone(),
        key: key.into(),
        value: value.into(),
    });
}

fn parse_monarch_power(raw: &str) -> Option<MonarchPowerKind> {
    let normalized = raw.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "adm" => Some(MonarchPowerKind::Adm),
        "dip" => Some(MonarchPowerKind::Dip),
        "mil" => Some(MonarchPowerKind::Mil),
        _ => None,
    }
}

fn normalize_trigger(trigger: TriggerExpr) -> TriggerExpr {
    match trigger {
        TriggerExpr::And(terms) if terms.is_empty() => TriggerExpr::Always(true),
        other => other,
    }
}
