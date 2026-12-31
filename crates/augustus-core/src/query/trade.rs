// SPDX-License-Identifier: GPL-3.0-only

use super::{LedgerFlags, LedgerPolicy, View};
use crate::{
    GameDate, MerchantAssignment, Money, TradeFlow, TradeNode, TradeProjection, World,
    sync::SeatSyncTarget,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeSummary {
    pub complete: bool,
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
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub privateer_income: Money,
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub privateer_power: Money,
    pub transferred: Money,
    pub propagating: Money,
    pub toward_collection: bool,
    pub in_range: bool,
    pub assignments: Vec<MerchantAssignment>,
    pub can_recall: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeShare {
    pub power: Money,
    pub share_percent: Money,
}

enum TradeVisibility {
    LocalPanel,
    Ledger(LedgerPolicy),
}

impl World {
    /// 使用当前世界版本的 `projection`，返回本地席位 `tag` 在 `date` 的贸易面板行。
    /// 单机席位探索节点内任一活跃陆地后，可查看整个节点的贸易数据。
    pub fn local_trade_overview(
        &self,
        tag: &str,
        date: GameDate,
        projection: &TradeProjection,
    ) -> Vec<TradeOverviewNode> {
        if !self.is_playable_country(tag) {
            return Vec::new();
        }
        let visibility = if self.shadow_target.is_none() {
            TradeVisibility::LocalPanel
        } else {
            TradeVisibility::Ledger(LedgerPolicy::Standard)
        };
        View {
            world: self,
            viewer: &SeatSyncTarget::Country(tag.to_owned()),
            visibility: self.player_visibility(),
            date,
            humans: Some(&[tag]),
        }
        .trade_overview_with_projection(projection, visibility)
    }
}

impl View<'_> {
    pub(super) fn trade_ledger(
        &self,
        neighbors: &HashSet<&str>,
        policy: LedgerPolicy,
    ) -> Vec<TradeSummary> {
        self.trade_rows(
            &self.world.trade_projection(),
            neighbors,
            TradeVisibility::Ledger(policy),
            |summary, _, _, _| summary,
        )
    }

    pub(super) fn trade_overview(&self, policy: LedgerPolicy) -> Vec<TradeOverviewNode> {
        self.trade_overview_with_projection(
            &self.world.trade_projection(),
            TradeVisibility::Ledger(policy),
        )
    }

    fn trade_overview_with_projection(
        &self,
        projection: &TradeProjection,
        visibility: TradeVisibility,
    ) -> Vec<TradeOverviewNode> {
        let s = self.world;
        let own = self.controller().ok();
        let reach = own.map(|tag| s.merchant_reach(tag)).unwrap_or_default();
        let country = own.and_then(|tag| s.country(tag));
        // At capacity, an assigned merchant can move without using another slot.
        let can_assign = own
            .and_then(|tag| s.merchant_capacity(tag))
            .zip(country)
            .is_some_and(|(capacity, country)| country.merchant_journeys.len() < capacity);
        let collectors: HashSet<&str> = own
            .into_iter()
            .flat_map(|tag| {
                s.main_trade_node(tag)
                    .into_iter()
                    .chain(s.country(tag).into_iter().flat_map(|country| {
                        country.merchants.iter().filter_map(|(id, assignment)| {
                            matches!(assignment, MerchantAssignment::Collect).then_some(id.as_str())
                        })
                    }))
            })
            .collect();
        let mut feeding_collectors = collectors.clone();
        for id in s.trade_graph().order.iter().rev() {
            if s.trade_graph().nodes()[id]
                .outgoing
                .iter()
                .any(|edge| feeding_collectors.contains(edge.as_str()))
            {
                feeding_collectors.insert(id);
            }
        }
        let mut rows = self.trade_rows(
            projection,
            &self.neighbors(),
            visibility,
            |summary, node, flow, powers| {
                let own_power = own
                    .and_then(|tag| powers.get(tag))
                    .copied()
                    .unwrap_or_default();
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
                let mission = country
                    .and_then(|country| country.merchants.get(id))
                    .cloned();
                let in_range = reach.contains(id.as_str())
                    || own.is_some_and(|tag| s.owns_trade_node_member(tag, node));
                let discovered = |target: &str| {
                    s.trade_graph()
                        .nodes()
                        .get(target)
                        .is_some_and(|n| n.members.iter().any(|&id| self.explored(id)))
                };
                if let Some(tag) = own
                    && (mission.is_some()
                        || (can_assign
                            && in_range
                            && country.is_some_and(|c| !c.merchant_en_route(id))))
                {
                    assignments.extend(
                        std::iter::once(MerchantAssignment::Collect)
                            .chain(
                                node.outgoing
                                    .iter()
                                    .filter(|target| discovered(target))
                                    .map(|target| MerchantAssignment::Steer {
                                        target: target.clone(),
                                    }),
                            )
                            .filter(|order| s.quote_merchant_mission(tag, id, node, order).is_ok()),
                    );
                }
                TradeOverviewNode {
                    home: own.is_some_and(|t| s.main_trade_node(t) == Some(id)),
                    privateer_income: own
                        .and_then(|tag| flow.privateer_income.get(tag))
                        .copied()
                        .unwrap_or_default(),
                    privateer_power: own
                        .and_then(|tag| flow.privateer_power.get(tag))
                        .copied()
                        .unwrap_or_default(),
                    collection: own.map_or(Money::ZERO, |tag| {
                        let base = flow.collected.get(tag).copied().unwrap_or_default();
                        s.trade_collection_income(tag, id, base, mission.as_ref())
                    }),
                    transferred: if collectors.contains(id.as_str()) {
                        Money::ZERO
                    } else if matches!(mission, Some(MerchantAssignment::Steer { .. })) {
                        // The seat can read its own dispatched merchant's amount without the node ledger.
                        crate::World::transferred_amount(
                            flow.local + flow.incoming,
                            own.and_then(|tag| flow.powers.get(tag))
                                .copied()
                                .unwrap_or_default(),
                            flow.powers
                                .values()
                                .chain(flow.privateer_power.values())
                                .copied()
                                .sum(),
                            flow.outgoing.values().copied().sum(),
                        )
                    } else {
                        crate::World::transferred_amount(
                            summary.value,
                            own_power,
                            summary.power,
                            summary.outgoing,
                        )
                    },
                    propagating: own
                        .filter(|_| summary.complete)
                        .and_then(|tag| flow.propagating.get(tag))
                        .copied()
                        .unwrap_or_default(),
                    toward_collection: match &mission {
                        Some(MerchantAssignment::Steer { target }) => {
                            feeding_collectors.contains(target.as_str())
                        }
                        _ => node
                            .outgoing
                            .iter()
                            .any(|id| feeding_collectors.contains(id.as_str())),
                    },
                    in_range,
                    mission,
                    assignments,
                    can_recall: own.is_some_and(|t| s.quote_merchant(t, id, None).is_ok()),
                    summary,
                    countries,
                }
            },
        );
        let order = &s.trade_graph().declaration_order;
        rows.sort_by_key(|row| order.get(&row.summary.id).copied().unwrap_or(usize::MAX));
        rows
    }

    fn trade_rows<T>(
        &self,
        projection: &TradeProjection,
        neighbors: &HashSet<&str>,
        visibility: TradeVisibility,
        mut build: impl FnMut(TradeSummary, &TradeNode, &TradeFlow, BTreeMap<&str, Money>) -> T,
    ) -> Vec<T> {
        let s = self.world;
        let mut rows = vec![];
        let local_panel = matches!(visibility, TradeVisibility::LocalPanel);
        let standard = matches!(visibility, TradeVisibility::Ledger(LedgerPolicy::Standard))
            && !self.viewer.observer();
        for (id, node) in s.trade_graph().nodes() {
            let Some(&fallback_province) = node.members.iter().find(|&&p| {
                self.world.is_active_land(p)
                    && self.visibility.get(p as usize).is_some_and(|&v| v > 0)
            }) else {
                continue;
            };
            let complete = local_panel
                || (standard
                    && node
                        .members
                        .iter()
                        .filter(|&&id| self.world.is_active_land(id))
                        .all(|&id| self.visibility.get(id as usize) == Some(&2)));
            let flow = &projection.nodes[id];
            let powers: BTreeMap<_, _> = flow
                .powers
                .iter()
                .filter(|(tag, _)| complete && (local_panel || self.known(tag)))
                .map(|(tag, &power)| (tag.as_str(), power))
                .collect();
            let power: Money = powers
                .values()
                .chain(
                    flow.privateer_power
                        .iter()
                        .filter(|(tag, _)| complete && (local_panel || self.known(tag)))
                        .map(|(_, p)| p),
                )
                .copied()
                .sum();
            let leader = powers.iter().max_by_key(|(_, p)| *p).map(|(&tag, _)| tag);

            let summary = TradeSummary {
                id: id.clone(),
                fallback_province,
                complete,
                flags: LedgerFlags {
                    known: true,
                    neighbor: leader.is_some_and(|t| neighbors.contains(t)),
                    at_war: leader.is_some_and(|t| s.wars_of(t).next().is_some()),
                },
                leader: leader.map(str::to_owned),
                value: if complete {
                    flow.local + flow.incoming
                } else {
                    Money::ZERO
                },
                local: if complete { flow.local } else { Money::ZERO },
                incoming: if complete { flow.incoming } else { Money::ZERO },
                outgoing: if complete {
                    flow.outgoing.values().copied().sum()
                } else {
                    Money::ZERO
                },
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

#[cfg(test)]
#[path = "../../tests/unit/query/trade.rs"]
mod tests;
