// SPDX-License-Identifier: GPL-3.0-only

use crate::{MissionCatalog, Money, World, trade::TradeNodePower};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

/// Expensive projections shared by workers borrowing the same immutable world.
#[derive(Default)]
pub(super) struct ScriptProjections {
    sight_sources: OnceLock<BTreeMap<String, Vec<u32>>>,
    pulse_income: OnceLock<Vec<OnceLock<Money>>>,
}

/// Reuses income estimates between balance changes.
///
/// 所有缓存项都带 `WorldChangeLog::revision` 戳；任何资源、宗教、焦点、政府、
/// 君主、属国或动态国家写入都会推进修订号，下一次读取立即丢弃旧估值。
#[derive(Default)]
pub(super) struct IncomeCache<'a> {
    per_country: bool,
    pub(super) ledger: Option<&'a crate::world::TradeLedger>,
    pulse: Option<&'a ScriptProjections>,
    trade: RefCell<Option<(u64, BTreeMap<String, Money>)>>,
    income: RefCell<(u64, BTreeMap<String, Money>)>,
}

impl<'a> IncomeCache<'a> {
    /// A short read usually queries one country. Skip collecting every country's
    /// trade breakdown while still caching each distinct scope by tag.
    pub(super) fn per_country() -> Self {
        Self::with_ledger(None)
    }

    pub(super) fn with_ledger(ledger: Option<&'a crate::world::TradeLedger>) -> Self {
        Self {
            per_country: true,
            ledger,
            ..Self::default()
        }
    }

    /// 同一轮事件可能分别询问同一国家。成功提交事件后，整批只读估值随投影替换。
    pub(super) fn for_pulses(
        ledger: &'a crate::world::TradeLedger,
        pulse: &'a ScriptProjections,
    ) -> Self {
        Self {
            pulse: Some(pulse),
            ..Self::with_ledger(Some(ledger))
        }
    }

    /// 事务起点与初筛读取同一版世界。只移交已算好的收入，后续写入不再接触批次账本。
    pub(super) fn into_transaction(self) -> IncomeCache<'static> {
        IncomeCache {
            income: self.income,
            ..IncomeCache::per_country()
        }
    }

    /// Drop mutable-world estimates without changing the income query strategy.
    pub(super) fn clear(&mut self) {
        *self = Self {
            per_country: self.per_country,
            ..Self::default()
        };
    }

    pub(super) fn monthly(&self, world: &World, tag: &str) -> Option<Money> {
        if let (Some(pulse), Some(ledger)) = (self.pulse, self.ledger) {
            let i = world.country_offset(tag)?;
            let rows = pulse
                .pulse_income
                .get_or_init(|| world.country_tags().map(|_| OnceLock::new()).collect());
            return Some(*rows[i].get_or_init(|| {
                world
                    .estimated_monthly_budget::<false>(tag, || ledger.income(world, tag))
                    .expect("indexed country")
                    .total_income()
            }));
        }
        let revision = world.change_log.revision;
        {
            let mut income = self.income.borrow_mut();
            if income.0 != revision {
                *income = (revision, BTreeMap::new());
            }
            if let Some(&value) = income.1.get(tag) {
                return Some(value);
            }
        }
        let value = if let Some(ledger) = self.ledger {
            world
                .estimated_monthly_budget::<false>(tag, || ledger.income(world, tag))?
                .total_income()
        } else if self.per_country {
            world.projected_monthly_income(tag)?
        } else {
            let mut trade = self.trade.borrow_mut();
            if trade.as_ref().is_none_or(|(stamp, _)| *stamp != revision) {
                *trade = Some((revision, world.trade_incomes()));
            }
            drop(trade);
            let trade = self.trade.borrow();
            let map = &trade.as_ref().expect("trade cache initialized").1;
            world
                .estimated_monthly_budget::<false>(tag, || {
                    map.get(tag).copied().unwrap_or_default()
                })?
                .total_income()
        };
        let mut income = self.income.borrow_mut();
        if income.0 != revision {
            *income = (revision, BTreeMap::new());
        }
        income.1.insert(tag.to_owned(), value);
        Some(value)
    }
}

/// Reuses read-only projections between committed script transactions.
#[derive(Default)]
pub(super) struct EvaluationCache<'a> {
    projections: Option<&'a ScriptProjections>,
    revision: Cell<u64>,
    sight_sources: RefCell<Option<BTreeMap<String, Vec<u32>>>>,
    discovery: RefCell<BTreeMap<String, Vec<u8>>>,
    node_power: RefCell<BTreeMap<String, TradeNodePower>>,
    winners: RefCell<BTreeMap<u8, BTreeMap<String, MissionWinners>>>,
}

type MissionSlot = (u8, u16);
type MissionPlacement = (usize, usize);
type MissionWinners = BTreeMap<MissionSlot, Option<MissionPlacement>>;

/// 同一份任务目录和槽位索引随世界快照共享。各国实际采用的系列仍由当次查询决定。
#[derive(Debug, Default)]
pub(crate) struct IndexedMissions {
    catalog: MissionCatalog,
    index: Option<MissionIndex>,
}

impl IndexedMissions {
    pub(crate) fn new(catalog: MissionCatalog) -> Self {
        Self {
            index: MissionIndex::new(&catalog),
            catalog,
        }
    }
}

impl std::ops::Deref for IndexedMissions {
    type Target = MissionCatalog;

    fn deref(&self) -> &Self::Target {
        &self.catalog
    }
}

#[derive(Debug, Default)]
struct MissionIndex {
    slots: BTreeMap<String, BTreeSet<MissionSlot>>,
    candidates: BTreeMap<MissionSlot, Vec<MissionPlacement>>,
}

impl MissionIndex {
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
}

impl<'a> EvaluationCache<'a> {
    fn winner(
        &self,
        tag: &str,
        depth: u8,
        slot: MissionSlot,
        select: impl FnOnce() -> Option<MissionPlacement>,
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
        let winner = select();
        let mut winners = self.winners.borrow_mut();
        let countries = winners.entry(depth).or_default();
        if let Some(slots) = countries.get_mut(tag) {
            slots.insert(slot, winner);
        } else {
            countries.insert(tag.to_owned(), BTreeMap::from([(slot, winner)]));
        }
        winner
    }

    pub(super) fn with_projections(projections: &'a ScriptProjections) -> Self {
        Self {
            projections: Some(projections),
            ..Self::default()
        }
    }

    /// 世界修订号变化时整体失效；动态宗教、资源、资格与政府门不作为跨写入常量复用。
    fn sync(&self, world: &World) -> u64 {
        let revision = world.change_log.revision;
        if self.revision.get() != revision {
            self.revision.set(revision);
            self.sight_sources.replace(None);
            self.discovery.borrow_mut().clear();
            self.node_power.borrow_mut().clear();
            self.winners.borrow_mut().clear();
        }
        revision
    }

    pub(super) fn discovered(&self, world: &World, tag: &str, province: u32) -> Option<bool> {
        self.sync(world);
        if let Some(levels) = self.discovery.borrow().get(tag) {
            return levels.get(province as usize).map(|&level| level > 0);
        }
        let levels = if let Some(projections) = self.projections {
            let sources = projections
                .sight_sources
                .get_or_init(|| world.sight_sources_by_country());
            world.indexed_visibility(tag, sources)
        } else {
            let mut sources = self.sight_sources.borrow_mut();
            if sources.is_none() {
                *sources = Some(world.sight_sources_by_country());
            }
            let sources = sources.as_ref().expect("sight sources initialized");
            world.indexed_visibility(tag, sources)
        };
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
        self.sync(world);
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
        world: &World,
        tag: &str,
        id: &str,
        depth: u8,
        mut select: impl FnMut(&[MissionPlacement]) -> Option<MissionPlacement>,
    ) -> Option<bool> {
        self.sync(world);
        let catalog = &world.mission_catalog;
        let query = catalog.index.as_ref()?;
        Some(query.slots.get(id).is_some_and(|slots| {
            slots.iter().any(|&slot| {
                self.winner(tag, depth, slot, || select(&query.candidates[&slot]))
                    .is_some_and(|(series, index)| {
                        let key = &catalog.series[series].mission_ids[index];
                        catalog.missions[key].id == id
                    })
            })
        }))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/script/cache.rs"]
mod tests;
