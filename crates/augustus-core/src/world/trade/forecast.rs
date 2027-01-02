// SPDX-License-Identifier: GPL-3.0-only
use super::{
    TradeLedger, TradeShares, TradeTransfers, TradeWeights, World,
    ledger::{Batch, Flow, Price},
    money, units,
};
use crate::{
    FleetMission, MerchantAssignment, ModifierBreakdown, ModifierKey, Money, ProtectTradeNodeQuote,
};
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
    /// 返回本国舰队抵达各候选节点后的力量、份额和月收入变化。现有护航点同时撤出该舰队。
    /// `destinations` 由查询方按席位筛选，账本不对外返回其他国家的明细。
    pub(crate) fn protection_quotes(
        &mut self,
        world: &World,
        tag: &str,
        fleet: u32,
        destinations: &[&str],
    ) -> Vec<ProtectTradeNodeQuote> {
        if destinations.is_empty() {
            return Vec::new();
        }
        let selected = &world.fleets()[&fleet];
        let can_patrol = world.has_light(fleet)
            && !selected.retreating
            && !world.fleet_engaged(fleet)
            && world.embarked_armies(fleet).next().is_none();
        let privateering = if can_patrol && world.economy_rules.privateering.is_some() {
            world.privateer_destinations(selected)
        } else {
            Default::default()
        };
        let nodes = world.trade_income_nodes(
            tag,
            destinations
                .iter()
                .copied()
                .filter(|id| privateering.contains(id)),
        );
        let forecast = self.forecast(world, tag, &nodes);
        let graph = world.trade_graph();
        let current_income = forecast.income();
        let source = selected
            .mission
            .as_ref()
            .map(FleetMission::node_id)
            .filter(|id| can_patrol && world.trade_seas(id).contains(&selected.province))
            .map(|id| graph.position[id]);
        let departure = source.and_then(|i| {
            let id = &graph.order[i];
            let node = forecast.nodes[i]?;
            let powers = forecast.patrol_powers(id, fleet, false);
            Some((
                i,
                forecast.mission_weights(id, &powers, fleet, false),
                node.assignment,
            ))
        });
        let share = |own: i128, total| (own * 1000).checked_div(total).unwrap_or_default() as i64;
        destinations
            .iter()
            .map(|&id| {
                let i = graph.position[id];
                let price = forecast.batch.price(world, i);
                let own = |pairs: &[(usize, i128)]| {
                    pairs
                        .iter()
                        .find(|(a, _)| *a == forecast.actor)
                        .map_or(0, |x| x.1)
                };
                let total = |pairs: &[(usize, i128)]| pairs.iter().map(|x| x.1).sum::<i128>();
                let current = own(&price.effective);
                let denominator = total(&price.effective) + total(&price.weights.pirates);
                let evaluate = |weights: TradeWeights<usize>| {
                    let mut pending = BTreeMap::new();
                    if let Some((s, _, _)) = departure {
                        pending.insert(s, 0);
                    }
                    let mut arrival = forecast.nodes[i].map(|node| {
                        pending.insert(i, 0);
                        (weights, node.assignment)
                    });
                    forecast.replace_income(pending, |changed| {
                        if changed == i {
                            arrival.take()
                        } else {
                            departure
                                .as_ref()
                                .filter(|(s, _, _)| *s == changed)
                                .map(|(_, w, a)| (w.clone(), *a))
                        }
                    }) - current_income
                };
                let mut quote = ProtectTradeNodeQuote {
                    node_id: id.into(),
                    has_merchant: world.countries[tag].merchants.contains_key(id),
                    current_node_power: money(current) / Money::TWO,
                    current_share_permille: share(current, denominator),
                    projected_share_permille: share(current, denominator),
                    fleet_added_power: Money::ZERO,
                    projected_monthly_income_delta: Money::ZERO,
                    privateer: None,
                };
                if can_patrol {
                    let without = forecast.patrol_powers(id, fleet, false);
                    let powers = forecast.patrol_powers(id, fleet, true);
                    let added = powers.get(tag).copied().unwrap_or_default();
                    let weights = forecast.mission_weights(id, &powers, fleet, false);
                    quote.fleet_added_power =
                        money(added - without.get(tag).copied().unwrap_or_default()) / Money::TWO;
                    quote.projected_share_permille = share(
                        added,
                        powers.values().sum::<i128>() + total(&weights.pirates),
                    );
                    quote.projected_monthly_income_delta = evaluate(weights);
                    if privateering.contains(id)
                        && world.privateering_permitted_by_truce(
                            tag,
                            id,
                            world.government_eval_date(),
                        )
                    {
                        let weights = forecast.mission_weights(id, &without, fleet, true);
                        let power = own(&weights.pirates);
                        let prior = own(&price.weights.pirates);
                        let absent = forecast.mission_weights(id, &without, fleet, false);
                        quote.privateer = Some(crate::query::PrivateerQuote {
                            current_power: money(prior) / Money::TWO,
                            added_power: money(power - own(&absent.pirates)) / Money::TWO,
                            current_share_permille: share(prior, denominator),
                            projected_share_permille: share(
                                power,
                                without.values().sum::<i128>() + total(&weights.pirates),
                            ),
                            income_delta: evaluate(weights),
                        });
                    }
                }
                quote
            })
            .collect()
    }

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
        let mut changed = forecast.batch.affected_sources(
            world,
            national.then_some(forecast.actor),
            &mut Default::default(),
        );
        changed.extend(sources.iter().map(|&id| graph.position[id]));
        let mut replacements = BTreeMap::new();
        let mut pending = BTreeMap::new();
        for id in nodes {
            let i = graph.position[id];
            let old = forecast.nodes[i].unwrap().price;
            // A merchant or patrol can participate where its country owns no
            // province. Include those nodes on the same terms as the commit.
            let national_input =
                national && old.participants.binary_search(&forecast.actor).is_ok();
            let propagated = world
                .propagation_sources(id)
                .any(|target| changed.contains(&graph.position[target]));
            let home_changed = world.economy_rules.trade_power_home_bonus != Money::ZERO
                && old.participants.iter().any(|&actor| {
                    let country = world.countries.at(actor);
                    world.main_trade_node(country.tag()) == Some(id)
                        && country.merchants != next.countries.at(actor).merchants
                });
            if !changed.contains(&i)
                && !propagated
                && !old.dynamic
                && !efficiency_changed
                && !national_input
                && !home_changed
            {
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
        forecast.changed_income(changes)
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
            let income = forecast.collected(id, &flow.shares, assignment)
                + world.privateer_receipt(&flow.spoils, forecast.actor);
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
                    MerchantAssignment::Collect => {
                        self.collected(id, &node.flow.shares, Some(order))
                    }
                    MerchantAssignment::Steer { .. } if home == Some(id.as_str()) => Money::ZERO,
                    MerchantAssignment::Steer { .. } => {
                        let mut total: i128 = node
                            .price
                            .weights
                            .pirates
                            .iter()
                            .map(|(_, power)| *power)
                            .sum();
                        let mut own = 0;
                        for &(actor, power) in &node.price.effective {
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
        let home = self.world.main_trade_node(self.tag).filter(|&home| {
            self.world.economy_rules.trade_power_home_bonus != Money::ZERO
                && self.nodes[self.world.trade_graph().position[home]].is_some()
        });
        if self.nodes[i].is_none() && home.is_none() {
            return self.income();
        }
        if self
            .world
            .countries
            .at(self.actor)
            .merchants
            .contains_key(id)
            != assignment.is_some()
            && !self.world.trading_policy_rules().policies.is_empty()
        {
            let mut candidate = self.world.clone();
            if candidate
                .set_merchant(self.tag, id.into(), assignment.cloned())
                .is_ok()
            {
                let batch = Batch::new(&candidate);
                let graph = candidate.trade_graph();
                let mut pending = BTreeMap::new();
                if self.nodes[i].is_some() {
                    pending.insert(i, 0);
                }
                if let Some(home) = home {
                    pending.insert(graph.position[home], 0);
                }
                let mut replacements = pending
                    .keys()
                    .map(|&index| {
                        let price = batch.price(&candidate, index);
                        let order = candidate
                            .countries
                            .at(self.actor)
                            .merchants
                            .get(&graph.order[index]);
                        (index, (price.weights.clone(), order))
                    })
                    .collect::<BTreeMap<_, _>>();
                return self.replace_income(pending, |index| replacements.remove(&index));
            }
        }
        self.changed_income(&BTreeMap::from([(
            id,
            NodeChange {
                assignments: [(self.tag, assignment)].into(),
                ..Default::default()
            },
        )]))
    }

    fn changed_income(&self, changes: &BTreeMap<&str, NodeChange<'_>>) -> Money {
        let graph = self.world.trade_graph();
        let mut orders = BTreeMap::new();
        let mut pending = BTreeMap::new();
        for (&id, change) in changes {
            let i = graph.position[id];
            if self.nodes[i].is_some() {
                pending.insert(i, change.local);
            }
            for (&tag, &assignment) in &change.assignments {
                let missions = orders
                    .entry(tag)
                    .or_insert_with(|| self.world.countries[tag].merchants.clone());
                if let Some(order) = assignment {
                    missions.insert(id.to_owned(), order.clone());
                } else {
                    missions.remove(id);
                }
                if self.world.economy_rules.trade_power_home_bonus != Money::ZERO
                    && let Some(home) = self.world.main_trade_node(tag)
                    && self.nodes[graph.position[home]].is_some()
                {
                    pending.entry(graph.position[home]).or_insert(0);
                }
            }
        }
        let missions = |tag: &str| {
            orders
                .get(tag)
                .unwrap_or_else(|| &self.world.countries[tag].merchants)
        };
        let mut replacements = BTreeMap::new();
        for &i in pending.keys() {
            let id = graph.order[i].as_str();
            let node = self.nodes[i].unwrap();
            let empty = NodeChange::default();
            let change = changes.get(id).unwrap_or(&empty);
            let weights = self.candidate_weights(id, node, change, missions);
            replacements.insert(i, (weights, missions(self.tag).get(id)));
        }
        self.replace_income(pending, |i| replacements.remove(&i))
    }

    fn candidate_weights<'b>(
        &self,
        id: &str,
        node: Baseline<'_>,
        change: &NodeChange<'_>,
        missions: impl Fn(&str) -> &'b BTreeMap<String, MerchantAssignment>,
    ) -> TradeWeights<usize> {
        let mut powers = node
            .price
            .power
            .iter()
            .map(|&(actor, value)| (self.world.countries.at(actor).tag(), value))
            .collect::<BTreeMap<_, _>>();
        for (&tag, &amount) in &change.power {
            let power = powers.entry(tag).or_default();
            *power += amount;
            if *power <= 0 {
                powers.remove(tag);
            }
        }
        for &(actor, bonus) in &node.price.bonuses {
            let tag = self.world.countries.at(actor).tag();
            if !change.assignments.contains_key(tag) {
                *powers.entry(tag).or_default() += bonus;
            }
        }
        for (&tag, order) in &change.assignments {
            if order.is_none() {
                continue;
            }
            let bonus = self
                .world
                .merchant_bonus_with(tag, id, || self.batch.global_power(self.world, tag));
            if bonus > 0 {
                *powers.entry(tag).or_default() += bonus;
            }
        }
        self.world
            .apply_merchant_factors(id, &mut powers, &missions, None);
        self.batch
            .weights(self.world, id, &powers, |tag| missions(tag).get(id))
    }

    pub(super) fn protection_income(&self, id: &str, fleet: u32) -> Money {
        let i = self.world.trade_graph().position[id];
        let Some(node) = self.nodes[i] else {
            return self.income();
        };
        let powers = self.patrol_powers(id, fleet, true);
        self.replace_one(i, self.patrol_weights(id, &powers), node.assignment)
    }

    fn patrol_powers(&self, id: &str, fleet: u32, add: bool) -> BTreeMap<&'a str, i128> {
        let world = self.world;
        let mut powers = self.batch.patrol_power(world, id, fleet, add);
        let i = world.trade_graph().position[id];
        for &(actor, bonus) in &self.batch.price(world, i).bonuses {
            *powers
                .entry(self.world.countries.at(actor).tag())
                .or_default() += bonus;
        }
        world.apply_merchant_factors(id, &mut powers, |tag| &world.countries[tag].merchants, None);
        powers
    }

    fn mission_weights(
        &self,
        id: &str,
        powers: &BTreeMap<&'a str, i128>,
        fleet: u32,
        raid: bool,
    ) -> TradeWeights<usize> {
        let mut weights = self.patrol_weights(id, powers);
        if raid
            || matches!(
                self.world.fleets()[&fleet].mission,
                Some(FleetMission::Privateer { .. })
            )
        {
            let raiders = self
                .world
                .trade_patrol_fleets(&self.batch.patrols, id)
                .filter_map(|(i, f)| {
                    (i != fleet && self.world.active_privateer(i, f, id)).then_some(f)
                })
                .chain(raid.then(|| &self.world.fleets()[&fleet]));
            weights.pirates = self
                .world
                .privateer_weights(powers, raiders)
                .into_iter()
                .map(|(tag, p)| (self.world.countries.offset(tag).unwrap(), p))
                .collect();
        }
        weights
    }

    fn patrol_weights(&self, id: &str, powers: &BTreeMap<&'a str, i128>) -> TradeWeights<usize> {
        self.batch.weights(self.world, id, powers, |tag| {
            self.world.countries[tag].merchants.get(id)
        })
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
            let super::Distribution {
                shares,
                outgoing,
                spoils,
            } = weights.distribute(node.flow.available + delta);
            let income = self.collected(&self.world.trade_graph().order[i], &shares, assignment)
                + self.world.privateer_receipt(&spoils, self.actor);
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
