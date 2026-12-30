// SPDX-License-Identifier: GPL-3.0-only
//! 独立表对照。属国类型会把多次引用拍平成一个列表，不能用值反查来源。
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
    let large = b.name == "large_colonial_nation";
    if !large && b.overlord_types.is_empty() {
        return;
    }
    let parsed = f.raw.as_deref().and_then(|v| parse_value(&f.raw_key, v));
    let Some(key) = parsed.or_else(|| parse_value(&f.raw_key, "0")).map(|p| p.0) else {
        return;
    };
    let rows = |values: &[(ModifierKey, ModifierValue)]| {
        values
            .iter()
            .filter(|v| v.0 == key)
            .map(|v| v.1)
            .collect::<Vec<_>>()
    };
    let mut actual = std::collections::BTreeMap::new();
    if large {
        actual.insert(
            "large_colonial_nation",
            rows(&w.colony_rules().large_colonial_modifiers),
        );
    } else {
        for ty in &b.overlord_types {
            if let Some(rules) = w.diplomacy_rules().subject_types.get(ty) {
                actual.insert(ty.as_str(), rows(&rules.modifier_overlord));
            }
        }
    }
    let expected = b
        .fields
        .iter()
        .filter_map(|x| parse_value(&x.raw_key, x.raw.as_deref()?))
        .filter(|v| v.0 == key)
        .map(|v| v.1)
        .collect::<Vec<_>>();
    let exact = actual.len() == if large { 1 } else { b.overlord_types.len() }
        && actual.values().all(|v| *v == expected);
    let reader = Reader {
        order: if large {
            Order::PathBlockAll
        } else {
            Order::LayerBlockAll
        },
        provider: if large {
            "colony_rules.large_colonial_modifiers"
        } else {
            "subject_types.modifier_overlord"
        },
        scope: "Overlord",
        unit: "ModifierValue",
        actual: json!(actual),
        matches: parsed.map(|_| exact),
        endpoint: Some(if large {
            "collect_colony_modifiers"
        } else {
            "collect_subject_overlord_modifiers"
        }),
        blocked: None,
    };
    let mut route =
        json!({"eligibility":"未检查","observation":"未检查","blocker":null,"consumer":null});
    if apply(
        &mut route,
        reader,
        if large { last_path } else { last_layer },
        f.assignment,
    ) {
        use ModifierKey::*;
        route["target"] = json!(match key {
            LandForcelimitFlat | LandForcelimitModifier => Some("country_land_force_limit"),
            NavalForcelimitFlat | NavalForcelimitModifier => Some("country_naval_force_limit"),
            Merchants => Some("merchant_capacity"),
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
            route["blocker"] = json!("未定位影响力终点");
            route["reason"] = json!("可进入宗主汇总，影响力结算待查");
        }
        let value = parsed.unwrap().1;
        let mut count = 0;
        let mut ambiguous = false;
        for subject in w.countries().keys() {
            let d = w.diplomacy();
            let (owner, ty) = if let Some(tie) = d.subject(subject) {
                if large && tie.kind != SubjectKind::Colony {
                    continue;
                }
                (tie.overlord.as_str(), tie.script_type_id())
            } else if !large && let Some(owner) = d.tributary_overlord(subject) {
                (owner, "tributary_state")
            } else {
                continue;
            };
            if !large && !actual.contains_key(ty) {
                continue;
            }
            let Some(q) = w.country_modifier_breakdown(owner, key) else {
                continue;
            };
            let mut matches = q.entries.iter().filter(|e| {
                e.scope == ModifierScope::Country
                    && match &e.source {
                        ModifierSource::LargeColonialNation { colony_tag } => {
                            large && colony_tag == subject
                        }
                        ModifierSource::SubjectStatus { kind } => {
                            !large && w.diplomacy_rules().subject_types[ty].kind == *kind
                        }
                        _ => false,
                    }
            });
            let first = matches.next();
            if large && first.is_none() {
                continue;
            }
            count += 1;
            if matches.next().is_some() || expected.len() != 1 {
                ambiguous = true;
            } else if let Some(entry) = first
                && entry.value == value
                && route["sample"].is_null()
            {
                route["sample"] = json!({"country":owner,"subject":subject,"type":ty,"value":value,"source":entry.source});
                route["observation"] = json!("来源明细");
                route["sample"]["result"] = match key {
                    LandForcelimitFlat | LandForcelimitModifier => {
                        json!(w.country_land_force_limit(owner))
                    }
                    NavalForcelimitFlat | NavalForcelimitModifier => {
                        json!(w.country_naval_force_limit(owner))
                    }
                    Merchants => json!(w.merchant_capacity(owner)),
                    _ => Value::Null,
                };
            }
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
    } else if route["assembly"] == "不一致" && actual.values().any(|v| v.len() > expected.len())
    {
        route["assembly"] = json!("待核");
        route["reason"] = json!("同键存在多个贡献，无法分离扁平表");
    }
    if t["provider"].is_null() || t["scope"] == "Script" {
        *t = route;
    } else {
        t["overlord"] = route;
    }
}
