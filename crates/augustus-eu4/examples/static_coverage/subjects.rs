// SPDX-License-Identifier: GPL-3.0-only
//! 双侧命名段分别核对。只有整对缺失时，宗主才会读取旧表。
use super::*;
use augustus_core::{ModifierKey, SubjectKind};

pub(super) fn observe(
    w: &World,
    b: &Block,
    f: &Field,
    last_layer: bool,
    last_path: bool,
    t: &mut Value,
) {
    if b.overlord_types.is_empty() && b.subject_types.is_empty() {
        return;
    }
    let parsed = f.raw.as_deref().and_then(|v| parse_value(&f.raw_key, v));
    // 非法标量不能覆盖此前有效的别名。仅借用解析器识别键，不能把非法值当作零。
    let Some((key, _)) = parsed.or_else(|| parse_value(&f.raw_key, "0")) else {
        return;
    };
    let winner = last_layer
        && !b.fields.iter().any(|other| {
            other.ordinal > f.ordinal
                && other.assignment
                && other
                    .raw
                    .as_deref()
                    .and_then(|v| parse_value(&other.raw_key, v))
                    .is_some_and(|(k, _)| k == key)
        });
    for (owner, types) in [(true, &b.overlord_types), (false, &b.subject_types)] {
        let (current, old): (Vec<_>, Vec<_>) = types
            .iter()
            .map(String::as_str)
            .partition(|ty| w.economy_rules().subject_benefits.contains_key(*ty));
        for (legacy, types) in [(false, current), (true, old)] {
            if types.is_empty() {
                continue;
            }
            let large = owner && b.name == "large_colonial_nation";
            let mut actual = std::collections::BTreeMap::new();
            for &ty in &types {
                let values = if let Some(pair) = w.economy_rules().subject_benefits.get(ty) {
                    let side = if owner { &pair.overlord } else { &pair.subject };
                    side.get(&b.name)
                        .and_then(|bonus| bonus.values.get(&key))
                        .copied()
                        .into_iter()
                        .collect::<Vec<_>>()
                } else if owner {
                    let rows = if large {
                        w.colony_rules().large_colonial_modifiers.as_slice()
                    } else {
                        w.diplomacy_rules()
                            .subject_types
                            .get(ty)
                            .map_or(&[][..], |r| r.modifier_overlord.as_slice())
                    };
                    rows.iter()
                        .filter_map(|&(k, v)| (k == key).then_some(v))
                        .collect()
                } else {
                    vec![]
                };
                actual.insert(ty, values);
            }
            let (provider, endpoint, order, selected) = match (legacy, owner, large) {
                (false, true, _) => (
                    "economy_rules.subject_benefits.overlord",
                    "collect_subject_overlord_modifiers",
                    Order::LayerBlockLastMapped,
                    winner,
                ),
                (false, false, _) => (
                    "economy_rules.subject_benefits.subject",
                    "collect_subject_benefits",
                    Order::LayerBlockLastMapped,
                    winner,
                ),
                (true, true, true) => (
                    "colony_rules.large_colonial_modifiers",
                    "collect_colony_modifiers",
                    Order::PathBlockAll,
                    last_path,
                ),
                (true, true, false) => (
                    "subject_types.modifier_overlord",
                    "collect_subject_overlord_modifiers",
                    Order::LayerBlockLastMapped,
                    winner,
                ),
                (true, false, _) => (
                    "economy_rules.subject_benefits.subject",
                    "collect_subject_benefits",
                    Order::LayerBlockLastMapped,
                    winner,
                ),
            };
            let reader = Reader {
                order,
                provider,
                scope: if owner { "Overlord" } else { "Subject" },
                unit: "ModifierValue",
                actual: json!(actual),
                matches: parsed
                    .map(|(_, value)| actual.values().all(|vals| vals.as_slice() == [value])),
                endpoint: Some(endpoint),
                blocked: None,
            };
            let mut route = json!({"eligibility":"未检查","observation":"未检查","blocker":null,"consumer":null,"settlement":"未执行","fallback":legacy&&owner});
            if apply(&mut route, reader, selected, f.assignment)
                && let Some((_, value)) = parsed
            {
                samples(w, &b.name, key, value, &types, owner, &mut route);
            } else if route["assembly"] == "值非法" {
                route["selection"] = json!("跳过");
                route["reason"] = json!("命名奖励忽略非法值，先前有效的同键赋值仍可保留");
            } else if legacy
                && owner
                && route["assembly"] == "不一致"
                && actual.values().any(|vals| vals.len() > 1)
            {
                route["assembly"] = json!("待核");
                route["reason"] = json!("同键存在多个贡献，无法分离扁平表");
            }
            if t["provider"].is_null() || t["scope"] == "Script" {
                *t = route;
            } else {
                let name = match (owner, legacy) {
                    (true, false) => "overlord",
                    (false, false) => "subject",
                    (true, true) => "overlord_fallback",
                    (false, true) => "subject_missing",
                };
                summarize(&mut route, &Value::Null);
                t[name] = route;
            }
        }
    }
}

fn samples(
    w: &World,
    name: &str,
    key: ModifierKey,
    value: ModifierValue,
    types: &[&str],
    owner_side: bool,
    route: &mut Value,
) {
    let large = owner_side && name == "large_colonial_nation";
    let legacy = route["fallback"] == true;
    use ModifierKey::*;
    route["target"] = json!(match key {
        LandForcelimitFlat | LandForcelimitModifier => Some("country_land_force_limit"),
        NavalForcelimitFlat | NavalForcelimitModifier => Some("country_naval_force_limit"),
        Merchants => Some("merchant_capacity"),
        GlobalManpowerModifier | ManpowerRecoverySpeed => Some("country_manpower"),
        LandMaintenanceModifier
        | NavalMaintenanceModifier
        | FortMaintenanceModifier
        | GlobalTaxIncome => Some("country_monthly_budget"),
        GlobalTradePower => Some("trade/ledger"),
        GlobalTariffs => Some("subject_tariff_rate"),
        GoodsProducedModifier => Some("goods_output"),
        NoblesLoyaltyModifier => Some("estate_loyalty_equilibrium_milli"),
        _ => None,
    });
    if matches!(
        key,
        PronoiaAmountCheckInfluence | SoyurghalsAmountCheckInfluence
    ) {
        route["target"] = json!("CompareModifiers");
        route["reason"] =
            json!("导出当前接收方全国总量按微点比较，合格关系数、名额条件与任务完成分别判断");
    }

    let mut count = 0;
    let mut ambiguous = false;
    for subject in w.countries().keys() {
        let d = w.diplomacy();
        let (owner, ty) = if let Some(tie) = d.subject(subject) {
            if legacy && large && tie.kind != SubjectKind::Colony {
                continue;
            }
            (tie.overlord.as_str(), tie.script_type_id())
        } else if !(large && legacy)
            && let Some(owner) = d.tributary_overlord(subject)
        {
            (owner, "tributary_state")
        } else {
            continue;
        };
        if !types.contains(&ty) || (!legacy && !w.subject_benefit_active(subject, owner_side, name))
        {
            continue;
        }
        let receiver = if owner_side { owner } else { subject.as_str() };
        let Some(q) = w.country_modifier_breakdown(receiver, key) else {
            continue;
        };
        let mut matches = q.entries.iter().filter(|e| {
            e.scope == ModifierScope::Country
                && match &e.source {
                    ModifierSource::LargeColonialNation { colony_tag } => {
                        large && colony_tag == subject
                    }
                    ModifierSource::SubjectStatus { kind } => {
                        !large && w.subject_rules(subject).is_some_and(|r| r.kind == *kind)
                    }
                    _ => false,
                }
        });
        let first = matches.next();
        if legacy && first.is_none() {
            continue;
        }
        count += 1;
        if route["relation"].is_null() {
            route["relation"] =
                json!({"country":receiver,"owner":owner,"subject":subject,"type":ty});
        }
        if matches.next().is_some() {
            ambiguous = true;
        } else if let Some(entry) = first
            && entry.value == value
            && route["sample"].is_null()
        {
            route["sample"] = json!({"country":receiver,"owner":owner,"subject":subject,"type":ty,"value":value,"source":entry.source});
            route["observation"] = json!("来源明细");
            route["sample"]["result"] = match key {
                LandForcelimitFlat | LandForcelimitModifier => {
                    json!(w.country_land_force_limit(receiver))
                }
                NavalForcelimitFlat | NavalForcelimitModifier => {
                    json!(w.country_naval_force_limit(receiver))
                }
                Merchants => json!(w.merchant_capacity(receiver)),
                GlobalManpowerModifier | ManpowerRecoverySpeed => {
                    json!(w.country_manpower(receiver).map(
                        |m| json!({"capacity":m.capacity,"monthly_recovery":m.monthly_recovery})
                    ))
                }
                LandMaintenanceModifier
                | NavalMaintenanceModifier
                | FortMaintenanceModifier
                | GlobalTaxIncome => {
                    route["consumption"] = json!("预览");
                    json!(w.country_monthly_budget(receiver).map(|budget| match key {
                        LandMaintenanceModifier => budget.army_maintenance,
                        NavalMaintenanceModifier => budget.naval_maintenance,
                        FortMaintenanceModifier => budget.fort_maintenance,
                        _ => budget.tax,
                    }))
                }
                _ => Value::Null,
            };
        }
    }
    if let Some(tag) = route["relation"]["country"].as_str()
        && let Some(comparison) = slot_comparison(w, tag, key)
    {
        route["comparison"] = comparison;
    }
    route["eligible_count"] = json!(count);
    route["eligibility"] = json!(if count > 0 {
        "有合格关系"
    } else {
        "无合格关系"
    });
    if route["sample"].is_null() {
        route["observation"] = json!(if ambiguous {
            "同类明细无法区分"
        } else {
            "无样本"
        });
    }
}

pub(super) fn slot_comparison(w: &World, tag: &str, key: ModifierKey) -> Option<Value> {
    use ModifierKey::*;
    let cap = match key {
        PronoiaAmountCheckInfluence => NumOfPronoiars,
        SoyurghalsAmountCheckInfluence => NumOfSoyurghals,
        _ => return None,
    };
    let (used, limit, reached) = w.compare_modifier_inputs(tag, key, cap)?;
    Some(
        json!({"country":tag,"left":key,"right":cap,"used_micro":used,"limit_micro":limit,"used_ge_limit":reached}),
    )
}
