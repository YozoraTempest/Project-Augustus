// SPDX-License-Identifier: GPL-3.0-only
//! 只读取传入世界的当前身份、规则与账户。没有分量时不代设资格。
use super::*;
use augustus_core::{ModifierKey as K, SpecialShip, revolution::guard::RegimentClass};

pub(super) fn observe(
    w: &World,
    b: &Block,
    f: &Field,
    date: Option<GameDate>,
    winner: impl Fn(Order) -> bool,
    t: &mut Value,
) {
    let id = b.name.as_str();
    let key = f.raw_key.as_str();
    let catalog = w.script_catalog();
    if key
        .strip_suffix("_influence")
        .is_some_and(|name| catalog.faction_effects.contains_key(name))
        || (key.starts_with("allowed_")
            && key.ends_with("_fraction")
            && catalog
                .political_rates
                .get(id)
                .is_some_and(|rates| rates.contains_key(key)))
    {
        let actual = catalog
            .political_rates
            .get(id)
            .and_then(|rates| rates.get(key));
        let reader = Reader {
            order: Order::LayerBlockLast,
            provider: "script_catalog.political_rates",
            scope: "Country",
            unit: "ratio",
            actual: json!(actual),
            matches: decimal(f).map(|v| actual == Some(&v)),
            endpoint: None,
            blocked: None,
        };
        *t = json!({"eligibility":"未检查","observation":"未检查"});
        if apply(t, reader, winner(Order::LayerBlockLast), f.assignment) {
            political(w, id, key, t);
        }
        return;
    }
    if id == "port"
        && matches!(
            key,
            "local_has_geobukseon" | "local_has_galleass" | "local_has_voc_indiamen"
        )
    {
        let installed = f
            .raw
            .as_deref()
            .and_then(|raw| parse_value(key, raw))
            .map(|(k, _)| catalog.port_permits.contains(&k));
        let r = Reader {
            order: Order::LayerBlockLast,
            provider: "script_catalog.port_permits",
            scope: "Province",
            unit: "bool",
            actual: json!(installed),
            matches: installed.map(|v| v == (f.raw.as_deref() == Some("yes"))),
            endpoint: Some("quote_special_ship"),
            blocked: None,
        };
        *t = json!({"eligibility":"未检查","observation":"未检查"});
        if apply(t, r, winner(Order::LayerBlockLast), f.assignment) {
            t["eligibility"] = json!(if installed == Some(true) {
                "仅限港口，还需国家许可与剩余名额"
            } else {
                "本段未授予许可"
            });
            t["reason"] = json!("local_permit 也可读文化与地方许可，未下单");
        }
        return;
    }
    let campaign = matches!(id, "luck" | "ai_nation") || id.starts_with("difficulty_");
    if !campaign
        && !matches!(
            id,
            "base_values"
                | "autonomy_increased"
                | "autonomy_decreased"
                | "high_army_professionalism"
                | "low_army_professionalism"
        )
    {
        return;
    }
    let Some((k, v)) = f.raw.as_deref().and_then(|raw| parse_value(key, raw)) else {
        return;
    };
    if campaign {
        if super::super::binding(b, f).is_none() {
            return;
        }
        let actual = w.campaign_rules().modifiers.get(id).and_then(|m| m.get(&k));
        let r = Reader {
            order: Order::LayerBlockLastMapped,
            provider: "campaign_rules.modifiers",
            scope: "Country",
            unit: "ModifierValue",
            actual: json!(actual),
            matches: Some(actual == Some(&v)),
            endpoint: Some("collect_campaign"),
            blocked: None,
        };
        *t = json!({"eligibility":"未检查","observation":"未检查","options":w.campaign_options(),"control_assigned":w.campaign_control_assigned()});
        if !apply(t, r, winner(Order::LayerBlockLastMapped), f.assignment) {
            return;
        }
        if !w.campaign_control_assigned() {
            t["eligibility"] = json!("尚未分配控制");
            return;
        }
        t["eligibility"] = json!("当前难度、身份或幸运名单未见对应明细");
        for tag in w.country_tags() {
            if let Some(q) = w.country_modifier_breakdown(tag, k)
                && let Some(e) = q
                    .entries
                    .iter()
                    .find(|e| matches!(&e.source,ModifierSource::Campaign{block} if block==id))
            {
                if e.value != v {
                    t["observation"] = json!("当前明细与安装值不同");
                    break;
                }
                samples::record(
                    t,
                    json!({"country":tag,"source":e.source,"value":e.value,"options":w.campaign_options()}),
                );
                break;
            }
        }
        return;
    }
    if t["assembly"] != "一致" || !t["blocker"].is_null() {
        return;
    }
    match (id, k) {
        ("base_values", K::ArmyTraditionDecay | K::NavyTraditionDecay) => {
            t["consumer"] = json!("settle_traditions");
            t["precision"] = json!("年衰减千分率，按月记余量");
            t["reason"] = json!("读取当前国家合计和上期账户，未执行新月结");
            for tag in w.country_tags().filter(|tag| w.is_playable_country(tag)) {
                let Some(state) = w.traditions(tag) else {
                    continue;
                };
                let a = if k == K::ArmyTraditionDecay {
                    state.army
                } else {
                    state.navy
                };
                if let Some(q) = w.country_modifier_breakdown(tag, k)
                    && let Some(e) = q
                        .entries
                        .iter()
                        .find(|e| e.source == ModifierSource::BaseRule)
                {
                    samples::record(
                        t,
                        json!({"country":tag,"source":e.source,"value":e.value,"total_permille":q.permille_total,"balance_micro":a.balance_micro,"last_month":a.last_month}),
                    );
                    if a.last_month.is_some() {
                        break;
                    }
                }
            }
        }
        ("base_values", K::MercMaintenanceModifier) => {
            t["consumer"] = json!("quote_mercenary / company_upkeep_factor");
            t["reason"] = json!("当前报价与在役合同分列，签约时月价不代表本月实付");
            if let Some((army, c)) = w
                .capture_mercenaries()
                .contracts
                .iter()
                .find(|(_, c)| c.arrived)
            {
                t["contract"] = json!({"army":army,"country":c.quote.employer.tag,"signed_monthly":c.quote.monthly,"army_budget":w.country_monthly_budget(&c.quote.employer.tag).map(|b|b.base_army_maintenance)});
            }
            if let Some(date) = date {
                for tag in w.country_tags().filter(|tag| w.is_playable_country(tag)) {
                    if let Some(q) = offer(w, tag, date) {
                        t["sample"] = q;
                        t["observation"] = json!("报价");
                        break;
                    }
                }
            }
        }
        ("low_army_professionalism", K::MercenaryCost | K::MercenaryManpower)
        | ("high_army_professionalism", K::SiegeAbility) => {
            let high = id == "high_army_professionalism";
            for tag in w.country_tags() {
                let Some(q) = w.country_modifier_breakdown(tag, k) else {
                    continue;
                };
                let entry=q.entries.iter().find(|entry| {
                    matches!(&entry.source, ModifierSource::ArmyProfessionalism{high:h,..} if *h==high)
                });
                let Some(entry) = entry else { continue };
                samples::record(
                    t,
                    json!({"country":tag,"source":entry.source,"value":entry.value}),
                );
                if !high && let Some(quote) = date.and_then(|d| offer(w, tag, d)) {
                    t["sample"]["quote"] = quote;
                    t["consumption"] = json!("预览");
                }
                break;
            }
        }
        ("autonomy_increased" | "autonomy_decreased", K::LocalUnrest) => {
            let Some(date) = date else { return };
            let r = w.economy_rules();
            let same = r.autonomy_increased_unrest == r.autonomy_decreased_unrest;
            t["eligibility"] = json!("无匹配冷却");
            for (&p, province) in w.province_entries() {
                if province
                    .autonomy_changed_until
                    .is_some_and(|until| date < until)
                    && let Some(q) = w.province_unrest_breakdown(p, date)
                    && let Some(e) = q
                        .entries
                        .iter()
                        .find(|e| e.source == ModifierSource::AutonomyChange && e.value == v)
                {
                    if same {
                        t["observation"] = json!("同源分量无法区分");
                        t["eligibility"] = json!("有冷却，方向不明");
                        break;
                    }
                    samples::record(
                        t,
                        json!({"province":p,"country":province.owner,"until":province.autonomy_changed_until,"source":e.source,"value":e.value,"result":q.flat_total}),
                    );
                    break;
                }
            }
        }
        _ => {}
    }
}

fn offer(w: &World, tag: &str, date: GameDate) -> Option<Value> {
    let capital = w.country(tag)?.capital?;
    w.script_catalog().mercenaries.templates.keys().find_map(|id| {
        let q = w.quote_mercenary(tag, id, capital, date).ok()?;
        Some(json!({"country":tag,"province":capital,"company":id,"monthly":q.monthly,"cost":q.cost,"capacity":q.capacity}))
    })
}

fn political(w: &World, id: &str, key: &str, t: &mut Value) {
    if let Some(faction) = key.strip_suffix("_influence") {
        t["target"] = json!("government_factions");
        if matches!(
            id,
            "army_tradition"
                | "navy_tradition"
                | "over_extension"
                | "war_exhaustion"
                | "stability"
                | "absolutism"
                | "in_golden_era"
                | "positive_stability"
                | "negative_stability"
                | "prestige"
                | "legitimacy"
                | "ruler_adm"
                | "ruler_dip"
                | "ruler_mil"
                | "power_projection"
                | "republican_tradition"
                | "inverse_republican_tradition"
                | "devotion"
                | "inflation"
                | "corruption"
                | "bankruptcy"
                | "war"
                | "peace"
        ) {
            t["consumer"] = json!("next_factions");
        }
        t["reason"] = json!(if t["consumer"].is_null() {
            "未确认派系基数，账户不证明任务、收入或份额变化"
        } else {
            "按基数计算后归一，当前份额不代表本项贡献"
        });
        let raid = w.script_catalog().privateering_source.as_deref() == Some(id);
        if raid {
            t["requires"] = json!("目标海域有效私掠轻舰数除以海军上限（至少 1），最多为 1");
            if w.economy_rules().privateering.is_some() {
                t["consumer"] = json!("next_factions");
                t["reason"] = json!("实际私掠任务提供月变基数，派系份额和节点分账分别观察");
                privateering(w, t);
            } else {
                t["blocker"] = json!("当前规则未启用私掠");
                t["reason"] = json!("派系账户不代表任务资格或分账");
            }
        }
        t["eligibility"] = json!("无对应派系账户");
        for tag in w.country_tags() {
            if let Some(shares) = w.government_factions(tag)
                && let Some(amount) = shares.get(faction)
            {
                let basis = raid.then(|| w.privateering_basis(tag));
                if !t["sample"].is_null() && basis == Some(Money::ZERO) {
                    continue;
                }
                t["sample"] = json!({"country":tag,"faction":faction,"share_micro":amount,"privateering_basis":basis});
                t["eligibility"] = json!("派系已启用，基数待核");
                t["observation"] = json!("当前派系账户");
                if basis == Some(Money::ZERO) {
                    continue;
                }
                break;
            }
        }
        return;
    }
    let query: fn(&World, &str) -> Option<augustus_core::revolution::guard::quota::Quota> =
        match (id, key) {
            ("army_tradition" | "high_army_professionalism", "allowed_samurai_fraction") => {
                |w, t| w.special_regiment_quota(t, RegimentClass::Samurai)
            }
            ("army_tradition" | "high_army_professionalism", "allowed_tercio_fraction") => {
                |w, t| w.special_regiment_quota(t, RegimentClass::Tercio)
            }
            ("navy_tradition", "allowed_geobukseon_fraction") => {
                |w, t| w.special_ship_quota(t, SpecialShip::Geobukseon)
            }
            ("navy_tradition", "allowed_galleass_fraction") => {
                |w, t| w.special_ship_quota(t, SpecialShip::Galleass)
            }
            ("trade_efficiency", "allowed_voc_indiamen_fraction") => {
                |w, t| w.special_ship_quota(t, SpecialShip::VocIndiamen)
            }
            _ => return,
        };
    t["consumer"] = json!(
        if matches!(id, "army_tradition" | "high_army_professionalism") {
            "special_regiment_quota"
        } else {
            "special_ship_quota"
        }
    );
    t["eligibility"] = json!("无可查配额");
    t["reason"] = json!("配额含其他来源，不反推单项贡献或招募资格");
    for tag in w.country_tags().filter(|tag| w.is_playable_country(tag)) {
        if let Some(q) = query(w, tag) {
            t["sample"] = json!({"country":tag,"result":{"cap":q.cap,"queued":q.queued,"serving":q.serving,"free":q.free()}});
            t["eligibility"] = json!("可查配额");
            t["observation"] = json!("当前配额");
            break;
        }
    }
}

// 仅供离线全世界报告。单个节点中只取执行任务国家自身的权重与预计分账。
pub(super) fn privateering(w: &World, t: &mut Value) {
    t["privateering"] = json!({"active":false});
    for tag in w.country_tags() {
        let Some((fleet, node)) = w.active_privateer_missions(tag).next() else {
            continue;
        };
        let projection = w.trade_projection();
        let flow = &projection.nodes[node];
        t["privateering"] = json!({"active":true,"country":tag,"fleet":fleet,"node":node,
            "basis":w.privateering_basis(tag),"power":flow.privateer_power.get(tag),
            "projected_income":flow.privateer_income.get(tag),"unclaimed":flow.unclaimed});
        break;
    }
}
