// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use ModifierSource as S;

pub(super) fn record(t: &mut Value, sample: Value) {
    t["eligibility"] = json!("有样本");
    t["observation"] = json!("来源明细");
    t["sample"] = sample;
}

// 动乱由专用查询组合文化、宗教和临时修正，不经过普通省级汇总。
pub(super) fn local(
    w: &World,
    p: u32,
    key: augustus_core::ModifierKey,
    date: Option<GameDate>,
) -> Option<augustus_core::ModifierBreakdown> {
    if key == augustus_core::ModifierKey::LocalUnrest {
        w.province_unrest_breakdown(p, date?)
    } else {
        w.province_modifier_breakdown(p, key)
    }
}

pub(super) fn observe(w: &World, b: &Block, f: &Field, date: Option<GameDate>, t: &mut Value) {
    let id = b.name.as_str();
    if t["provider"] == "economy_rules.infrastructure.effects" {
        infrastructure::observe(w, f, date, t);
        return;
    }
    if matches!(id, "occupied" | "under_siege") && f.raw_key == "local_monthly_devastation" {
        let target = w.province_entries().find(|(_, p)| {
            p.kind == augustus_core::ProvinceKind::Land
                && if id == "occupied" {
                    p.owner.is_some() && p.controller.is_some() && p.owner != p.controller
                } else {
                    p.under_siege()
                }
        });
        if let Some((&province, p)) = target {
            t["eligibility"] = json!("有样本");
            t["sample"] = json!({"province":province,"owner":p.owner,"controller":p.controller,"current":w.province_devastation(province)});
            t["observation"] = json!("月初前状态");
        } else {
            t["eligibility"] = json!("无样本");
        }
        return;
    }
    if t["provider"] == "faith_rules.static_income"
        && let Some(date) = date
    {
        t["observation"] = json!("无样本");
        for tag in w.countries().keys() {
            if let Ok(q) = w.faith_monthly_breakdown(tag, date, None)
                && q.kind.income_key() == f.raw_key
                && let Some(row) = q
                    .sources
                    .iter()
                    .find(|row| matches!(&row.source,S::FaithResource{section,kind,religion} if section==id && *kind==q.kind && religion==&q.religion))
            {
                record(
                    t,
                    json!({"country":tag,"source":row.source,"amount_micro":row.amount_micro,"current_micro":q.current_micro,"clipped":q.clipped,"date":date}),
                );
                t["observation"]=json!("信仰月度预览");
                break;
            }
        }
        return;
    }
    if t["provider"] == "celestial_rules.static_modifiers"
        && matches!(f.raw_key.as_str(), "imperial_mandate" | "meritocracy")
    {
        use augustus_core::{CelestialMonth, CelestialSource};
        let rules = &w.script_catalog().celestial_rules;
        if rules.triggered_modifiers.iter().any(|d| d.id == id)
            || rules.projects.iter().any(|(_, d)| d.id == id)
        {
            t["reason"] = json!("天朝账本存在其他同名来源");
            return;
        }
        let source = CelestialSource::Modifier(S::Celestial { id: id.to_owned() });
        let find = |tag: &str, month: CelestialMonth| {
            month
                .sources
                .iter()
                .find(|entry| entry.source == source && Some(entry.rate) == decimal(f))
                .map(|entry| json!({"country":tag,"date":month.date,"entry":entry}))
        };
        let sample = if f.raw_key == "imperial_mandate" {
            w.celestial_emperor()
                .and_then(|tag| find(tag, w.next_mandate_month()?))
        } else {
            w.countries()
                .keys()
                .find_map(|tag| find(tag, w.next_meritocracy_month(tag)?))
        };
        if let Some(sample) = sample {
            record(t, sample);
            t["consumer"] = json!("celestial_income");
        } else {
            t["observation"] = json!("无样本");
        }
        return;
    }
    if matches!(
        t["provider"].as_str(),
        Some("economy_rules.pronoiars_per_hundred" | "economy_rules.soyurghals_per_reputation")
    ) {
        let key = if id == "land_forcelimit" {
            augustus_core::ModifierKey::PronoiaAmountCheckInfluence
        } else {
            augustus_core::ModifierKey::SoyurghalsAmountCheckInfluence
        };
        t["target"] = json!("CompareModifiers");
        t["comparison"] = w
            .country_tags()
            .filter(|tag| w.is_playable_country(tag))
            .find_map(|tag| super::subjects::slot_comparison(w, tag, key))
            .unwrap_or_default();
        return;
    }
    if super::conditions::observe(w, b, f, date, t) {
        return;
    }
    if t["consumer"].is_string() {
        if let Some(date) = date {
            super::quotes::observe(w, id, &f.raw_key, date, t);
        }
        return;
    }
    let Some((key, _)) = f.raw.as_deref().and_then(|v| parse_value(&f.raw_key, v)) else {
        return;
    };
    let matches_source = |s: &S| match s {
        S::GovernmentBasis { id: basis } => {
            id == "devotion" && basis == id && t["provider"] == "faith_rules.passive"
        }
        S::FaithResource { section, .. } => section == id && t["provider"] == "faith_rules.passive",
        S::HreStatus { role } => role == id && t["provider"] == "hre_rules.static_modifiers",
        S::Celestial { id: name } => {
            name == id && t["provider"] == "celestial_rules.static_modifiers"
        }

        S::Tradition { id: name, .. } => {
            name == id && w.script_catalog().tradition_modifiers.contains(id)
        }
        S::GreatPower => id == "is_great_power",
        S::CuriaController => id == "curia_controller",
        S::BoughtIndulgence => id == "bought_indulgence",
        S::Mercantilism => id == "mercantilism",
        S::GoldenEra => id == "in_golden_era",
        S::Absolutism { .. } => id == "absolutism",

        S::Legitimacy => id == "legitimacy",
        S::OverGoverningCapacity => w.administration_rules().penalty_id.as_deref() == Some(id),
        S::TradeCompany { .. } => id == "in_trade_company",
        S::ParliamentSeat { .. } => id == "seat_in_parliament",
        _ => false,
    };
    let search = |scope, detail: augustus_core::ModifierBreakdown| {
        detail
            .entries
            .into_iter()
            .find(|e| e.scope == scope && matches_source(&e.source))
            .map(|e| json!({"source":e.source,"value":e.value}))
    };
    // 不用稳定度、力量投射等共享枚举反推同名键所属的段。
    if matches!(
        id,
        "stability"
            | "negative_stability"
            | "positive_stability"
            | "power_projection"
            | "power_projection_25"
            | "revolution_target"
    ) || t["provider"] == "script_catalog.modifiers"
        && w.governing_penalty_source() != Some(id)
        && !w.script_catalog().tradition_modifiers.contains(id)
    {
        return;
    }
    let sample = if t["scope"] == "Province" {
        w.province_entries().find_map(|(&p, _)| {
            let entry = search(
                ModifierScope::Province,
                w.province_modifier_breakdown(p, key)?,
            )?;
            Some(json!({"province":p,"entry":entry}))
        })
    } else {
        w.countries().keys().find_map(|tag| {
            let entry = search(
                ModifierScope::Country,
                w.country_modifier_breakdown(tag, key)?,
            )?;
            Some(json!({"country":tag,"entry":entry}))
        })
    };
    if let Some(sample) = sample {
        record(t, sample);
    } else {
        t["observation"] = json!("无样本");
    }
}

// 动态附加不改变静态来源的适用资格。必须存在当前实例，省明细中的国家贡献不能代替省贡献。
pub(super) fn timed(w: &World, b: &Block, f: &Field, date: Option<GameDate>, t: &mut Value) {
    let Some(def) = w.script_catalog().modifiers.get(&b.name) else {
        return;
    };
    let Some((key, v)) = f.raw.as_deref().and_then(|v| parse_value(&f.raw_key, v)) else {
        return;
    };
    if def.values.get(&key) != Some(&v)
        || !f.assignment
        || b.fields
            .iter()
            .rev()
            .find(|x| {
                x.raw
                    .as_deref()
                    .and_then(|v| parse_value(&x.raw_key, v))
                    .is_some_and(|y| y.0 == key)
            })
            .map(|x| x.ordinal)
            != Some(f.ordinal)
    {
        return;
    }
    let source = S::TimedModifier { id: b.name.clone() };
    let state = w.script_state();
    let count = |scope, d: augustus_core::ModifierBreakdown| {
        d.entries
            .iter()
            .filter(|e| e.scope == scope && e.source == source && e.value == v)
            .count()
    };
    let country = state.country_modifiers.iter().find_map(|(tag, items)| {
        let item = items.iter().find(|x| x.id == b.name)?;
        let entries = count(
            ModifierScope::Country,
            w.country_modifier_breakdown(tag, key)?,
        );
        Some(json!({"country": tag, "until": item.expires_on, "entries": entries}))
    });
    let province = state.province_modifiers.iter().find_map(|(&p, items)| {
        let item = items.iter().find(|x| x.id == b.name)?;
        let entries = count(ModifierScope::Province, local(w, p, key, date)?);
        Some(json!({"province": p, "until": item.expires_on, "entries": entries}))
    });
    t["timed"] = json!({"country":country,"province":province});
}

pub(super) fn subject(w: &World, b: &Block, f: &Field, t: &mut Value) {
    let Some(super::super::StaticBinding::Settlement(key)) = super::super::binding(b, f) else {
        return;
    };
    let eligible = w
        .countries()
        .keys()
        .filter(|tag| w.subject_nation_kind(tag, key).is_some())
        .count();
    if eligible == 0 {
        t["observation"] = json!("无样本");
    }
    t["eligible_count"] = json!(eligible);
    t["eligibility"] = json!(if eligible == 0 {
        "无样本"
    } else {
        "有合格关系"
    });
}
