// SPDX-License-Identifier: GPL-3.0-only
//! 仅查询已有关系、部队与订单。无适用对象时不改变世界来制造报价。
use super::*;
use augustus_core::{ModifierKey as K, ShipKind};

pub(super) fn observe(w: &World, b: &Block, f: &Field, day: GameDate, t: &mut Value) {
    let id = b.name.as_str();
    let raw = f.raw_key.as_str();
    let provider = t["provider"].as_str().unwrap_or_default();
    if provider == "economy_rules.weather.effects" {
        if let Some(super::super::StaticBinding::Modifier(k)) = super::super::binding(b, f) {
            weather(w, id, k, day, t);
        }
        return;
    }
    if provider == "state_maintenance_rules.capital_state" {
        t["requires"] = json!("首都州，首都与同州其他省按各自分项计费");
        for tag in w.country_tags() {
            if let Some(bill) = w.state_maintenance_breakdown(tag)
                && !bill.areas.is_empty()
            {
                samples::record(
                    t,
                    json!({"country":tag,"monthly":bill.monthly,"annual_remainder":bill.annual_remainder,"next_payment":bill.next_payment}),
                );
                t["observation"] = json!("州费预算");
                break;
            }
        }
        return;
    }
    if id == "knowledge_sharing"
        && !w.script_catalog().enabled_dlcs.contains("Rule Britannia")
        && (provider == "institution_rules.knowledge_sharing" || t["registered_basis"] == true)
    {
        t["blocker"] = json!("未启用 Rule Britannia");
        return;
    }
    if provider == "institution_rules.knowledge_sharing" {
        t["requires"] = json!("接收方首都地区，有效期内有可传播的思潮");
        for tag in w.country_tags() {
            if let Some(key) = w.sharing_institution(tag, day)
                && let Some(row) = w.diplomacy().knowledge_sharing(tag)
                && let Some(cap) = w.country(tag).and_then(|c| c.capital)
            {
                samples::record(
                    t,
                    json!({"recipient":tag,"sender":row.sender,"institution":key,"province":cap,"monthly_growth":w.institution_monthly_growth(cap,key,day),"expires":row.expires_on}),
                );
                break;
            }
        }
        return;
    }
    if id == augustus_core::FaithResourceRules::DEFENDER_REFUSAL {
        t["duration_days"] = json!(
            w.script_catalog()
                .faith_rules
                .defender_of_faith
                .as_ref()
                .and_then(|r| r.refusal_penalty_days)
        );
        t["requires"] = json!("现任持有者拒绝有效召唤后，惩罚实例在截止日前生效");
        if raw == "diplomatic_reputation" && !b.event_collision && t["blocker"].is_null() {
            t["consumer"] = json!("refuse_defender_call → country_modifier_breakdown");
        }
    }
    if matches!(raw, "shock_damage_received" | "fire_damage_received")
        && matches!(id, "negative_mandate" | "lost_mandate_of_heaven")
        && !b.event_collision
    {
        t["target"] = json!("陆战受击方对应阶段，国家与团修正各计一次，不套用到强攻");
        if id == "lost_mandate_of_heaven" && t["provider"] == "script_catalog.modifiers" {
            let mut granted = false;
            if let Some(war) = &w.script_catalog().celestial_rules.mandate_war {
                augustus_eu4::script::visit_modifier_effects(&war.lost, |name, e, _| {
                    if name == id
                        && matches!(e, augustus_core::script::EffectStmt::AddModifier { .. })
                    {
                        granted = true;
                    }
                });
            }
            if granted {
                t["consumer"] = json!("陆战伤害 → defender_received");
                t["requires"] = json!("失位后尚未到期或复位的旧天子受击");
            } else {
                t["blocker"] = json!("未装配授予该实例的天命战争");
            }
        }
    }
    if !t["blocker"].is_null() {
        return;
    }
    match (id, raw) {
        ("base_values", "max_flagships") | ("inflation", "flagship_cost") => {
            flagship(w, raw, day, t)
        }
        ("revolution_target", "unjustified_demands") => {
            for tag in w.country_tags().filter(|tag| w.is_revolution_target(tag)) {
                for war in w.wars_of(tag) {
                    let other = if war.attacker() == tag {
                        war.defender()
                    } else {
                        war.attacker()
                    };
                    for p in w.owned_land_provinces(other) {
                        if let Ok(q) = w.quote_peace(tag, other, &[p], day) {
                            let terms = augustus_core::PeaceTerms {
                                provinces: &[p],
                                ..Default::default()
                            };
                            let treaty = w.quote_peace_treaty(tag, other, terms, day).ok();
                            samples::record(
                                t,
                                json!({"country":tag,"target":other,"province":p,"diplomatic_power":q.diplomatic_power,"treaty_dip":treaty.map(|t|t.diplomatic_power)}),
                            );
                            t["observation"] = json!("报价");
                            return;
                        }
                    }
                }
            }
        }
        ("inward_focus_modifier", "stability_cost_to_declare_war") => {
            for (tag, mods) in &w.script_state().country_modifiers {
                if !mods
                    .iter()
                    .any(|m| m.id == id && m.expires_on.is_none_or(|end| day < end))
                {
                    continue;
                }
                for other in w
                    .country_tags()
                    .filter(|other| w.is_playable_country(other))
                {
                    if let Ok(q) = w.quote_declaration(tag, other, None, &[], day) {
                        samples::record(
                            t,
                            json!({"country":tag,"target":other,"stability_delta":q.cost.stability_delta}),
                        );
                        t["observation"] = json!("报价");
                        return;
                    }
                }
            }
        }
        _ => {}
    }
}

fn flagship(w: &World, raw: &str, day: GameDate, t: &mut Value) {
    let cost = raw == "flagship_cost";
    t["consumer"] = json!(if cost {
        "quote_flagship"
    } else {
        "flagship_capacity / flagship_count"
    });
    t["requires"] = json!("Golden Century、海军科技、在役门槛、剩余名额、港口、现金和水手");
    if !w.script_catalog().enabled_dlcs.contains("Golden Century")
        || w.naval_rules().flagship.is_none()
    {
        t["blocker"] = json!("未启用旗舰建造");
        return;
    }
    for (&p, province) in w.province_entries() {
        let Some(tag) = province.owner.as_deref() else {
            continue;
        };
        if w.port_sea(p).is_none() {
            continue;
        }
        let inflation = w.country(tag).unwrap().finances.inflation;
        if cost && inflation.is_zero() {
            continue;
        }
        for kind in [ShipKind::Heavy, ShipKind::Light, ShipKind::Galley] {
            let Ok(q) = w.quote_flagship(tag, p, kind, day) else {
                continue;
            };
            let queued = w
                .owned_land_provinces(tag)
                .flat_map(|id| w.ship_queue(id))
                .filter(|r| r.country == tag && r.flagship_payment.is_some())
                .count();
            samples::record(
                t,
                json!({"country":tag,"port":p,"model":q.model,"inflation":inflation,"cost":q.cost,"crew":q.sailors,"capacity":w.flagship_capacity(tag),"used_including_queue":w.flagship_count(tag),"queued":queued}),
            );
            t["observation"] = json!("报价");
            return;
        }
    }
    t["eligibility"] = json!("无适用报价");
}

fn weather(w: &World, id: &str, key: K, day: GameDate, t: &mut Value) {
    let rules = &w.economy_rules().weather;
    if id.ends_with("_monsoon") && rules.monsoon.is_empty() {
        t["blocker"] = json!("未启用季风或没有季风区域");
        return;
    }
    t["requires"] = json!("省份与生效日期匹配，移动按目的省控制者、袭敌损耗按省主交战关系");
    t["eligibility"] = json!("当日无适用样本");
    for (&p, province) in w.province_entries() {
        let Some(owner) = province.owner.as_deref() else {
            continue;
        };
        if !(rules.climate.contains_key(&p)
            || rules.winter.contains_key(&p)
            || rules.monsoon.contains_key(&p))
        {
            continue;
        }
        let Some(d) = w.province_modifier_breakdown(p, key) else {
            continue;
        };
        let Some(e) = d
            .entries
            .iter()
            .find(|e| matches!(&e.source,ModifierSource::Climate{id:name} if name==id))
        else {
            continue;
        };
        let mut sample = json!({"province":p,"owner":owner,"controller":province.controller,"date":day,"value":e.value});
        if matches!(
            key,
            K::HostileAttrition | K::LocalFriendlyMovementSpeed | K::LocalHostileMovementSpeed
        ) {
            let Some(army) = w.armies().values().find(|a| match key {
                K::HostileAttrition => a.province == p && w.at_war(owner, &a.country),
                K::LocalFriendlyMovementSpeed => province.controller.as_ref() == Some(&a.country),
                _ => province
                    .controller
                    .as_ref()
                    .is_some_and(|c| w.at_war(c, &a.country)),
            }) else {
                continue;
            };
            sample["army_country"] = json!(army.country);
            if key != K::HostileAttrition {
                sample["days_distance_30_speed_1"] =
                    json!(w.land_leg_days(&army.country, p, 30, Money::ONE));
            }
        }
        samples::record(t, sample);
        return;
    }
}
