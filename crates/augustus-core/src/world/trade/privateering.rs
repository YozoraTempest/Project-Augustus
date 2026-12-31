// SPDX-License-Identifier: GPL-3.0-only
use super::{BTreeMap, Fleet, FleetMission, ModifierKey, Money, World, money, units};
use crate::GameDate;
use std::collections::BTreeSet;

impl World {
    pub(crate) fn privateer_allowed(&self, tag: &str, id: &str, date: GameDate) -> bool {
        let Some(node) = self.trade_graph.nodes().get(id) else {
            return false;
        };
        if self.trade_graph.is_inland(id)
            || !self.is_playable_country(tag)
            || !(self.owns_trade_node_member(tag, node) || self.merchant_range_check(tag)(node))
        {
            return false;
        }
        self.privateering_permitted_by_truce(tag, id, date)
    }

    pub(super) fn privateer_destinations(&self, f: &Fleet) -> BTreeSet<&str> {
        let avoid = self.hostile_fleet_seas(&f.country);
        let start = self.port_sea(f.province).unwrap_or(f.province);
        let reachable = pathfinding::prelude::bfs_reach(start, |zone| {
            self.naval_rules
                .sea_edges
                .get(zone)
                .into_iter()
                .flat_map(|edges| edges.keys())
                .filter(|id| !avoid.contains(*id))
                .copied()
        })
        .filter(|id| !avoid.contains(id))
        .collect::<BTreeSet<_>>();
        self.merchant_reach(&f.country)
            .into_iter()
            .filter(|id| {
                !self.trade_graph.is_inland(id) && !self.trade_seas(id).is_disjoint(&reachable)
            })
            .collect()
    }

    pub(in crate::world) fn privateering_permitted_by_truce(
        &self,
        tag: &str,
        id: &str,
        date: GameDate,
    ) -> bool {
        let Some(rules) = &self.economy_rules.privateering else {
            return false;
        };
        let mut power = None;
        !self
            .truces_of(tag)
            .filter(|t| t.active_on(date))
            .filter_map(|t| t.victor.as_deref())
            .any(|winner| {
                winner != tag
                    && power
                        .get_or_insert_with(|| self.trade_node_power(id))
                        .for_country(winner)
                        .is_some_and(|(p, _)| Money::new(p, 3) >= rules.truce_threshold)
            })
    }

    pub(in crate::world) fn active_privateer(&self, i: u32, f: &Fleet, id: &str) -> bool {
        matches!(f.mission, Some(FleetMission::Privateer { .. }))
            && !f.retreating
            && !self.fleet_engaged(i)
            && self.has_light(i)
            && self.trade_seas(id).contains(&f.province)
            && self.privateer_allowed(&f.country, id, self.government_eval_date())
    }

    pub(super) fn privateer_weights<'a>(
        &self,
        powers: &BTreeMap<&str, i128>,
        fleets: impl IntoIterator<Item = &'a Fleet>,
    ) -> Vec<(&'a str, i128)> {
        let Some(rules) = &self.economy_rules.privateering else {
            return vec![];
        };
        let mut ships = BTreeMap::new();
        for f in fleets {
            *ships.entry(f.country.as_str()).or_insert(Money::ZERO) += self.protection_power(f);
        }
        if ships.is_empty() {
            return vec![];
        }
        let total: i128 = powers.values().sum();
        let monopoly = money(powers.values().copied().max().unwrap_or_default())
            .checked_div(money(total))
            .unwrap_or_default()
            * rules.monopoly;
        ships
            .into_iter()
            .filter_map(|(tag, base)| {
                let efficiency = Money::ONE
                    + Money::new(self.country_rate(tag, ModifierKey::PrivateerEfficiency), 3)
                    + monopoly;
                let power =
                    units(base * rules.power.max(Money::ZERO) * efficiency.max(Money::ZERO)) * 2;
                (power > 0).then_some((tag, power))
            })
            .collect()
    }
    pub(super) fn privateer_payment(&self, gross: i128) -> Money {
        let efficiency = self
            .economy_rules
            .privateering
            .as_ref()
            .unwrap()
            .collection
            .clamp(Money::ZERO, Money::ONE);
        (money(gross) * efficiency).trunc_with_scale(3)
    }
    pub(super) fn privateer_receipt(&self, spoils: &[(usize, i128)], actor: usize) -> Money {
        spoils
            .iter()
            .find(|(a, _)| *a == actor)
            .map_or(Money::ZERO, |(_, amount)| self.privateer_payment(*amount))
    }
}
