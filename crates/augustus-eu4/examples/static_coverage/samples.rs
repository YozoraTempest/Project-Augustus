// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use ModifierSource as S;

fn record(t: &mut Value, sample: Value) {
    t["eligibility"] = json!("有样本");
    t["observation"] = json!("来源明细");
    t["sample"] = sample;
}

// 动乱由专用查询组合文化、宗教和临时修正，不经过普通省级汇总。
fn local(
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
                    .find(|row| matches!(&row.source,S::FaithResource{section,..} if section==id))
            {
                record(
                    t,
                    json!({"country":tag,"source":row.source,"amount_micro":row.amount_micro}),
                );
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
    if t["consumer"].is_string() {
        if let Some(date) = date {
            super::quotes::observe(w, id, &f.raw_key, date, t);
        }
        return;
    }
    let Some((key, _)) = f.raw.as_deref().and_then(|v| parse_value(&f.raw_key, v)) else {
        return;
    };
    if matches!(id, "non_accepted_culture" | "same_culture_group") {
        // 地方税的同名来源是独立的固定平值，不能拿它证明静态系数。
        if key == augustus_core::ModifierKey::LocalTaxModifier {
            return;
        }
        let target = if id == "non_accepted_culture" {
            augustus_core::CultureStatus::OtherGroup
        } else {
            augustus_core::CultureStatus::SameGroup
        };
        if key == augustus_core::ModifierKey::LocalUnrest {
            t["consumer"] = json!("province_unrest_breakdown");
            t["reason"] = json!("文化动乱由专用明细读取");
            if date.is_none() {
                return;
            }
        }
        let mut eligible = false;
        for (&p, _) in w
            .province_entries()
            .filter(|(p, _)| w.culture_status(**p) == Some(target))
        {
            eligible = true;
            if let Some(d) = local(w, p, key, date)
                && let Some(entry) = d.entries.iter().find(|e| {
                    e.scope == ModifierScope::Province
                        && e.source == S::CulturalDifference
                        && Some(e.value) == super::super::parsed(f)
                })
            {
                record(
                    t,
                    json!({"province":p,"source":entry.source,"value":entry.value}),
                );
                return;
            }
        }
        t["eligibility"] = json!(if eligible {
            "符合文化条件"
        } else {
            "无样本"
        });
        t["observation"] = json!(if eligible {
            "未见对应明细"
        } else {
            "无样本"
        });
        return;
    }
    let matches_source = |s: &S| match s {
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
        S::Prestige => id == "prestige",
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

pub(super) fn power(w: &World, b: &Block, out: &Value, date: Option<GameDate>, t: &mut Value) {
    if b.event_collision {
        t["assembly"] = json!("待核");
        t["blocker"] = json!("事件与静态同名");
        return;
    }
    t["provider"] = json!("script_catalog.power_values");
    t["assembly"] = json!("一致");
    t["actual"] = out["amount_micro"].clone();
    t["reason"] = out["status"].clone();
    if out["power_supported"] == false {
        t["blocker"] = out["first_block"].clone();
        return;
    }
    if out["suppressed"] == true {
        t["blocker"] = json!("全局月增受抑制");
    }
    let Some(date) = date else { return };
    let mid = out["mechanic_id"].as_str().unwrap();
    let power = out["power_id"].as_str().unwrap();
    let id = b.name.as_str();
    let kind = w
        .government_rules()
        .resolve_generated_power_key(out["raw_key"].as_str().unwrap())
        .unwrap()
        .kind;
    let capacity = w.governing_penalty_source() == Some(id);
    let automatic = id == "over_extension"
        || ((capacity || w.indexed_tradition_power(id, power))
            && kind == augustus_core::PowerModifierValueKind::Monthly);
    if automatic {
        t["consumer"] = json!("power_monthly_breakdown");
    }
    t["eligibility"] = json!("无合格资源");
    t["observation"] = json!("无样本");
    for tag in w.countries().keys() {
        let Ok(q) = w.power_monthly_breakdown(tag, mid, power, date, None) else {
            continue;
        };
        t["eligibility"] = json!("资源合格，来源未确认");
        if let Some(row) = q.sources.iter().find(|row| {
            row.kind == kind
                && match &row.source {
                    S::Tradition { id: name, .. } | S::TimedModifier { id: name } => name == id,
                    S::Overextension { .. } => id == "over_extension",
                    S::OverGoverningCapacity => capacity,
                    _ => false,
                }
        }) {
            t["consumer"] = json!("power_monthly_breakdown");
            record(
                t,
                json!({"country":tag,"source":row,"frozen":q.held_frozen,"capped":q.capped,"projected_delta":q.monthly_micro}),
            );
            break;
        }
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
