// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{DevelopmentKind, ModifierKey as K, ShipKind, UnitKind};
use augustus_eu4::world::static_modifiers::infrastructure_value;

pub(super) fn read(w: &World, f: &Field) -> Option<Reader> {
    let (key, _) = infrastructure_value(&f.raw_key, "0")?;
    let value = f
        .raw
        .as_deref()
        .and_then(|s| infrastructure_value(&f.raw_key, s));
    let rules = w.economy_rules().infrastructure.as_ref();
    let actual = rules.and_then(|r| r.effects.get(&key));
    Some(
        Reader {
            order: Order::LayerBlockLastMapped,
            provider: "economy_rules.infrastructure.effects",
            scope: "Province",
            unit: "ModifierValue/level",
            actual: json!(actual),
            matches: value.map(|(_, v)| actual == Some(&v)),
            endpoint: Some("collect_infrastructure"),
            blocked: None,
        }
        .gate(rules.is_none(), "扩建未启用或缺少有效参数与效果"),
    )
}

pub(super) fn observe(w: &World, f: &Field, date: Option<GameDate>, t: &mut Value) {
    let Some((key, _)) = f
        .raw
        .as_deref()
        .and_then(|v| infrastructure_value(&f.raw_key, v))
    else {
        return;
    };
    t["requires"] = json!("自有城市，已建层数按当前发展度上限截取；报价另查控制与行政点");
    t["eligibility"] = json!("未见有效扩建层");
    t["observation"] = json!("无样本");
    let mut rank = 0;
    for (&p, province) in w.province_entries() {
        let Some(tag) = province.owner.as_deref() else {
            continue;
        };
        let Some(state) = w.infrastructure(tag, p) else {
            continue;
        };
        let Some(levels) = w.effective_infrastructure(tag, p) else {
            continue;
        };
        let priority = if levels > 0 {
            3
        } else if state.revision > 0 {
            2
        } else {
            1
        };
        if rank >= priority {
            continue;
        }
        rank = priority;
        t["site"] = json!({"province":p,"country":tag,"built":state.levels,"revision":state.revision,"effective":levels,
            "expand":w.quote_infrastructure(tag,p,true).ok(),"reduce":w.quote_infrastructure(tag,p,false).ok()});
        if levels == 0 {
            continue;
        }
        let Some(detail) = w.province_modifier_breakdown(p, key) else {
            continue;
        };
        let mut entries = detail
            .entries
            .iter()
            .filter(|e| e.source == ModifierSource::Infrastructure { levels });
        let Some(entry) = entries.next() else {
            continue;
        };
        if entries.next().is_some() {
            t["observation"] = json!("同源分量无法区分");
            return;
        }
        let mut sample =
            json!({"province":p,"country":tag,"source":entry.source,"value":entry.value});
        sample["result"] = match key {
            K::AllowedNumOfBuildings => json!(w.province_building_slot_capacity(p)),
            K::AllowedNumOfManufactories => json!(w.province_manufactory_capacity(p)),
            K::LocalTaxModifier => {
                json!({"recipient":w.province_tax_country(p),"annual":w.province_annual_tax(p)})
            }
            K::LocalManpowerModifier => json!(w.province_manpower(p)),
            K::LocalSailorsModifier if w.port_sea(p).is_some() => json!(w.province_sailors(p)),
            K::LocalProductionEfficiency => json!(w.province_annual_production(p)),
            K::GoodsProducedModifier => json!(w.province_goods_output(p).map(|q| q.0)),
            K::ProvinceTradePowerModifier => {
                json!(w.province_trade_power(p).map(|q| q.after_mercantilism))
            }
            K::GarrisonGrowth => json!(w.garrison_growth_rate(p)),
            K::Defensiveness if w.province_siege(p).is_some() => json!(w.siege_phase_days(p)),
            K::LocalGoverningCost | K::LocalGoverningCostIncrease => json!(
                w.administration_assessment(tag)
                    .and_then(|r| r.provinces.get(&p).map(|row| row.used))
            ),
            K::RegimentRecruitSpeed => json!(w.recruitment_terms(p, UnitKind::Infantry).1),
            K::MonthlyAutonomyChange => {
                sample["current_autonomy_milli"] = json!(province.local_autonomy_milli);
                Value::Null
            }
            K::LocalShipRepair if w.port_sea(p).is_some() => json!(w.port_repair_points(p)),
            _ => Value::Null,
        };
        if let Some(d) = date {
            let quote = match key {
                K::LocalDevelopmentCost => {
                    json!(w.quote_develop_province(tag, p, DevelopmentKind::Tax).ok())
                }
                K::ShipRecruitSpeed => json!(
                    w.quote_ship(tag, p, ShipKind::Light, d)
                        .ok()
                        .map(|q| q.task.completes_on)
                ),
                K::BuildTime | K::LocalBuildCost => {
                    json!(w.building_definitions().keys().find_map(|b| {
                        let q = w.quote_construction(tag, p, b, d).ok()?;
                        Some(json!({"building":b,"cost":q.cost,"end":q.completes_on}))
                    }))
                }
                K::LocalGreatProjectUpgradeCost => json!(
                    w.construction_rules()
                        .great_projects
                        .get(&p)
                        .and_then(|rows| rows.keys().find_map(|name| {
                            let (cost, _) = w.quote_great_project(tag, p, name, d).ok()?;
                            Some(json!({"project":name,"cost":cost}))
                        }))
                ),
                _ => Value::Null,
            };
            if !quote.is_null() {
                sample["quote"] = quote;
                t["consumption"] = json!("预览");
            }
        }
        samples::record(t, sample);
        return;
    }
}
