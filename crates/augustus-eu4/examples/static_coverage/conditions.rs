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
    if t["provider"] == "economy_rules.local_yields"
        || t["provider"]
            .as_str()
            .is_some_and(|p| p.starts_with("military_rules.war_costs."))
    {
        if let Some(StaticBinding::Modifier(key) | StaticBinding::Settlement(key)) = binding(b, f) {
            military_and_yields(w, id, key, date, t);
        }
        return true;
    }
    let Some(StaticBinding::Modifier(key)) = binding(b, f) else {
        return false;
    };
    if super::super::scope(b) == ModifierScope::Province {
        province(w, id, f, key, date, t);
        return true;
    }
    let catalog = w.script_catalog();
    let (endpoint, precision) = match id {
        "base_values"
            if key == K::HasMarines && w.economy_rules().base_modifiers.contains_key(&key) =>
        {
            t["reader_origin"] = json!("工具识别");
            t["requires"] =
                json!("有征募合同且比例非正时检查许可，文化也可授权。正比例独立给出配额");
            use augustus_core::revolution::guard::RegimentClass;
            if w.guard_rules()
                .special_construction
                .contains_key(RegimentClass::Marine.id())
            {
                t["consumption"] = json!("许可条件");
            } else {
                t["blocker"] = json!("当前规则没有海军陆战队征募合同");
            }
            (
                "special_regiment_quota",
                "许可不增加名额，容量按比例向下取整",
            )
        }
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
        if key == K::HasMarines {
            use augustus_core::revolution::guard::RegimentClass;
            sample["fraction"] = json!(
                w.country_modifier_breakdown(tag, K::AllowedMarineFraction)
                    .map(|d| d.flat_total)
            );
            sample["quota"] = json!(w.special_regiment_quota(tag, RegimentClass::Marine).map(
                |q| json!({"cap":q.cap,"free":q.free(),"serving":q.serving,"queued":q.queued})
            ));
        }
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

// 取生产汇总中同一来源的分量。税款按控制者计，核心和库存按省主计。
fn military_and_yields(w: &World, id: &str, key: K, date: Option<GameDate>, t: &mut Value) {
    t["observation"] = json!("无样本");
    t["eligibility"] = json!("未见合格来源");
    if matches!(id, "total_blockaded" | "war_taxes") {
        let taxes = id == "war_taxes";
        let source = if taxes {
            S::WarTaxes
        } else {
            S::TotalBlockaded
        };
        t["requires"] = json!(if taxes {
            "已启用且正在参战，月初另检查军点"
        } else {
            "受封锁海岸占比为正"
        });
        for tag in w.country_tags() {
            if (taxes && !w.war_taxes_active(tag)) || (!taxes && w.total_blockaded(tag).is_zero()) {
                continue;
            }
            let Some(q) = w.country_modifier_breakdown(tag, key) else {
                continue;
            };
            let Some(e) = q.entries.iter().find(|e| e.source == source) else {
                continue;
            };
            let mut sample = json!({"country":tag,"source":source,"value":e.value,"total_blockaded":w.total_blockaded(tag)});
            if taxes {
                sample["active"] = json!(w.war_taxes_active(tag));
                sample["mil_due"] = json!(w.war_taxes_due(tag));
                sample["budget"] = json!(
                    w.country_monthly_budget(tag)
                        .map(|m| json!({"army":m.army_maintenance,"navy":m.naval_maintenance}))
                );
                t["consumption"] = json!("预览");
            }
            samples::record(t, sample);
            break;
        }
        return;
    }
    let source = match (id, key) {
        ("capital_city", _) => S::CapitalCity,
        ("city", K::GarrisonGrowth) => S::City,
        ("manpower", K::GarrisonGrowth) => S::BaseManpower,
        ("blockaded", _) => S::Blockaded,
        _ => S::LocalYield {
            source: augustus_eu4::world::static_modifiers::yield_source(id).unwrap(),
        },
    };
    t["requires"] = json!(match source {
        S::CapitalCity => "省主首都，建筑等级另计",
        S::City | S::BaseManpower => "城市或基础人力，补员另查堡垒、控制、围城和停用",
        S::Blockaded => "当前封锁覆盖率为正",
        _ if id == "active_missionary" => "当前传教任务，取消或失效时撤销",
        _ if id == "unrest" => "只按当前正动乱计入税率或新订单工期",
        _ if id == "national_defense" => "省主参加防御战，拥有核心且省份与主流文化同组",
        _ if id == "development_scaled" => "按当前总发展度分档计价",
        _ if id == "provincial_production_size" => "按基础生产计入新船工期",
        _ if id == "port" => "港口城市",
        _ if id == "provincial_tax_income" => "按当前城市税基",
        _ => "有效城市，按省主州与核心等级计入，水手另需港口",
    });
    t["declared_source"] = json!(source);
    for (&p, province) in w.province_entries() {
        let Some(tag) = province.owner.as_deref() else {
            continue;
        };
        if (matches!(key, K::LocalSailorsModifier | K::ShipRecruitSpeed) && w.port_sea(p).is_none())
            || (source == S::Blockaded && w.blockade_coverage(p).is_zero())
        {
            continue;
        }
        let Some(q) = samples::local(w, p, key, date) else {
            continue;
        };
        let Some(e) = q.entries.iter().find(|e| e.source == source) else {
            continue;
        };
        let mut sample = json!({"province":p,"owner":tag,"controller":province.controller,
            "tax_country":w.province_tax_country(p),"grade":w.core_grade(tag,p),
            "land":format!("{:?}",w.land_status(tag,p)), "source":source,"value":e.value,
            "effective_autonomy_milli": w.province_effective_autonomy_milli(p)});
        sample["result"] = match key {
            K::LocalUnrest => json!(date.and_then(|d| w.province_unrest(p, d))),
            K::LocalDevelopmentCost => json!(
                w.quote_develop_province(tag, p, augustus_core::DevelopmentKind::Tax)
                    .ok()
            ),
            K::RegimentRecruitSpeed => {
                json!(w.recruitment_terms(p, augustus_core::UnitKind::Infantry).1)
            }
            K::ShipRecruitSpeed => json!(
                w.ship_model(tag, augustus_core::ShipKind::Light)
                    .and_then(|model| w.ship_build_days(tag, model, Some(p)))
            ),
            K::LocalTaxModifier => {
                json!({"annual":w.province_annual_tax(p),"monthly":w.province_monthly_tax(p)})
            }
            K::LocalManpowerModifier => {
                json!({"province":w.province_manpower(p),"national_recovery":w.country_manpower(tag).map(|m|m.monthly_recovery)})
            }
            K::LocalSailorsModifier => json!(w.province_sailors(p)),
            K::MinLocalAutonomy => json!(w.province_effective_autonomy_milli(p)),
            K::GlobalMissionaryStrength => json!(
                w.missionary_strength(tag, p)
                    .map(|(d, _, _)| d.permille_total)
            ),
            K::FortLevel | K::GarrisonGrowth => {
                json!({"building_levels":w.building_fort_levels(p),"level":w.province_fort_level(p),"growth":w.garrison_growth_rate(p),"garrison":w.province_garrison(p),"cap":w.province_garrison_cap(p)})
            }
            _ => Value::Null,
        };
        if source == S::Blockaded {
            sample["coverage"] = json!(w.blockade_coverage(p));
        }
        samples::record(t, sample);
        break;
    }
}
