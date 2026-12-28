// SPDX-License-Identifier: GPL-3.0-only

//! Join the raw company and node sets by province. Only mapped land is
//! actionable; differences in the raw sets remain visible for diagnostics.

use super::{geography, trade};
pub use crate::map::regions::DeclaredArea;
use crate::{
    Error,
    content::{ContentRoot, ContentStack},
    map::ProvinceMap,
    script::{
        self,
        trade_investments::{TradeCatalog, TradeClause, TradeIssue, block, catalog},
    },
};
use augustus_core::{Province, ProvinceKind, TradeGraph};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct CompanyIndex {
    pub companies: TradeCatalog<CompanyRegion>,
    pub graph: TradeGraph,
    pub provinces: BTreeMap<u32, ProvinceLinks>,
    pub areas: BTreeMap<String, DeclaredArea>,
    /// Indexes into companies.declarations, including ambiguous matches.
    pub by_node: BTreeMap<String, Vec<usize>>,
}

#[derive(Debug)]
pub struct ProvinceLinks {
    pub area: Option<String>,
    pub region: Option<String>,
    pub superregion: Option<String>,
    pub node: Option<String>,
    /// Active land only. Resolve only a single, unblocked declaration.
    pub companies: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct CompanyRegion {
    pub color: Option<[u8; 3]>,
    pub provinces: Vec<u32>,
    pub names: Vec<CompanyName>,
    pub active_land: BTreeSet<u32>,
    pub excluded: BTreeMap<u32, ProvinceKind>,
    pub intersections: BTreeMap<String, NodeIntersection>,
}

#[derive(Debug)]
pub struct CompanyName {
    pub name: String,
    pub trigger: Option<Vec<TradeClause>>,
}

#[derive(Debug)]
pub struct NodeIntersection {
    pub common: BTreeSet<u32>,
    pub company_only: BTreeSet<u32>,
    pub node_only: BTreeSet<u32>,
}

impl CompanyIndex {
    pub fn company_for_land(&self, province: u32) -> Option<&str> {
        let [index] = self.provinces.get(&province)?.companies.as_slice() else {
            return None;
        };
        let row = &self.companies.declarations[*index];
        (!row.report.blocked()).then_some(&row.id)
    }
}

fn read_regions(stack: &ContentStack) -> Result<TradeCatalog<CompanyRegion>, Error> {
    catalog(
        stack,
        "common/trade_companies",
        |file, value, fields, report| {
            let mut company = CompanyRegion::default();
            report.scopes.push("provinces".into());
            report.consumers.push("trade_company".into());
            report.hooks.extend(
                [
                    "on_added_to_trade_company",
                    "on_removed_from_company",
                    "on_company_formed",
                    "on_company_disolved",
                ]
                .map(String::from),
            );
            if let Ok(object) = value.read_object() {
                for (key, _, members) in object.fields() {
                    if key.read_str() == "provinces" {
                        match script::province_list(&members, file) {
                            Ok(ids) => company.provinces.extend(ids),
                            Err(_) => report.invalid("provinces"),
                        }
                    }
                }
            }
            if company.provinces.is_empty() {
                report.invalid("provinces");
            }
            for field in fields {
                match field.key.as_str() {
                    "provinces" => {}
                    "color" => {
                        company.color = field
                            .items
                            .iter()
                            .map(|v| v.parse::<u8>().ok())
                            .collect::<Option<Vec<_>>>()
                            .and_then(|rgb| rgb.try_into().ok());
                        if company.color.is_none() {
                            report.invalid("color");
                        }
                    }
                    "names" => {
                        if let Some(name) = field.text("name") {
                            let trigger = field.get("trigger").map(|t| {
                                report.conditions.push("names.trigger".into());
                                block(t, report)
                            });
                            company.names.push(CompanyName {
                                name: name.into(),
                                trigger,
                            });
                        } else {
                            report.invalid("names.name");
                        }
                    }
                    _ => report.unknown(&field.key),
                }
            }
            Some(company)
        },
    )
}

pub fn compile_trade_companies(stack: &ContentStack) -> Result<CompanyIndex, Error> {
    let map = ProvinceMap::load_from_stack(stack)?;
    compile_trade_companies_for_map(stack, &map)
}

/// Reuse a map loaded from the same stack without constructing an opening.
pub fn compile_trade_companies_for_map(
    stack: &ContentStack,
    map: &ProvinceMap,
) -> Result<CompanyIndex, Error> {
    let content = ContentRoot::from_stack(stack);
    let mut geography = map
        .defined_province_ids()
        .iter()
        .map(|&id| (id, Province::new(ProvinceKind::Land)))
        .collect();
    let (regions, attributes) = geography::apply(&content, &mut geography)?;
    let graph = trade::load(&content)?;
    let mut provinces = BTreeMap::new();
    for &id in map.mapped_province_ids() {
        let (area, region) = regions.province_keys(id);
        provinces.insert(
            id,
            ProvinceLinks {
                area: area.map(String::from),
                region: region.map(String::from),
                superregion: region
                    .and_then(|key| attributes.superregions.get(key))
                    .cloned(),
                node: graph.province_node(id).map(String::from),
                companies: vec![],
            },
        );
    }
    let areas = regions.into_declared_areas();
    let mut companies = read_regions(stack)?;
    let mut by_node: BTreeMap<String, Vec<usize>> =
        graph.nodes().keys().map(|k| (k.clone(), vec![])).collect();
    for (index, row) in companies.declarations.iter_mut().enumerate() {
        let data = &mut row.data;
        let raw: BTreeSet<_> = data.provinces.iter().copied().collect();
        let mut active_nodes = BTreeSet::new();
        let mut raw_nodes = BTreeSet::new();
        for &id in &raw {
            let node = graph.province_node(id);
            raw_nodes.extend(node);
            if let Some(p) = geography.get(&id)
                && p.kind != ProvinceKind::Land
            {
                data.excluded.insert(id, p.kind);
                continue;
            }
            let Some(links) = provinces.get_mut(&id) else {
                row.report.parse.push(TradeIssue::UnknownProvince(id));
                continue;
            };
            links.companies.push(index);
            data.active_land.insert(id);
            if let Some(node) = node {
                active_nodes.insert(node.to_owned());
            } else {
                row.report.parse.push(TradeIssue::MissingNode(id));
            }
        }
        if active_nodes.len() > 1 {
            row.report
                .parse
                .push(TradeIssue::MultipleNodes(active_nodes));
        }
        for node in raw_nodes {
            let members = &graph.nodes()[node].members;
            by_node.entry(node.into()).or_default().push(index);
            data.intersections.insert(
                node.into(),
                NodeIntersection {
                    common: raw.intersection(members).copied().collect(),
                    company_only: raw.difference(members).copied().collect(),
                    node_only: members.difference(&raw).copied().collect(),
                },
            );
        }
    }
    for (&id, links) in &provinces {
        if links.companies.len() > 1 {
            for &index in &links.companies {
                companies.declarations[index]
                    .report
                    .parse
                    .push(TradeIssue::OverlappingLand(id));
            }
        }
    }
    Ok(CompanyIndex {
        companies,
        graph,
        provinces,
        areas,
        by_node,
    })
}

fn investment_rule(
    data: &script::trade_investments::TradeInvestment,
) -> Option<augustus_core::InvestmentRule> {
    use augustus_core::{InvestmentRule, ModifierKey::*, ModifierValue, Money};
    use jomini::text::Operator;
    let modifiers = |items: &[script::TradeModifier], keys: &[_]| {
        let mut result = BTreeMap::new();
        for item in items {
            let (key, value) = script::parse_modifier_value(&item.key, &item.amount.to_string())?;
            if !keys.contains(&key) || result.insert(key, value).is_some() {
                return None;
            }
        }
        Some(result)
    };
    let worth = |items: Option<&[TradeClause]>| {
        let Some(items) = items else {
            return Some(Money::ZERO);
        };
        let [factor] = items else { return None };
        if factor.key != "factor" || factor.operator != Operator::Equal {
            return None;
        }
        factor.value.as_deref()?.parse().ok()
    };
    let mut exclusions = Vec::new();
    for condition in data.allow.iter().flatten() {
        let [test] = condition.children.as_slice() else {
            return None;
        };
        if condition.key != "NOT"
            || test.key != "num_investments_in_trade_company_region"
            || condition.operator != Operator::Equal
            || test.operator != Operator::Equal
            || test.children.len() != 2
            || test.children.iter().any(|f| f.operator != Operator::Equal)
        {
            return None;
        }
        let field = |key| {
            test.children
                .iter()
                .find(|f| f.key == key)?
                .value
                .as_deref()
        };
        exclusions.push((field("investment")?.into(), field("value")?.parse().ok()?));
    }
    let rates = modifiers(&data.owner_company_region_modifier, &[TradeSteering])?;
    let steering_permille = match rates.get(&TradeSteering) {
        Some(ModifierValue::Permille(rate)) => *rate,
        None => 0,
        _ => return None,
    };
    let rule = InvestmentRule {
        category: data.category.clone()?,
        cost: data.cost.filter(|v| *v >= Money::ZERO)?,
        upgrades_to: data.upgrades_to.clone(),
        exclusions,
        member: modifiers(
            &data.company_province_area_modifier,
            &[
                Defensiveness,
                SupplyLimitModifier,
                ProvinceTradePowerValue,
                LocalProductionEfficiency,
                LocalTaxModifier,
                LocalManpowerModifier,
                LocalSailorsModifier,
            ],
        )?,
        area: modifiers(
            &data.area_modifier,
            &[
                LocalProductionEfficiency,
                GoodsProducedFlat,
                LocalDevelopmentCost,
            ],
        )?,
        region: modifiers(
            &data.company_region_modifier,
            &[TradeValueModifier, MinLocalAutonomy],
        )?,
        owner: modifiers(
            &data.owner_modifier,
            &[
                LandForcelimitFlat,
                NavalForcelimitFlat,
                ArmyTradition,
                GlobalManpower,
                GlobalSailors,
            ],
        )?,
        steering_permille,
        global_worth: worth(data.ai_global_worth.as_deref())?,
        area_worth: worth(data.ai_area_worth.as_deref())?,
        region_worth: worth(data.ai_region_worth.as_deref())?,
    };
    (!rule.member.is_empty()
        || !rule.area.is_empty()
        || !rule.region.is_empty()
        || !rule.owner.is_empty()
        || !rates.is_empty())
    .then_some(rule)
}

pub(super) fn load_investments(
    stack: &ContentStack,
    index: &CompanyIndex,
    rules: &mut augustus_core::TradeCompanyRules,
) -> Result<(), Error> {
    rules.investment_cost_per_inflation = super::economy::investment_inflation(stack)?;
    rules.investment_areas = index
        .areas
        .iter()
        .map(|(id, area)| (id.clone(), area.provinces.clone()))
        .collect();
    let catalog = script::compile_trade_investments(stack)?;
    let mut blocked = BTreeSet::new();
    for row in &catalog.declarations {
        if !row.report.blocked()
            && let Some(rule) = investment_rule(&row.data)
        {
            rules.investments.insert(row.id.clone(), rule);
        } else {
            blocked.insert(row.id.clone());
        }
    }
    // A partially bound upgrade chain must not turn a target into a standalone purchase.
    for row in &catalog.declarations {
        if let Some(upgrade) = &row.data.upgrades_to
            && (blocked.contains(&row.id) || blocked.contains(upgrade))
        {
            rules.investments.remove(&row.id);
            rules.investments.remove(upgrade);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/world/trade_companies.rs"]
mod tests;
