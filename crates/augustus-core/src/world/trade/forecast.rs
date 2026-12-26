// SPDX-License-Identifier: GPL-3.0-only
use super::{
    TradeLedger, TradeShares, TradeTransfers, TradeWeights, World,
    ledger::{Batch, Flow, Price},
    money, units,
};
use crate::{MerchantAssignment, ModifierBreakdown, ModifierKey, Money};
use std::collections::BTreeMap;

/// 同一节点的净变化。local 为月价值千分单位，power 为节点倍率与殖民转移后、
/// 商人加成前的双倍内部权重。派驻表缺项表示沿用，显式 None 表示撤回。
#[derive(Default)]
pub(in crate::world) struct NodeChange<'a> {
    pub local: i128,
    pub power: BTreeMap<&'a str, i128>,
    pub assignments: BTreeMap<&'a str, Option<&'a MerchantAssignment>>,
}

impl TradeLedger {
    /// The candidate owns its own region/account caches. Reprice only changed
    /// sources, including other owners' recalls, then merge their downstream deltas.
    pub(in crate::world) fn company_income(
        &mut self,
        world: &World,
        next: &World,
        tag: &str,
        sources: &std::collections::BTreeSet<&str>,
        national: bool,
    ) -> (Money, Money) {
        let nodes = world.trade_income_nodes(tag, sources.iter().copied());
        let mut forecast = self.forecast(world, tag, &nodes);
        let before = forecast.income();
        let efficiency = next
            .country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
            .unwrap();
        let efficiency_changed = forecast.efficiency != efficiency;
        forecast.efficiency = efficiency;
        let candidate = Batch::new(next);
        let graph = world.trade_graph();
        let mut replacements = BTreeMap::new();
        let mut pending = BTreeMap::new();
        for id in nodes {
            let i = graph.position[id];
            let old = forecast.nodes[i].unwrap().price;
            // A merchant or patrol can participate where its country owns no
            // province. Include those nodes on the same terms as the commit.
            let national_input =
                national && old.participants.binary_search(&forecast.actor).is_ok();
            if !sources.contains(id) && !old.dynamic && !efficiency_changed && !national_input {
                continue;
            }
            let price = candidate.price(next, i);
            pending.insert(i, price.local - old.local);
            replacements.insert(
                i,
                (price.weights.clone(), next.countries[tag].merchants.get(id)),
            );
        }
        (
            before,
            forecast.replace_income(pending, |i| replacements.remove(&i)),
        )
    }

    /// 所有直接变化点及新旧收集点的上游都要结算。下游只需覆盖能到达收集点的路径。
    #[allow(
        dead_code,
        reason = "entry point for trade company and investment quotes"
    )]
    pub(in crate::world) fn quote_income(
        &mut self,
        world: &World,
        tag: &str,
        changes: &BTreeMap<&str, NodeChange<'_>>,
    ) -> Money {
        let nodes = world.trade_income_nodes(tag, changes.keys().copied());
        let forecast = self.forecast(world, tag, &nodes);
        let graph = world.trade_graph();
        // 队列从各点的本地差额开始，同一拓扑序号再累加所有上游的流出变化。
        let pending = changes
            .iter()
            .map(|(&id, change)| (graph.position[id], change.local))
            .collect();
        forecast.replace_income(pending, |i| {
            let id = graph.order[i].as_str();
            let change = changes.get(id)?;
            let node = forecast.nodes[i]?;
            let weights = forecast.candidate_weights(
                id,
                node,
                change.power.iter().map(|(&tag, &delta)| (tag, delta)),
                |tag| change.assignments.get(tag).copied(),
                change
                    .assignments
                    .iter()
                    .filter_map(|(&tag, order)| order.is_some().then_some(tag)),
            );
            let assignment = change
                .assignments
                .get(tag)
                .copied()
                .unwrap_or(node.assignment);
            Some((weights, assignment))
        })
    }
}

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
        // Arrival may select the default. A recall also removes the old node
        // factor. Reprice that source only, retaining all unaffected flows.
        if node.assignment.is_some() != assignment.is_some()
            && !self.world.trading_policy_rules().policies.is_empty()
        {
            let mut candidate = self.world.clone();
            if candidate
                .set_merchant(self.tag, id.into(), assignment.cloned())
                .is_ok()
            {
                let batch = Batch::new(&candidate);
                return self.replace_one(i, batch.price(&candidate, i).weights.clone(), assignment);
            }
        }
        let weights = self.candidate_weights(
            id,
            node,
            std::iter::empty(),
            |tag| (tag == self.tag).then_some(assignment),
            assignment.map(|_| self.tag).into_iter(),
        );
        self.replace_one(i, weights, assignment)
    }

    fn candidate_weights<'b>(
        &'b self,
        id: &str,
        node: Baseline<'_>,
        delta: impl Iterator<Item = (&'b str, i128)>,
        proposed: impl Fn(&str) -> Option<Option<&'b MerchantAssignment>>,
        assigned: impl Iterator<Item = &'b str>,
    ) -> TradeWeights<usize> {
        let mut powers = node
            .price
            .power
            .iter()
            .map(|&(actor, value)| (self.world.countries.at(actor).tag(), value))
            .collect::<BTreeMap<_, _>>();
        for (tag, amount) in delta {
            let power = powers.entry(tag).or_default();
            *power += amount;
            if *power <= 0 {
                powers.remove(tag);
            }
        }
        for &(actor, bonus) in &node.price.bonuses {
            let tag = self.world.countries.at(actor).tag();
            if proposed(tag).is_none() {
                *powers.entry(tag).or_default() += bonus;
            }
        }
        for tag in assigned {
            let bonus = self.world.merchant_bonus_with(|| {
                self.batch.global_power(self.world, tag) + self.world.policy_power(tag, id)
            });
            if bonus > 0 {
                *powers.entry(tag).or_default() += bonus;
            }
        }
        self.batch.weights(self.world, id, &powers, |tag| {
            proposed(tag).unwrap_or_else(|| self.world.countries[tag].merchants.get(id))
        })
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
        let weights = self.batch.weights(self.world, id, &powers, |tag| {
            self.world.countries[tag].merchants.get(id)
        });
        self.replace_one(i, weights, node.assignment)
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

    fn replace_one(
        &self,
        changed: usize,
        weights: TradeWeights<usize>,
        assignment: Option<&MerchantAssignment>,
    ) -> Money {
        let mut proposal = Some((weights, assignment));
        self.replace_income(BTreeMap::from([(changed, 0)]), |_| proposal.take())
    }

    fn replace_income<'b>(
        &self,
        mut pending: BTreeMap<usize, i128>,
        mut proposal: impl FnMut(usize) -> Option<(TradeWeights<usize>, Option<&'b MerchantAssignment>)>,
    ) -> Money {
        let mut incomes = self.income.clone();
        while let Some((i, delta)) = pending.pop_first() {
            let node = self.nodes[i].unwrap();
            let (weights, assignment) = if let Some(replacement) = proposal(i) {
                replacement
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
