// SPDX-License-Identifier: GPL-3.0-only
use super::{
    TradeShares, TradeTransfers, TradeWeights, World,
    ledger::{Batch, Flow, Price},
    money, units,
};
use crate::{MerchantAssignment, ModifierBreakdown, ModifierKey, Money};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Baseline<'a> {
    price: &'a Price,
    flow: &'a Flow,
    assignment: Option<&'a MerchantAssignment>,
}

/// 候选订单借用账本中已经分账的节点。节点号沿用全图拓扑序，
/// 只有改派点及收到不同贸易值的下游需要重新分配。
pub(super) struct TradeForecast<'a> {
    world: &'a World,
    batch: &'a Batch,
    tag: &'a str,
    actor: usize,
    efficiency: ModifierBreakdown,
    nodes: Vec<Option<Baseline<'a>>>,
    income: BTreeMap<usize, Money>,
}

impl<'a> TradeForecast<'a> {
    pub(super) fn new(world: &'a World, tag: &'a str, batch: &'a Batch, nodes: &[&str]) -> Self {
        let graph = world.trade_graph();
        let mut forecast = Self {
            world,
            tag,
            batch,
            actor: world.countries.offset(tag).expect("trading country"),
            efficiency: world
                .country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
                .unwrap(),
            nodes: vec![None; graph.order.len()],
            income: BTreeMap::new(),
        };
        let assignments = &world.countries[tag].merchants;
        for &id in nodes {
            let i = graph.position[id];
            let price = batch.price(world, i);
            let flow = batch.settle(world, i);
            let assignment = assignments.get(id);
            let income = forecast.collected(id, &flow.shares, assignment);
            if income != Money::ZERO {
                forecast.income.insert(i, income);
            }
            forecast.nodes[i] = Some(Baseline {
                price,
                flow,
                assignment,
            });
        }
        forecast
    }

    pub(super) fn income(&self) -> Money {
        money(units(self.income.values().copied().sum()))
    }

    /// 侧栏只取派驻节点。账本内的权重为双倍整数，换回面板单位后按节点总流出封顶。
    pub(super) fn merchant_amounts(&self) -> BTreeMap<String, Money> {
        let home = self.world.main_trade_node(self.tag);
        self.world
            .countries
            .at(self.actor)
            .merchants
            .iter()
            .filter_map(|(id, order)| {
                let &i = self.world.trade_graph().position.get(id)?;
                let node = self.nodes[i]?;
                let amount = match order {
                    MerchantAssignment::Collect => self.income.get(&i).copied().unwrap_or_default(),
                    MerchantAssignment::Steer { .. } if home == Some(id.as_str()) => Money::ZERO,
                    MerchantAssignment::Steer { .. } => {
                        let mut total = 0;
                        let mut own = 0;
                        for &(actor, power) in node.price.power.iter().chain(&node.price.bonuses) {
                            total += power;
                            if actor == self.actor {
                                own += power;
                            }
                        }
                        World::transferred_amount(
                            money(node.flow.available),
                            money(own) / Money::TWO,
                            money(total) / Money::TWO,
                            money(node.flow.outgoing.iter().map(|&(_, n)| n).sum()),
                        )
                    }
                };
                Some((id.clone(), amount))
            })
            .collect()
    }

    pub(super) fn merchant_income(
        &self,
        id: &str,
        assignment: Option<&MerchantAssignment>,
    ) -> Money {
        let Some(&i) = self.world.trade_graph().position.get(id) else {
            return self.income();
        };
        let Some(node) = self.nodes[i] else {
            return self.income();
        };
        let mut powers = node
            .price
            .power
            .iter()
            .map(|&(actor, value)| (self.world.countries.at(actor).tag(), value))
            .collect::<BTreeMap<_, _>>();
        for &(actor, bonus) in &node.price.bonuses {
            if actor != self.actor {
                *powers
                    .entry(self.world.countries.at(actor).tag())
                    .or_default() += bonus;
            }
        }
        if assignment.is_some() {
            let bonus = self
                .world
                .merchant_bonus_with(|| self.batch.global_power(self.world, self.tag));
            if bonus > 0 {
                *powers.entry(self.tag).or_default() += bonus;
            }
        }
        let weights = self
            .batch
            .weights(self.world, id, &powers, Some((self.tag, assignment)));
        self.replace_income(i, weights, assignment)
    }

    pub(super) fn protection_income(&self, id: &str, fleet: u32) -> Money {
        let i = self.world.trade_graph().position[id];
        let Some(node) = self.nodes[i] else {
            return self.income();
        };
        let mut powers = self.batch.patrol_power(self.world, id, fleet);
        for &(actor, bonus) in &node.price.bonuses {
            *powers
                .entry(self.world.countries.at(actor).tag())
                .or_default() += bonus;
        }
        let weights = self.batch.weights(self.world, id, &powers, None);
        self.replace_income(i, weights, node.assignment)
    }

    fn collected(
        &self,
        id: &str,
        shares: &TradeShares<usize>,
        assignment: Option<&MerchantAssignment>,
    ) -> Money {
        let amount = shares
            .iter()
            .find_map(|&(tag, amount)| (tag == Some(self.actor) && amount != 0).then_some(amount));
        amount.map_or(Money::ZERO, |amount| {
            let base = self
                .world
                .trade_collection_base(self.tag, id, money(amount), assignment);
            self.efficiency.apply(base, Money::ZERO).max(Money::ZERO)
        })
    }

    fn add_incoming(
        &self,
        pending: &mut BTreeMap<usize, i128>,
        outgoing: &TradeTransfers<usize>,
        sign: i128,
    ) {
        for &(target, amount) in outgoing {
            if amount != 0 && self.nodes[target].is_some() {
                *pending.entry(target).or_default() += sign * amount;
            }
        }
    }

    fn replace_income(
        &self,
        changed: usize,
        weights: TradeWeights<usize>,
        assignment: Option<&MerchantAssignment>,
    ) -> Money {
        let mut pending = BTreeMap::from([(changed, 0)]);
        let mut incomes = self.income.clone();
        let mut proposal = Some((weights, assignment));
        while let Some((i, delta)) = pending.pop_first() {
            let node = self.nodes[i].unwrap();
            let (weights, assignment) = if let Some(first) = proposal.take() {
                first
            } else if delta != 0 {
                (node.price.weights.clone(), node.assignment)
            } else {
                continue;
            };
            let (shares, outgoing) = weights.distribute(node.flow.available + delta);
            let income = self.collected(&self.world.trade_graph().order[i], &shares, assignment);
            if income == Money::ZERO {
                incomes.remove(&i);
            } else {
                incomes.insert(i, income);
            }
            self.add_incoming(&mut pending, &node.flow.outgoing, -1);
            self.add_incoming(&mut pending, &outgoing, 1);
        }
        money(units(incomes.into_values().sum()))
    }
}
