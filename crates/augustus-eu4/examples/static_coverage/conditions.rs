// SPDX-License-Identifier: GPL-3.0-only
//! 专用分量只查本次开局。共享枚举有多个候选时保留歧义。
use super::super::{StaticBinding, binding, parsed};
use super::*;
use ModifierSource as S;
use augustus_core::{CultureStatus, ModifierKey as K, court::Role};

pub(super) fn observe(
    w: &World,
    b: &Block,
    f: &Field,
    date: Option<GameDate>,
    t: &mut Value,
) -> bool {
    let id = b.name.as_str();
    let Some(StaticBinding::Modifier(key)) = binding(b, f) else {
        return false;
    };
    if super::super::scope(b) == ModifierScope::Province {
        province(w, id, f, key, date, t);
        return true;
    }
    let catalog = w.script_catalog();
    let (endpoint, precision) = match id {
        "base_values" if key == K::MonthlyHeirClaimIncrease => (
            "collect_country_rule_modifiers",
            "每月平值，个人保留微点余量",
        ),
        "base_values"
            if matches!(
                key,
                K::Diplomats
                    | K::PrestigeDecay
                    | K::DiplomaticUpkeep
                    | K::AdvisorPool
                    | K::ColonistPlacementChance
                    | K::FreeLeaderPool
                    | K::YearlyRepublicanTradition
                    | K::YearlyHordeUnity
                    | K::YearlyDevotion
                    | K::GoverningCapacity
                    | K::ArtilleryLevelsAvailableVsFort
                    | K::CavToInfRatio
            ) && w.economy_rules().base_modifiers.contains_key(&key) =>
        {
            t["reader_origin"] = json!("工具识别");
            ("collect_country_rule_modifiers", "全局基础值，账户资格另判")
        }
        "peace"
            if matches!(
                key,
                K::WarExhaustion | K::GlobalAutonomy | K::GlobalInstitutionSpread
            ) && w.economy_rules().peace_modifiers.contains_key(&key) =>
        {
            t["reader_origin"] = json!("工具识别");
            ("collect_politics_country_modifiers", "和平时适用")
        }
        "bankruptcy" => ("collect_country_rule_modifiers", "有效期内固定贡献"),
        "over_extension" => (
            "collect_politics_country_modifiers",
            "平值按过扩比例，千分率向零截断",
        ),
        "prestige" => (
            "collect_politics_country_modifiers",
            "平值按威望比例，千分率向零截断",
        ),
        "corruption" => (
            "collect_celestial_modifiers",
            "平值按腐败比例，千分率就近取整",
        ),
        "stability" | "negative_stability" | "positive_stability" => {
            ("collect_politics_country_modifiers", "有符号稳定度")
        }
        _ if catalog.tradition_modifiers.contains(id) => {
            ("collect_tradition_modifiers", "传统千分率向零截断")
        }
        _ => return false,
    };
    t["consumer"] = json!(endpoint);
    t["precision"] = json!(precision);
    t["reason"] = json!("已定位来源读取，未验证最终结算");
    let loyalty = augustus_eu4::world::static_modifiers::loyalty_key(&f.raw_key) == Some(key);
    if loyalty {
        t["target"] = json!("estate_loyalty_equilibrium_milli");
    }
    if key == K::MonthlyHeirClaimIncrease {
        t["target"] = json!("accrue_heir_claim");
    }
    if key == K::MercenaryCost {
        t["target"] = json!("quote_mercenary（新签约）");
    }
    let scope = if id == "base_values" {
        ModifierScope::Global
    } else {
        ModifierScope::Country
    };
    let mut ambiguous = false;
    for tag in w.countries().keys() {
        let Some(detail) = w.country_modifier_breakdown(tag, key) else {
            continue;
        };
        let mut entries = detail.entries.iter().filter(|e| {
            e.scope == scope
                && match &e.source {
                    S::BaseRule => id == "base_values",
                    S::PeaceStatus => id == "peace",
                    S::Prestige => id == "prestige",
                    S::Celestial { id: name } => name == id && id == "corruption",
                    S::Tradition { id: name, .. } => name == id,
                    S::Bankruptcy => id == "bankruptcy",
                    S::Overextension { .. } => id == "over_extension",
                    S::Stability { level } => {
                        id == "stability"
                            || (id == "positive_stability" && *level > 0)
                            || (id == "negative_stability" && *level < 0)
                    }
                    _ => false,
                }
        });
        let Some(entry) = entries.next() else {
            continue;
        };
        if entries.next().is_some() {
            ambiguous = true;
            continue;
        }
        let mut sample = json!({"country":tag,"source":entry.source,"value":entry.value,
            "total_permille":detail.permille_total,"total_flat":detail.flat_total});
        if key == K::MonthlyHeirClaimIncrease
            && let Some(person) = w.officeholder(tag, Role::Heir)
            && person.office.claim.is_some()
        {
            sample["heir"] = json!({"claim":person.office.claim,"remainder_micro":person.office.claim_remainder_micro});
        }
        if loyalty && let Some(date) = date {
            for row in w.estate_outliner_rows(tag, date) {
                if let Some(bonus) = row
                    .loyalty_breakdown
                    .iter()
                    .find(|x| x.desc_key == f.raw_key)
                {
                    sample["estate"] = json!({
                        "id": row.estate_id, "bonus_milli": bonus.value_milli,
                        "equilibrium_milli": row.loyalty_equilibrium_milli,
                    });
                    break;
                }
            }
        }
        if key == K::MercenaryCost {
            sample["inflation_entries"] = json!(
                detail
                    .entries
                    .iter()
                    .filter(|e| e.source == S::Inflation)
                    .map(|e| e.value)
                    .collect::<Vec<_>>()
            );
        }
        let has_target = (!loyalty || sample.get("estate").is_some())
            && (key != K::MonthlyHeirClaimIncrease || sample.get("heir").is_some());
        if has_target || t["sample"].is_null() {
            samples::record(t, sample);
        }
        if has_target {
            return true;
        }
    }
    if t["sample"].is_null() {
        t["observation"] = json!(if ambiguous {
            "同源分量无法区分"
        } else {
            "无样本"
        });
    }
    true
}

fn province(w: &World, id: &str, f: &Field, key: K, date: Option<GameDate>, t: &mut Value) {
    let religious = matches!(id, "tolerance" | "intolerance");
    t["consumer"] = json!(match key {
        K::LocalUnrest => "province_unrest_breakdown",
        K::LocalTaxModifier => "province_annual_tax",
        K::GoodsProducedModifier => "province_goods_output",
        K::LocalSailorsModifier => "province_sailors",
        K::LocalManpowerModifier => "地方人力容量",
        K::GlobalMissionaryStrength => "missionary_strength",
        _ => return,
    });
    t["reason"] = json!("已定位地方读取，未验证实收");
    if key == K::LocalUnrest && date.is_none() {
        return;
    }
    let mut eligible = false;
    for (&p, province) in w.province_entries() {
        if !w.is_city(p) || (key == K::LocalSailorsModifier && w.port_sea(p).is_none()) {
            continue;
        }
        let qualifies = match id {
            "tolerance" => w.province_tolerance(p).is_some_and(|x| x > Money::ZERO),
            "intolerance" => w.province_tolerance(p).is_some_and(|x| x < Money::ZERO),
            "same_culture_group" => w.culture_status(p) == Some(CultureStatus::SameGroup),
            "non_accepted_culture" => w.culture_status(p) == Some(CultureStatus::OtherGroup),
            "non_accepted_culture_republic" => {
                w.culture_status(p) == Some(CultureStatus::OtherGroup)
                    && province
                        .owner
                        .as_deref()
                        .and_then(|tag| w.government(tag))
                        .is_some_and(|g| g.kind == "republic")
            }
            _ => false,
        };
        if !qualifies {
            continue;
        }
        eligible = true;
        let Some(d) = samples::local(w, p, key, date) else {
            continue;
        };
        let mut entries = d.entries.iter().filter(|e| {
            e.scope == ModifierScope::Province
                && if religious {
                    e.source == S::ReligiousIntolerance
                } else {
                    e.source == S::CulturalDifference && Some(e.value) == parsed(f)
                }
        });
        let Some(entry) = entries.next() else {
            continue;
        };
        if entries.next().is_some() {
            t["observation"] = json!("同源分量无法区分");
            continue;
        }
        let mut sample =
            json!({"province":p,"owner":province.owner,"source":entry.source,"value":entry.value});
        if religious {
            sample["tolerance"] = json!(w.province_tolerance(p));
        }
        match key {
            K::LocalSailorsModifier => sample["capacity"] = json!(w.province_sailors(p)),
            K::LocalTaxModifier => sample["annual_tax"] = json!(w.province_annual_tax(p)),
            K::GoodsProducedModifier => sample["goods"] = json!(w.province_goods_output(p)),
            K::LocalUnrest => sample["unrest"] = json!(d.flat_total),
            _ => {}
        }
        samples::record(t, sample);
        return;
    }
    t["eligibility"] = json!(if eligible {
        "符合地方条件"
    } else {
        "无样本"
    });
    if t["observation"] == "未检查" {
        t["observation"] = json!(if eligible {
            "未见对应明细"
        } else {
            "无样本"
        });
    }
}

// 容忍取真实省份和当前所有者。净值还可能含处罚，不能靠国家明细重算。
pub(super) fn capacity(w: &World, f: &Field, t: &mut Value) {
    let heathen = f.raw_key == "tolerance_of_heathens_capacity";
    let (raw, limit) = if heathen {
        (K::ToleranceHeathen, K::ToleranceOfHeathensCapacity)
    } else {
        (K::ToleranceHeretic, K::ToleranceOfHereticsCapacity)
    };
    t["consumer"] = json!("province_tolerance");
    t["eligibility"] = json!("无匹配省份");
    t["observation"] = json!("无样本");
    t["reason"] = json!("按现任所有者国教和省份宗教组查询，未执行月结");
    for (&id, p) in w.province_entries() {
        let Some((owner, local)) = p.owner.as_deref().zip(p.religion.as_deref()) else {
            continue;
        };
        let Some(state) = w.country(owner).and_then(|c| c.religion.as_deref()) else {
            continue;
        };
        let Some((a, b)) = w
            .state_faith(owner)
            .zip(w.religion_rules().faiths.get(local))
        else {
            continue;
        };
        if state == local || (a.group != b.group) != heathen {
            continue;
        }
        let (Some(q), Some(c), Some(result)) = (
            w.province_modifier_breakdown(id, raw),
            w.country_modifier_breakdown(owner, limit),
            w.province_tolerance(id),
        ) else {
            continue;
        };
        t["eligibility"] = json!("有匹配省份");
        t["observation"] = json!("省份容忍");
        t["sample"] = json!({"country":owner,"province":id,"state_faith":state,"local_faith":local,"before_penalty":q.flat_total,"capacity":c.flat_total,"result":result});
        if result == c.flat_total && q.flat_total > result {
            break;
        }
    }
}
