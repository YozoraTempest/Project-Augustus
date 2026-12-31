// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use ModifierSource as S;
use augustus_core::PowerModifierValueKind::{Gain, Monthly};

pub(super) fn observe(w: &World, b: &Block, out: &Value, date: Option<GameDate>, t: &mut Value) {
    if b.event_collision {
        t["assembly"] = json!("待核");
        t["blocker"] = json!("事件与静态同名");
        return;
    }
    let catalog = w.script_catalog();
    let id = b.name.as_str();
    let mid = out["mechanic_id"].as_str().unwrap();
    let power = out["power_id"].as_str().unwrap();
    let kind = w
        .government_rules()
        .resolve_generated_power_key(out["raw_key"].as_str().unwrap())
        .unwrap()
        .kind;
    let country = catalog.static_power_sources().any(|name| name == id);
    let refusal = id == augustus_core::FaithResourceRules::DEFENDER_REFUSAL;
    let tradition = catalog.tradition_modifiers.contains(id)
        && w.indexed_tradition_power(id, power)
        && kind == Monthly;
    let capacity = w.governing_penalty_source() == Some(id);
    let company = id == "trade_company_strong" && !catalog.ambiguous_modifiers.contains(id);
    let slander = id == "merchants_slandered" && !catalog.ambiguous_modifiers.contains(id);
    let automatic = country || tradition || capacity || id == "over_extension" || company;
    if refusal {
        t["requires"] = json!("实际拒绝护教的现任持有者，限时实例尚未到期");
        t["duration_days"] = json!(
            catalog
                .faith_rules
                .defender_of_faith
                .as_ref()
                .and_then(|r| r.refusal_penalty_days)
        );
    } else if company {
        t["requires"] = json!("每个强势贸易公司区域各一次");
    } else if slander {
        t["requires"] = json!("国家限时实例尚未到期");
    } else if capacity {
        t["requires"] = json!("治理惩罚可用且超额比例为正");
    } else if id == "over_extension" && kind == Gain {
        t["requires"] = json!("主动正增量，负值及反向增益受 UncalibratedGain 限制");
    }
    t["provider"] = json!("script_catalog.power_values");
    t["country_power"] = json!(catalog.country_power_modifiers.contains(id));
    t["registered_basis"] = json!(country);
    if country && !out["country_basis"].is_null() {
        t["country_basis"] = out["country_basis"].clone();
        t["requires"] =
            json!("country_power_inputs 中存在有效实时基数，另查资源资格与冻结、抑制和上下限");
    }
    t["kind"] = json!(kind);
    if kind == Gain {
        t["direction"] =
            json!("仅主动正增。合计增益为负，或扣减时合计增益非零，受 UncalibratedGain 限制");
    }
    t["assembly"] = json!("一致");
    t["actual"] = out["amount_micro"].clone();
    t["reason"] = out["status"].clone();
    t["suppressed"] = out["suppressed"].clone();
    if country {
        t["precision"] = json!("国家实时比例乘后舍入到微点");
    } else if tradition {
        t["precision"] = json!("预览读当前余额，月结读同日期初，向零截至毫点");
    }
    if out["power_supported"] == false {
        t["blocker"] = out["first_block"].clone();
        return;
    }
    if out["suppressed"] == true {
        t["blocker"] = json!("全局月增受抑制");
    }
    let receiver = match kind {
        Monthly => "power_monthly_breakdown",
        Gain => "PowerChange::AddMilli（主动正增）",
    };
    if company && !w.trade_company_rules().enabled && t["blocker"].is_null() {
        t["blocker"] = json!("贸易公司未启用");
    }
    if automatic || slander || refusal {
        t["consumer"] = json!(receiver);
    }
    let Some(date) = date else { return };
    t["eligibility"] = json!("无合格资源");
    t["observation"] = json!("无样本");
    for tag in w.countries().keys() {
        let Ok(q) = w.power_monthly_breakdown(tag, mid, power, date, None) else {
            continue;
        };
        t["eligibility"] = json!("资源合格，来源未确认");
        // 不从公共的 Stability 枚举反推具体段。取生产索引和当前资格，
        // 同一资源存在相同来源时不能把汇总分量归到其中某一条声明。
        let input = country
            .then(|| w.country_power_inputs(tag, power, date).find(|x| x.0 == id))
            .flatten();
        let source_matches = |s: &S| {
            if let Some((_, _, source)) = &input {
                return source == s;
            }
            match s {
                S::Tradition { id: name, .. } => tradition && name == id,
                S::TimedModifier { id: name } => !automatic && name == id,
                S::Overextension { .. } => id == "over_extension",
                S::OverGoverningCapacity => capacity,
                S::TradeCompanyStrong { .. } => company,
                _ => false,
            }
        };
        let mut matches = q
            .sources
            .iter()
            .filter(|s| s.kind == kind && source_matches(&s.source));
        let Some(row) = matches.next() else { continue };
        if matches.next().is_some()
            || catalog.modifiers[id]
                .power_values
                .iter()
                .filter(|v| v.kind == kind && v.power_id == power)
                .count()
                != 1
            || (country
                && w.country_power_inputs(tag, power, date)
                    .any(|(other, _, source)| {
                        other != id
                            && source == row.source
                            && catalog.modifiers[other]
                                .power_values
                                .iter()
                                .any(|v| v.power_id == power && v.kind == kind)
                    }))
        {
            t["observation"] = json!("同源分量无法区分");
            continue;
        }
        if t["consumer"].is_null() {
            t["reader_origin"] = json!("当前状态");
        }
        t["consumer"] = json!(receiver);
        let mut sample = json!({"country":tag,"date":date,"stored":w.government_mechanics(tag).and_then(|s|s.power(mid,power)).is_some(),"balance":q.balance,"source":row,"frozen":q.held_frozen,"ratio":input.map(|x|x.1)});
        match kind {
            Monthly => {
                sample["raw_monthly_micro"] = json!(q.raw_monthly_micro);
                sample["capped"] = json!(q.capped);
                sample["projected_delta"] = json!(q.monthly_micro);
                sample["suppressed_total"] = json!(q.suppressed_monthly_sources_micro);
            }
            Gain => {
                sample["gain_total"] = json!(q.gain_micro);
            }
        }
        samples::record(t, sample);
        t["observation"] = json!(match kind {
            Monthly => "月度预览",
            Gain => "主动增益系数",
        });
        break;
    }
}

// 有资格的默认余额可以不存行。逐机制查询资格，逐账户查询持久化状态，
// 两项计数都不代表当前静态来源有贡献。
pub(super) fn accounts(w: &World, mid: &str, power: &str, date: GameDate) -> Value {
    let mut eligible = 0;
    let mut stored = 0;
    let mut readable = 0;
    for tag in w.countries().keys() {
        if w.has_government_mechanic_at(tag, mid, date, None) == Some(true) {
            eligible += 1;
        }
        if w.government_mechanics(tag)
            .and_then(|s| s.power(mid, power))
            .is_some()
        {
            stored += 1;
        }
        if w.power_balance(tag, mid, power, date, None).is_ok() {
            readable += 1;
        }
    }
    json!({"date":date,"eligible_mechanics":eligible,"stored":stored,"readable":readable})
}
