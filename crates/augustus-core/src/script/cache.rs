// SPDX-License-Identifier: GPL-3.0-only

use crate::{MissionCatalog, Money, World, trade::TradeNodePower};
use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet},
};

/// Reuses income estimates between balance changes.
#[derive(Default)]
pub(super) struct IncomeCache {
    trade: OnceCell<BTreeMap<String, Money>>,
    income: RefCell<BTreeMap<String, Money>>,
}

impl IncomeCache {
    pub(super) fn monthly(&self, world: &World, tag: &str) -> Option<Money> {
        if let Some(&value) = self.income.borrow().get(tag) {
            return Some(value);
        }
        let budget = world.monthly_budget_with_trade(tag, || {
            self.trade
                .get_or_init(|| world.trade_projection().income)
                .get(tag)
                .copied()
                .unwrap_or_default()
        })?;
        let value = budget.total_income();
        self.income.borrow_mut().insert(tag.to_owned(), value);
        Some(value)
    }
}

/// Reuses read-only projections between committed script transactions.
#[derive(Default)]
pub(super) struct EvaluationCache {
    sight_sources: OnceCell<BTreeMap<String, Vec<u32>>>,
    discovery: RefCell<BTreeMap<String, Vec<u8>>>,
    node_power: RefCell<BTreeMap<String, TradeNodePower>>,
    missions: OnceCell<Option<MissionQuery>>,
}

type MissionSlot = (u8, u16);
type MissionPlacement = (usize, usize);
type MissionWinners = BTreeMap<MissionSlot, Option<MissionPlacement>>;

#[derive(Default)]
struct MissionQuery {
    slots: BTreeMap<String, BTreeSet<MissionSlot>>,
    candidates: BTreeMap<MissionSlot, Vec<MissionPlacement>>,
    winners: RefCell<BTreeMap<u8, BTreeMap<String, MissionWinners>>>,
}

impl MissionQuery {
    fn new(catalog: &MissionCatalog) -> Option<Self> {
        let mut query = Self::default();
        for (series_index, series) in catalog.series.iter().enumerate() {
            for (id_index, key) in series.mission_ids.iter().enumerate() {
                // Leave dangling references to full assembly, where the series gate runs first.
                let def = catalog.missions.get(key)?;
                let slot = (def.slot, def.position);
                query.slots.entry(def.id.clone()).or_default().insert(slot);
                query
                    .candidates
                    .entry(slot)
                    .or_default()
                    .push((series_index, id_index));
            }
        }
        Some(query)
    }

    fn winner(
        &self,
        tag: &str,
        depth: u8,
        slot: MissionSlot,
        select: impl FnOnce(&[MissionPlacement]) -> Option<MissionPlacement>,
    ) -> Option<MissionPlacement> {
        if let Some(winner) = self
            .winners
            .borrow()
            .get(&depth)
            .and_then(|countries| countries.get(tag))
            .and_then(|slots| slots.get(&slot))
        {
            return *winner;
        }
        // A series potential may query a mission at the next depth.
        let winner = select(&self.candidates[&slot]);
        let mut winners = self.winners.borrow_mut();
        let countries = winners.entry(depth).or_default();
        if let Some(slots) = countries.get_mut(tag) {
            slots.insert(slot, winner);
        } else {
            countries.insert(tag.to_owned(), BTreeMap::from([(slot, winner)]));
        }
        winner
    }
}

impl EvaluationCache {
    pub(super) fn discovered(&self, world: &World, tag: &str, province: u32) -> Option<bool> {
        if let Some(levels) = self.discovery.borrow().get(tag) {
            return levels.get(province as usize).map(|&level| level > 0);
        }
        let sources = self
            .sight_sources
            .get_or_init(|| world.sight_sources_by_country());
        let levels = world.indexed_visibility(tag, sources);
        let discovered = levels.get(province as usize).map(|&level| level > 0);
        self.discovery.borrow_mut().insert(tag.to_owned(), levels);
        discovered
    }

    pub(super) fn node_power(
        &self,
        world: &World,
        province: u32,
        tag: &str,
    ) -> Option<(i64, bool)> {
        let node = world.trade_graph().province_node(province)?;
        if let Some(power) = self.node_power.borrow().get(node) {
            return power.for_country(tag);
        }
        let power = world.trade_node_power(node);
        let result = power.for_country(tag);
        self.node_power.borrow_mut().insert(node.to_owned(), power);
        result
    }

    pub(super) fn has_mission(
        &self,
        catalog: &MissionCatalog,
        tag: &str,
        id: &str,
        depth: u8,
        mut select: impl FnMut(&[MissionPlacement]) -> Option<MissionPlacement>,
    ) -> Option<bool> {
        let query = self
            .missions
            .get_or_init(|| MissionQuery::new(catalog))
            .as_ref()?;
        Some(query.slots.get(id).is_some_and(|slots| {
            slots.iter().any(|&slot| {
                query
                    .winner(tag, depth, slot, &mut select)
                    .is_some_and(|(series, index)| {
                        let key = &catalog.series[series].mission_ids[index];
                        catalog.missions[key].id == id
                    })
            })
        }))
    }
}
