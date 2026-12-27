// SPDX-License-Identifier: GPL-3.0-only

use super::{DirtyDomains, MerchantAssignment, TradeError, World};
use crate::{Country, GameDate, MerchantJourney, MerchantRoute, TimedTask};
use std::collections::{BTreeMap, BTreeSet};

impl Country {
    /// 返回在任、出发和返程中的商人总数。
    pub fn busy_merchants(&self) -> usize {
        self.merchants.len() + self.merchant_journeys.len()
    }

    pub fn merchant_en_route(&self, destination: &str) -> bool {
        self.merchant_journeys.iter().any(|journey| {
            matches!(&journey.route, MerchantRoute::Posting { node, .. } if node == destination)
        })
    }
}

impl World {
    /// 估算从 `from` 到 `to` 所需天数。空端点表示首都；未配置商人速度时即时到达。
    pub fn merchant_travel_days(&self, tag: &str, from: Option<&str>, to: Option<&str>) -> u32 {
        let Some(speed) = self.economy_rules.merchant_speed_milli else {
            return 0;
        };
        let province = |node: Option<&str>| match node {
            Some(id) => self.trade_graph.location(id),
            None => self.country(tag)?.capital,
        };
        province(from)
            .zip(province(to))
            .and_then(|(a, b)| self.envoy_days_between(tag, a, b, speed))
            .unwrap_or(1)
    }

    /// 离岗和回收名额分别发生在启程、返抵两天。同一节点调整任务无需旅行。
    pub(crate) fn order_merchant(
        &mut self,
        tag: &str,
        source: Option<String>,
        node: String,
        assignment: Option<MerchantAssignment>,
        date: GameDate,
    ) -> Result<(), TradeError> {
        if self.economy_rules.merchant_speed_milli.is_none()
            || (source.is_none()
                && assignment.is_some()
                && self
                    .country(tag)
                    .is_some_and(|c| c.merchants.contains_key(&node)))
        {
            return match (source, assignment) {
                (Some(origin), Some(order)) => self.reassign_merchant(tag, &origin, node, order),
                (_, order) => self.set_merchant(tag, node, order),
            };
        }
        self.quote_merchant_order(tag, &node, assignment.as_ref(), source.as_deref())?;
        let route = match assignment {
            Some(assignment) => MerchantRoute::Posting {
                from: source,
                node,
                assignment,
            },
            None => MerchantRoute::Returning { from: node },
        };
        let (from, to) = match &route {
            MerchantRoute::Posting { from, node, .. } => (from.as_deref(), Some(node.as_str())),
            MerchantRoute::Returning { from } => (Some(from.as_str()), None),
        };
        let travel = TimedTask::append(date, None, self.merchant_travel_days(tag, from, to))
            .ok_or(TradeError::DateOverflow)?;
        if let Some(origin) = from {
            self.countries
                .get_mut(tag)
                .unwrap()
                .merchants
                .remove(origin);
            self.merchants_changed(tag, &[origin]);
        }
        self.countries
            .get_mut(tag)
            .unwrap()
            .merchant_journeys
            .push(MerchantJourney { travel, route });
        self.merchant_arrivals
            .insert((travel.completes_on, tag.to_owned()));
        self.change_log.country(DirtyDomains::TRADE, tag);
        Ok(())
    }

    /// 每日结算只取出当日到达的国家；同国同日到达的商人一起更新贸易政策。
    pub(crate) fn settle_merchant_journeys(&mut self, date: GameDate) {
        while self
            .merchant_arrivals
            .first()
            .is_some_and(|(due, _)| *due <= date)
        {
            let (due, tag) = self.merchant_arrivals.pop_first().unwrap();
            let port = self.main_trade_port(&tag);
            let home = port.and_then(|p| self.trade_graph.province_node(p));
            let Some(country) = self.countries.get_mut(&tag) else {
                continue;
            };
            let mut posted = Vec::new();
            for journey in country
                .merchant_journeys
                .extract_if(.., |j| j.travel.completes_on == due)
            {
                if let MerchantRoute::Posting {
                    node,
                    mut assignment,
                    ..
                } = journey.route
                {
                    if home == Some(node.as_str()) {
                        assignment = MerchantAssignment::Collect;
                    }
                    country.merchants.insert(node.clone(), assignment);
                    posted.push(node);
                }
            }
            if !posted.is_empty() {
                self.merchants_changed(
                    &tag,
                    &posted.iter().map(String::as_str).collect::<Vec<_>>(),
                );
            }
            self.change_log.country(DirtyDomains::TRADE, &tag);
        }
    }

    /// 读取存档时检查目的地、航线和起止日期；不按读档时的修正重算出发日的路程。
    pub(in crate::world) fn valid_merchant_orders(
        &self,
        posts: &BTreeMap<String, MerchantAssignment>,
        journeys: &[MerchantJourney],
        date: GameDate,
    ) -> bool {
        let nodes = self.trade_graph.nodes();
        let valid = |node: &str, order: &MerchantAssignment| {
            nodes.get(node).is_some_and(|def| match order {
                MerchantAssignment::Collect => true,
                MerchantAssignment::Steer { target } => def.outgoing.contains(target),
            })
        };
        if !posts.iter().all(|(node, order)| valid(node, order)) {
            return false;
        }
        let mut destinations = BTreeSet::new();
        journeys.iter().all(|journey| {
            let travel = journey.travel;
            self.economy_rules.merchant_speed_milli.is_some()
                && travel.started_on <= date
                && date < travel.completes_on
                && travel.started_on.days_until(travel.completes_on) <= 100
                && match &journey.route {
                    MerchantRoute::Posting {
                        from,
                        node,
                        assignment,
                    } => {
                        from.as_ref()
                            .is_none_or(|id| id != node && nodes.contains_key(id))
                            && !posts.contains_key(node)
                            && destinations.insert(node)
                            && valid(node, assignment)
                    }
                    MerchantRoute::Returning { from } => nodes.contains_key(from),
                }
        })
    }
}
