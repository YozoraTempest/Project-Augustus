// SPDX-License-Identifier: GPL-3.0-only
use std::collections::BTreeMap;

use crate::{
    DirtyDomains, MerchantAssignment, ModifierKey, Money, ProvinceKind, TradeError, TradeGraph,
    TradeProjection,
};

use super::World;

impl World {
    pub fn with_trade_graph(mut self, graph: TradeGraph) -> Self {
        self.trade_graph = graph.into();
        self
    }

    pub fn trade_graph(&self) -> &TradeGraph {
        &self.trade_graph
    }

    pub fn main_trade_node(&self, tag: &str) -> Option<&str> {
        self.trade_graph.province_node(self.country(tag)?.capital?)
    }

    pub fn merchant_capacity(&self, tag: &str) -> Option<usize> {
        self.country(tag)?;
        Some(if self.trade_graph.nodes().is_empty() {
            0
        } else {
            self.economy_rules.base_merchants as usize
        })
    }

    fn trade_presence(&self, tag: &str, node: &str) -> bool {
        self.owned_land_provinces(tag)
            .any(|id| self.trade_graph.province_node(id) == Some(node))
    }

    pub fn quote_merchant(
        &self,
        tag: &str,
        node: &str,
        assignment: Option<&MerchantAssignment>,
    ) -> Result<(), TradeError> {
        let country = self.country(tag).ok_or(TradeError::UnknownCountry)?;
        let existing = country.merchants.contains_key(node);
        let Some(assignment) = assignment else {
            return if existing {
                Ok(())
            } else {
                Err(TradeError::NoMerchant)
            };
        };
        let definition = self
            .trade_graph
            .nodes()
            .get(node)
            .ok_or(TradeError::UnknownNode)?;
        if self.main_trade_node(tag) == Some(node) {
            return Err(TradeError::HomeNode);
        }
        if !self.trade_presence(tag, node) {
            return Err(TradeError::NoPresence);
        }
        if !existing && country.merchants.len() >= self.merchant_capacity(tag).unwrap() {
            return Err(TradeError::Capacity);
        }
        if let MerchantAssignment::Steer { target } = assignment
            && !definition.outgoing.contains(target)
        {
            return Err(TradeError::InvalidEdge);
        }
        Ok(())
    }

    pub(crate) fn set_merchant(
        &mut self,
        tag: &str,
        node: String,
        assignment: Option<MerchantAssignment>,
    ) -> Result<(), TradeError> {
        self.quote_merchant(tag, &node, assignment.as_ref())?;
        let merchants = &mut self.countries.get_mut(tag).unwrap().merchants;
        if let Some(assignment) = assignment {
            merchants.insert(node, assignment);
        } else {
            merchants.remove(&node);
        }
        self.change_log.country(DirtyDomains::TRADE, tag);
        Ok(())
    }

    pub(super) fn best_merchant_order(
        &self,
        tag: &str,
    ) -> Option<(String, Option<MerchantAssignment>)> {
        let country = self.country(tag)?;
        let mut nodes: std::collections::BTreeSet<_> = self
            .owned_land_provinces(tag)
            .filter_map(|id| self.trade_graph.province_node(id))
            .filter(|&node| self.main_trade_node(tag) != Some(node))
            .collect();
        nodes.extend(country.merchants.keys().map(String::as_str));
        if nodes.is_empty() {
            return None;
        }
        let mut best_income = self
            .trade_projection()
            .income
            .get(tag)
            .copied()
            .unwrap_or_default();
        let mut best = None;
        for node in nodes {
            let mut options = vec![None, Some(MerchantAssignment::Collect)];
            if let Some(definition) = self.trade_graph.nodes().get(node) {
                options.extend(definition.outgoing.iter().map(|target| {
                    Some(MerchantAssignment::Steer {
                        target: target.clone(),
                    })
                }));
            }
            for assignment in options {
                if country.merchants.get(node) == assignment.as_ref()
                    || self.quote_merchant(tag, node, assignment.as_ref()).is_err()
                {
                    continue;
                }
                let income = self
                    .project_trade(Some((tag, node, assignment.as_ref())))
                    .income
                    .get(tag)
                    .copied()
                    .unwrap_or_default();
                if income > best_income {
                    best_income = income;
                    best = Some((node.to_owned(), assignment));
                }
            }
        }
        best
    }

    pub fn trade_projection(&self) -> TradeProjection {
        self.project_trade(None)
    }

    fn project_trade(
        &self,
        change: Option<(&str, &str, Option<&MerchantAssignment>)>,
    ) -> TradeProjection {
        let mut result = TradeProjection::default();
        for id in &self.trade_graph.order {
            let node = &self.trade_graph.nodes()[id];
            let mut local = Money::ZERO;
            let mut power = BTreeMap::<&str, i128>::new();
            for &province_id in &node.members {
                if !self.active_provinces.contains(&province_id) {
                    continue;
                }
                let province = &self.provinces[&province_id];
                if province.kind != ProvinceKind::Land {
                    continue;
                }
                if let Some((_, value)) = self.province_goods_output(province) {
                    local += value.max(Money::ZERO);
                }
                if let Some(owner) = province.owner.as_deref() {
                    *power.entry(owner).or_default() += 2;
                }
            }
            let flow = result.nodes.entry(id.clone()).or_default();
            let available = units(local / Money::from(12)) + units(flow.incoming);
            flow.local = money(units(local / Money::from(12)));
            let mut collectors = BTreeMap::new();
            let mut transfer = 0;
            let mut steering = BTreeMap::<&str, i128>::new();
            for (tag, power) in power {
                if self.main_trade_node(tag) == Some(id.as_str()) {
                    collectors.insert(tag, power);
                    continue;
                }
                let assignment = match change {
                    Some((country, node, proposed)) if country == tag && node == id => proposed,
                    _ => self.countries[tag].merchants.get(id),
                };
                match assignment {
                    Some(MerchantAssignment::Collect) => {
                        collectors.insert(tag, power / 2);
                        transfer += power / 2;
                    }
                    Some(MerchantAssignment::Steer { target })
                        if node.outgoing.contains(target) =>
                    {
                        *steering.entry(target.as_str()).or_default() += power;
                        transfer += power;
                    }
                    _ => transfer += power,
                }
            }
            if collectors.is_empty() {
                transfer = transfer.max(1);
            }
            let shares = split(
                available,
                collectors
                    .into_iter()
                    .map(|(tag, weight)| (Some(tag), weight))
                    .chain((transfer > 0).then_some((None, transfer)))
                    .collect(),
            );
            for (tag, amount) in shares {
                if let Some(tag) = tag {
                    flow.collected.insert(tag.to_owned(), money(amount));
                    if amount != 0 {
                        let efficiency = self
                            .country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
                            .unwrap();
                        let income = efficiency
                            .apply(money(amount), Money::ZERO)
                            .max(Money::ZERO);
                        *result.income.entry(tag.to_owned()).or_default() += income;
                    }
                } else if node.outgoing.is_empty() {
                    flow.unclaimed += money(amount);
                } else {
                    if steering.is_empty() {
                        steering.extend(node.outgoing.iter().map(|edge| (edge.as_str(), 1)));
                    }
                    flow.outgoing.extend(
                        split(amount, std::mem::take(&mut steering))
                            .into_iter()
                            .map(|(target, value)| (target.to_owned(), money(value))),
                    );
                }
            }
            let outgoing = flow.outgoing.clone();
            for (target, amount) in outgoing {
                result.nodes.entry(target).or_default().incoming += amount;
            }
        }
        for income in result.income.values_mut() {
            *income = money(units(*income));
        }
        result
    }
}

fn units(value: Money) -> i128 {
    let mut value = value.trunc_with_scale(3);
    value.rescale(3);
    value.mantissa()
}

fn money(units: i128) -> Money {
    Money::from_i128_with_scale(units, 3)
}

fn split<K: Ord>(amount: i128, weights: BTreeMap<K, i128>) -> Vec<(K, i128)> {
    let total = weights.values().sum::<i128>();
    let mut shares: Vec<_> = weights
        .into_iter()
        .map(|(key, weight)| (key, amount * weight / total))
        .collect();
    let remainder = amount - shares.iter().map(|(_, value)| value).sum::<i128>();
    for (_, value) in shares.iter_mut().take(remainder as usize) {
        *value += 1;
    }
    shares
}
