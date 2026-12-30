// SPDX-License-Identifier: GPL-3.0-only

//! 只接受正式报价。资金不足、缺少建筑或不具备升级资格均可能没有样本。
use super::*;

pub(super) fn observe(w: &World, id: &str, key: &str, date: GameDate, t: &mut Value) {
    let applies = |tag: &str| {
        let finances = &w.country(tag)?.finances;
        match id {
            "inflation" if finances.inflation.is_zero() => None,
            "bankruptcy" if finances.bankrupt_until().is_none_or(|end| date >= end) => None,
            _ => Some(finances.inflation),
        }
    };
    if (id, key) == ("inflation", "state_maintenance_modifier") {
        t["precision"] = json!("精确倍率，州费月账保留余量");
        for tag in w.countries().keys() {
            let Some(points) = applies(tag) else { continue };
            let Some(bill) = w.state_maintenance_breakdown(tag) else {
                continue;
            };
            if !bill.areas.is_empty() {
                t["sample"] = json!({"country":tag,"points":points,"monthly":bill.monthly,
                "inflation_amount":bill.inflation,"annual_remainder":bill.annual_remainder,"next_payment":bill.next_payment});
                t["eligibility"] = json!("有样本");
                t["observation"] = json!("州费预算");
                return;
            }
        }
        t["eligibility"] = json!("无样本");
        return;
    }
    let sample = match (id, key) {
        ("inflation", "center_of_trade_upgrade_cost") => {
            w.province_entries().find_map(|(&p, province)| {
                let tag = province.owner.as_deref()?;
                let inflation = applies(tag)?;
                let quote = w.quote_trade_center(tag, p, true, date).ok()?;
                Some(json!({
                    "country": tag, "province": p, "inflation": inflation,
                    "cost": quote.cost, "level": quote.level,
                }))
            })
        }
        ("inflation", "trade_company_investment_cost") => {
            let rules = w.trade_company_rules();
            rules.investment_areas.iter().find_map(|(area, ids)| {
                let owners = ids
                    .iter()
                    .filter(|&&p| w.is_in_trade_company(p))
                    .filter_map(|&p| w.province(p)?.owner.as_deref())
                    .collect::<std::collections::BTreeSet<_>>();
                owners.into_iter().find_map(|tag| {
                    let inflation = applies(tag)?;
                    rules.investments.keys().find_map(|name| {
                        let quote = w.quote_company_investment(tag, area, name).ok()?;
                        Some(json!({
                            "country": tag, "area": area, "investment": name,
                            "inflation": inflation, "inflation_permille": quote.inflation_permille,
                            "cost": quote.price,
                        }))
                    })
                })
            })
        }
        ("inflation" | "bankruptcy", "great_project_upgrade_cost")
        | ("provincial_tax_income", "local_great_project_upgrade_time") => w
            .construction_rules()
            .great_projects
            .iter()
            .find_map(|(&p, projects)| {
                let province = w.province(p)?;
                let tag = province.owner.as_deref()?;
                let inflation = applies(tag)?;
                projects.keys().find_map(|name| {
                    let (cost, task) = w.quote_great_project(tag, p, name, date).ok()?;
                    Some(json!({
                        "country": tag, "province": p, "project": name,
                        "inflation": inflation, "tax": province.development.tax,
                        "cost": cost, "days": task.progress(date).total_days,
                    }))
                })
            }),
        _ => return,
    };
    if let Some(sample) = sample {
        t["sample"] = sample;
        t["eligibility"] = json!("有样本");
        t["observation"] = json!("报价");
    } else {
        t["eligibility"] = json!("无样本");
    }
}
