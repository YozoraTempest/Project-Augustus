// SPDX-License-Identifier: GPL-3.0-only

use super::{LedgerFlags, View, ledger::factor};
use crate::{MerchantAssignment, ModifierKey, Money, TradeFlow, TradeNode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeSummary {
    /// Resolve the static map anchor by node ID before using the fallback.
    pub id: String,
    pub fallback_province: u32,
    pub flags: LedgerFlags,
    pub leader: Option<String>,
    pub value: Money,
    pub local: Money,
    pub incoming: Money,
    pub outgoing: Money,
    pub power: Money,
    pub share_percent: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeOverviewNode {
    pub summary: TradeSummary,
    pub countries: BTreeMap<String, TradeShare>,
    pub home: bool,
    pub mission: Option<MerchantAssignment>,
    pub collection: Money,
    pub assignments: Vec<MerchantAssignment>,
    pub can_recall: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeShare {
    pub power: Money,
    pub share_percent: Money,
}

impl View<'_> {
    pub(super) fn trade_ledger(&self, neighbors: &HashSet<&str>) -> Vec<TradeSummary> {
        self.trade_rows(neighbors, |summary, _, _, _| summary)
    }

    pub(super) fn trade_overview(&self) -> Vec<TradeOverviewNode> {
        let s = self.world;
        let own = self.viewer.own();
        self.trade_rows(&self.neighbors(), |summary, node, flow, powers| {
            let countries = powers
                .into_iter()
                .map(|(tag, power)| {
                    (
                        tag.into(),
                        TradeShare {
                            power,
                            share_percent: percent(power, summary.power),
                        },
                    )
                })
                .collect();
            let id = &summary.id;
            let mut assignments = vec![];
            if let Some(tag) = own {
                assignments.extend(
                    std::iter::once(MerchantAssignment::Collect)
                        .chain(
                            node.outgoing
                                .iter()
                                .map(|target| MerchantAssignment::Steer {
                                    target: target.clone(),
                                }),
                        )
                        .filter(|order| s.quote_merchant(tag, id, Some(order)).is_ok()),
                );
            }
            TradeOverviewNode {
                home: own.is_some_and(|t| s.main_trade_node(t) == Some(id)),
                mission: own.and_then(|t| s.country(t)?.merchants.get(id)).cloned(),
                collection: own
                    .and_then(|t| flow.collected.get(t))
                    .copied()
                    .unwrap_or_default(),
                assignments,
                can_recall: own.is_some_and(|t| s.quote_merchant(t, id, None).is_ok()),
                summary,
                countries,
            }
        })
    }

    fn trade_rows<T>(
        &self,
        neighbors: &HashSet<&str>,
        mut build: impl FnMut(TradeSummary, &TradeNode, &TradeFlow, BTreeMap<&str, Money>) -> T,
    ) -> Vec<T> {
        let s = self.world;
        let projection = s.trade_projection();
        let mut rows = vec![];
        for (id, node) in s.trade_graph().nodes() {
            if !self.viewer.observer() && !node.members.iter().any(|&p| self.explored(p)) {
                continue;
            }
            let flow = &projection.nodes[id];
            // Keep ledger power in full decimal units. The flow simulation
            // internally scales and rounds power for its allocation algorithm.
            let mut powers = BTreeMap::<&str, Money>::new();
            for &province in &node.members {
                let Some(tag) = s.province(province).and_then(|p| p.owner.as_deref()) else {
                    continue;
                };
                let flat = s
                    .province_modifier_breakdown(province, ModifierKey::ProvinceTradePowerValue)
                    .unwrap()
                    .flat_total;
                let power = s
                    .province_modifier_breakdown(province, ModifierKey::ProvinceTradePowerModifier)
                    .unwrap()
                    .apply((Money::ONE + flat).max(Money::ZERO), Money::ZERO);
                *powers.entry(tag).or_default() += power;
            }
            for (tag, power) in &mut powers {
                *power *= factor(s, tag, ModifierKey::GlobalTradePower);
            }
            let power: Money = powers.values().copied().sum();
            let leader = powers.iter().max_by_key(|(_, p)| *p).map(|(&tag, _)| tag);

            let summary = TradeSummary {
                id: id.clone(),
                fallback_province: node.members.first().copied().unwrap_or_default(),
                flags: LedgerFlags {
                    known: true,
                    neighbor: leader.is_some_and(|t| neighbors.contains(t)),
                    at_war: leader.is_some_and(|t| s.wars_of(t).next().is_some()),
                },
                leader: leader.map(str::to_owned),
                value: flow.local + flow.incoming,
                local: flow.local,
                incoming: flow.incoming,
                outgoing: flow.outgoing.values().copied().sum(),
                power,
                share_percent: percent(
                    self.viewer
                        .own()
                        .and_then(|t| powers.get(t))
                        .copied()
                        .unwrap_or_default(),
                    power,
                ),
            };
            rows.push(build(summary, node, flow, powers));
        }
        rows
    }
}

fn percent(amount: Money, total: Money) -> Money {
    amount.checked_div(total).unwrap_or_default() * Money::from(100)
}
