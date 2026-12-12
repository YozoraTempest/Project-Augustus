// SPDX-License-Identifier: GPL-3.0-only
use std::collections::BTreeMap;

use crate::{
    DirtyDomains, MerchantAssignment, ModifierKey, Money, ProvinceKind, TradeError, TradeGraph,
    TradeProjection,
    compute::{BatchSize, per_owner},
};

use super::World;

struct TradeInput<'a> {
    local: i128,
    power: BTreeMap<&'a str, i128>,
}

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
            usize::try_from(
                Money::from(self.economy_rules.base_merchants)
                    + self.country_flat(tag, ModifierKey::Merchants),
            )
            .unwrap_or_default()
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
        let mut options = Vec::new();
        for node in nodes {
            let mut assignments = vec![None, Some(MerchantAssignment::Collect)];
            if let Some(definition) = self.trade_graph.nodes().get(node) {
                assignments.extend(definition.outgoing.iter().map(|target| {
                    Some(MerchantAssignment::Steer {
                        target: target.clone(),
                    })
                }));
            }
            for assignment in assignments {
                if country.merchants.get(node) != assignment.as_ref()
                    && self.quote_merchant(tag, node, assignment.as_ref()).is_ok()
                {
                    options.push((node, assignment));
                }
            }
        }
        if options.is_empty() {
            return None;
        }
        // 同一国的备选订单共用当前各节点的产值和贸易力量；下一国仍读取已提交的商人订单。
        let inputs = self.trade_inputs();
        let mut best_income = self.project_trade_income(tag, &inputs, None);
        let incomes = per_owner(
            &options,
            if inputs.len() >= 32 { 4 } else { usize::MAX },
            BatchSize::Ordinary,
            |_| 1,
            |(node, assignment)| {
                self.project_trade_income(tag, &inputs, Some((tag, node, assignment.as_ref())))
            },
        );
        let mut best = None;
        for ((node, assignment), income) in options.into_iter().zip(incomes) {
            if income > best_income {
                best_income = income;
                best = Some((node.to_owned(), assignment));
            }
        }
        best
    }

    pub(crate) fn highest_trade_node(&self) -> Option<(String, String)> {
        let inputs = self.trade_inputs();
        let projection = self.project_trade(&inputs, None, None);
        let (node, _) = projection
            .nodes
            .iter()
            .max_by_key(|(_, f)| f.local + f.incoming)?;
        let index = self.trade_graph.order.iter().position(|id| id == node)?;
        let leader = inputs[index]
            .power
            .iter()
            .max_by_key(|(_, v)| *v)
            .map_or("", |(t, _)| *t);
        Some((node.clone(), leader.into()))
    }
    pub fn trade_projection(&self) -> TradeProjection {
        self.project_trade(&self.trade_inputs(), None, None)
    }

    pub(super) fn trade_income(&self, tag: &str) -> Money {
        self.project_trade_income(tag, &self.trade_inputs(), None)
    }

    fn project_trade_income(
        &self,
        tag: &str,
        inputs: &[TradeInput<'_>],
        change: Option<(&str, &str, Option<&MerchantAssignment>)>,
    ) -> Money {
        self.project_trade(inputs, change, Some(tag))
            .income
            .remove(tag)
            .unwrap_or_default()
    }

    pub(crate) fn node_power(&self, province: u32, tag: &str) -> Option<(i64, bool)> {
        let node = self.trade_graph.province_node(province)?;
        let input = self.trade_input(node);
        let total: i128 = input.power.values().sum();
        let power = input.power.get(tag).copied().unwrap_or_default();
        Some((
            i64::try_from((power * 1000).checked_div(total)?).ok()?,
            input
                .power
                .iter()
                .max_by_key(|(_, v)| *v)
                .is_some_and(|(&t, _)| t == tag),
        ))
    }
    fn trade_inputs(&self) -> Vec<TradeInput<'_>> {
        self.trade_graph
            .order
            .iter()
            .map(|id| self.trade_input(id))
            .collect()
    }
    fn trade_input(&self, id: &str) -> TradeInput<'_> {
        let mut local = Money::ZERO;
        let mut power = BTreeMap::<&str, i128>::new();
        for &id in &self.trade_graph.nodes()[id].members {
            if !self.active_provinces.contains(&id) {
                continue;
            }
            let province = &self.provinces[&id];
            if province.kind != ProvinceKind::Land {
                continue;
            }
            if let Some((_, value)) = self.province_goods_output(id) {
                local += value.max(Money::ZERO);
            }
            if let Some(owner) = province.owner.as_deref() {
                let flat = self
                    .province_modifier_breakdown(id, ModifierKey::ProvinceTradePowerValue)
                    .unwrap()
                    .flat_total;
                let local = self
                    .province_modifier_breakdown(id, ModifierKey::ProvinceTradePowerModifier)
                    .unwrap()
                    .apply((Money::ONE + flat).max(Money::ZERO), Money::ZERO);
                *power.entry(owner).or_default() += units(local) * 2;
            }
        }
        for (tag, n) in &mut power {
            *n = *n * i128::from(self.country_factor(tag, ModifierKey::GlobalTradePower)) / 1000;
        }
        power.retain(|_, v| *v > 0);
        TradeInput {
            local: units(local / Money::from(12)),
            power,
        }
    }

    fn project_trade(
        &self,
        inputs: &[TradeInput<'_>],
        change: Option<(&str, &str, Option<&MerchantAssignment>)>,
        income_for: Option<&str>,
    ) -> TradeProjection {
        let mut result = TradeProjection::default();
        let efficiency = income_for.map(|tag| {
            self.country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
                .unwrap()
        });
        for (id, input) in self.trade_graph.order.iter().zip(inputs) {
            let node = &self.trade_graph.nodes()[id];
            let flow = result.nodes.entry(id.clone()).or_default();
            let available = input.local + units(flow.incoming);
            flow.local = money(input.local);
            let mut collectors = BTreeMap::new();
            let mut transfer = 0;
            let mut steering = BTreeMap::<&str, i128>::new();
            for (&tag, &power) in &input.power {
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
                        let weight = power
                            * i128::from(self.country_factor(tag, ModifierKey::TradeSteering))
                            / 1000;
                        if weight > 0 {
                            *steering.entry(target.as_str()).or_default() += weight;
                        }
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
                    if income_for.is_none() {
                        flow.collected.insert(tag.to_owned(), money(amount));
                    }
                    if amount != 0 && income_for.is_none_or(|country| tag == country) {
                        let income = match &efficiency {
                            Some(rate) => rate.apply(money(amount), Money::ZERO),
                            None => self
                                .country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
                                .unwrap()
                                .apply(money(amount), Money::ZERO),
                        }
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
