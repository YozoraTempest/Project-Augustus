// SPDX-License-Identifier: GPL-3.0-only
//! 在核过装配的记录上补充入口。只看同一提供者可到达的读取路径。
use super::*;

pub(super) fn annotate(b: &Block, f: &Field, t: &mut Value) {
    let id = b.name.as_str();
    let k = f.raw_key.as_str();
    if matches!(k, "unjustified_demands" | "stability_cost_to_declare_war")
        && t["assembly"] == "一致"
    {
        let peace = k == "unjustified_demands";
        t["payment"] = json!(if peace {
            "和谈受益国外交点"
        } else {
            "宣战方稳定度"
        });
        if t["provider"] == "revolution.target_modifiers" {
            t["aggregate_reader"] = json!("collect_age_modifiers");
            t["requires"] = json!("当前革命目标，非正当要求");
        }
        if t["blocker"].is_null() {
            t["consumer"] = json!(if peace {
                "quote_peace / quote_peace_treaty"
            } else {
                "quote_declaration"
            });
            t["reader_origin"] = json!("玩法接入");
            t["reason"] = json!("报价由当前战争、对象和有效修正决定，未执行命令");
        }
        return;
    }
    let provider = t["provider"].as_str().unwrap_or_default();
    let gameplay = matches!(
        provider,
        "economy_rules.weather.effects"
            | "state_maintenance_rules.capital_state"
            | "institution_rules.knowledge_sharing"
    ) || provider.starts_with("military_rules.war_costs.")
        || provider.starts_with("guard_rules.unit_effects")
        || matches!(
            provider,
            "economy_rules.infrastructure.effects"
                | "construction_rules.city_manufactories"
                | "economy_rules.local_yields"
                | "economy_rules.pronoiars_per_hundred"
                | "economy_rules.soyurghals_per_reputation"
        )
        || t["country_basis"].is_string()
        || (t["country_power"] == true && matches!(id, "ruler_adm" | "ruler_dip" | "ruler_mil"))
        || t["target"] == "CompareModifiers"
        || t["target"] == "privateer_weights"
        || (id == "privateering" && provider == "script_catalog.political_rates")
        || matches!(
            provider,
            "colony_rules.climate_growth"
                | "rebel_rules.unrest_per_year"
                | "rebel_rules.unrest_per_suppression"
                | "age_rules.golden_era_zeal_milli"
        );
    let extra = match (provider, id) {
        ("parliament_rules.seat_modifiers", _)
            if matches!(
                k,
                "local_tax_modifier"
                    | "local_production_efficiency"
                    | "local_sailors_modifier"
                    | "local_manpower_modifier"
            ) =>
        {
            Some(("collect_seat_modifiers", "省主席位，税与生产另查收税方"))
        }
        ("age_rules.golden_era_modifiers", _) => {
            Some(("collect_age_modifiers", "黄金时代有效期内"))
        }
        ("age_rules.absolutism_modifiers", _) => {
            Some(("collect_age_modifiers", "专制生效且未改用革命热情"))
        }
        ("revolution.target_modifiers", _) => Some(("collect_age_modifiers", "当前革命目标")),
        ("great_powers.modifiers", _) => Some(("collect_great_power_modifiers", "列强资格")),
        ("rivalry_rules.proportional", _) => {
            Some(("collect_rival_modifiers", "力量投射非零，按点数折算"))
        }
        ("rivalry_rules.threshold25", _) => Some(("collect_rival_modifiers", "力量投射至少 25")),
        ("papacy_rules.curia_controller_modifiers", _) => {
            Some(("collect_papal_modifiers", "教廷控制者"))
        }
        ("papacy_rules.bought_indulgence_modifiers", _) => {
            Some(("collect_papal_modifiers", "赎罪券未过期"))
        }
        ("hre_rules.static_modifiers", "free_city_in_hre" | "member_in_hre") => {
            Some(("collect_imperial_modifiers", "帝国有效且角色匹配"))
        }
        (
            "faith_rules.passive",
            "positive_piety" | "negative_piety" | "karma_too_high" | "karma_too_low"
            | "karma_just_right" | "devotion" | "high_harmony" | "low_harmony",
        ) => Some((
            "collect_faith_resource_modifiers",
            "有效宗教资源与对应档位，奉献度取神权政体余额",
        )),
        ("economy_rules", "legitimacy")
        | ("economy_rules.mercantilism_modifiers", "mercantilism") => {
            Some(("collect_politics_country_modifiers", "按国家当前点数折算"))
        }
        (
            "celestial_rules.static_modifiers",
            "base_values"
            | "bankruptcy"
            | "corruption"
            | "positive_mandate"
            | "negative_mandate"
            | "meritocracy"
            | "low_meritocracy"
            | "over_extension"
            | "inverse_religious_unity",
        ) => Some((
            if matches!(k, "imperial_mandate" | "meritocracy") {
                "celestial_income"
            } else {
                "collect_celestial_modifiers"
            },
            "对应账户或来源索引可用，按 celestial_scale 取正基数",
        )),
        ("trade_company_rules.member_modifiers", _) => {
            Some(("collect_company_modifiers", "有效贸易公司成员省"))
        }
        ("script_catalog.modifiers", "accepted_culture_demoted") if k == "local_unrest" => Some((
            "province_unrest_breakdown",
            "撤销接纳文化产生的省级限时实例",
        )),
        _ => None,
    };
    let recognition = matches!(
        provider,
        "campaign_rules.modifiers" | "script_catalog.port_permits"
    ) || (provider == "script_catalog.political_rates"
        && k.ends_with("_influence")
        && !matches!(id, "army_tradition" | "navy_tradition" | "over_extension"))
        || (provider == "script_catalog.power_values"
            && matches!(id, "trade_company_strong" | "merchants_slandered"));
    let mut added = false;
    if let Some((reader, requires)) = extra {
        t["requires"] = json!(requires);
        if t["assembly"] == "一致" && t["consumer"].is_null() {
            t["consumer"] = json!(reader);
            t["reason"] = json!("已定位条件读取，未验证最终结算");
            added = true;
        }
    }
    if t["assembly"] == "一致" && t["consumer"].is_string() && t["blocker"].is_null() {
        t["reader_origin"] = json!(if gameplay {
            "玩法接入"
        } else if recognition || added || t["reader_origin"] == "工具识别" {
            "工具识别"
        } else if t["reader_origin"] == "当前状态" {
            "当前状态"
        } else {
            "既有入口"
        });
    }
}

pub(super) fn local(w: &World, b: &Block, date: Option<GameDate>, t: &mut Value) {
    use augustus_core::{ModifierKey as K, ModifierSource as S};
    let provider = t["provider"].as_str().unwrap_or_default();
    match provider {
        "colony_rules.climate_growth" => {
            t["eligibility"] = json!("无对应气候的在建殖民地");
            for (&id, colony) in &w.colonies().active_colonies {
                if let Some(q) = w.province_modifier_breakdown(id, K::GlobalColonialGrowth)
                    && let Some(e) = q
                        .entries
                        .iter()
                        .find(|e| matches!(&e.source,S::Climate{id} if id==&b.name))
                {
                    samples::record(
                        t,
                        json!({"province":id,"source":e.source,"value":e.value,"population":colony.population,"annual_growth":w.colony_annual_growth(id)}),
                    );
                    break;
                }
            }
        }
        "age_rules.golden_era_zeal_milli" => {
            t["eligibility"] = json!("未见同时使用革命热情及黄金时代的国家");
            for (tag, state) in &w.ages().countries {
                if let Some(end) = state.golden_age_until
                    && date.is_none_or(|day| day < end)
                    && let Some(cap) = w.max_revolutionary_zeal(tag)
                {
                    t["sample"] = json!({"country":tag,"until":end,"result":cap.0});
                    t["observation"] = json!("上限毫点");
                    t["eligibility"] = json!("黄金时代有效，使用革命热情");
                    break;
                }
            }
        }
        "rebel_rules.unrest_per_year" | "rebel_rules.unrest_per_suppression" => {
            let Some(date) = date else { return };
            let (source, ids) = if b.name == "nationalism" {
                (
                    S::Separatism,
                    w.rebels()
                        .separatism_milli
                        .keys()
                        .copied()
                        .collect::<std::collections::BTreeSet<_>>(),
                )
            } else {
                (
                    S::RebelSuppression,
                    w.armies().values().map(|a| a.province).collect(),
                )
            };
            t["observation"] = json!("无样本");
            for id in ids {
                if let Some(q) = w.province_unrest_breakdown(id, date)
                    && let Some(e) = q.entries.iter().find(|e| e.source == source)
                {
                    samples::record(
                        t,
                        json!({"province":id,"source":e.source,"value":e.value,"unrest":q.flat_total}),
                    );
                    break;
                }
            }
        }
        _ => {}
    }
}
