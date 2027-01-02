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
    pub(super) activity: TradeActivity,
    first_sight: OnceLock<(String, Vec<u8>)>,
    node_members: OnceLock<Vec<NodeMembers>>,
    sight_sources: OnceLock<BTreeMap<String, Vec<u32>>>,
    pulse_income: OnceLock<Vec<OnceLock<Money>>>,
}

type NodeMembers = OnceLock<Option<MembersByOwner>>;
type MembersByOwner = BTreeMap<String, Vec<u32>>;

/// 只读区间内按访问方向保存有序名单，条件仍在调用者的当前作用域中求值。
#[derive(Default)]
pub(super) struct TradeActivity {
    first: OnceLock<(String, ActivityRow)>,
    by_country: OnceLock<Vec<ActivityRow>>,
    by_node: OnceLock<Vec<ActivityRow>>,
}

type ActivityRow = OnceLock<Vec<String>>;

impl TradeActivity {
    pub(super) fn nodes(&self, world: &World, actor: &str) -> Option<&ActivityRow> {
        // 随机表通常只有一个根国家，等到进入其他国家作用域再分配行表。
        let (first, row) = self
            .first
            .get_or_init(|| (actor.to_owned(), OnceLock::new()));
        if first == actor {
            return Some(row);
        }
        let i = world.country_offset(actor)?;
        let rows = self
            .by_country
            .get_or_init(|| world.country_tags().map(|_| OnceLock::new()).collect());
        Some(&rows[i])
    }

    pub(super) fn countries(&self, world: &World, node: &str) -> &[String] {
        let graph = world.trade_graph();
        let rows = self
            .by_node
            .get_or_init(|| graph.order.iter().map(|_| OnceLock::new()).collect());
        rows[graph.position[node]].get_or_init(|| {
            world
                .active_trade_countries(node)
                .into_iter()
                .map(str::to_owned)
                .collect()
        })
    }
}

/// 仅借给单张随机表。下标对应 active_trade_nodes 的节点键序，不是贸易结算序。
type WeightOwners = OnceLock<Vec<OnceLock<BTreeSet<usize>>>>;

/// 共享行仅供同一只读批次使用。其余估值按世界修订号失效。
#[derive(Default)]
pub(super) struct IncomeCache<'a> {
    per_country: bool,
    pub(super) ledger: Option<&'a crate::world::TradeLedger>,
    pulse: Option<&'a ScriptProjections>,
    pub(super) activity: Option<&'a TradeActivity>,
    weight_owners: Option<&'a WeightOwners>,
    trade: RefCell<Option<(u64, BTreeMap<String, Money>)>>,
    income: RefCell<(u64, BTreeMap<String, Money>)>,
}

impl<'a> IncomeCache<'a> {
    pub(super) fn for_weights(
        ledger: Option<&'a crate::world::TradeLedger>,
        activity: &'a TradeActivity,
        owners: &'a WeightOwners,
    ) -> Self {
        Self {
            activity: Some(activity),
            weight_owners: Some(owners),
            ..Self::with_ledger(ledger)
        }
    }

    pub(super) fn weight_owner<'w>(
        &'w self,
        world: &'w World,
        actor: &str,
    ) -> Option<impl Fn(usize, &crate::TradeNode) -> bool + 'w> {
        let rows = self.weight_owners?;
        // nodes 遇到第二个不同国家才分配 by_country。无法定位的标签仍逐省比较。
        self.activity?.by_country.get()?;
        let actor = world.country_offset(actor)?;
        Some(move |index: usize, definition: &crate::TradeNode| {
            let rows = rows.get_or_init(|| {
                (0..world.trade_graph().nodes().len())
                    .map(|_| OnceLock::new())
                    .collect()
            });
            rows[index]
                .get_or_init(|| {
                    world
                        .trade_node_owners(definition)
                        .filter_map(|tag| world.country_offset(tag))
                        .collect()
                })
                .contains(&actor)
        })
    }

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
            activity: Some(&pulse.activity),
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
            // 初始化仅借用世界和账本，不把携带本行的求值器传入修正脚本。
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
    node_power: RefCell<BTreeMap<String, TradeNodePower<String>>>,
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

    pub(super) fn in_read_batch(&self) -> bool {
        self.projections.is_some()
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

    /// 不为单国活动检查建立全图索引。没有已完成的分组或有缺失成员时，
    /// 仍由原始成员表逐项查找，不能将不完整的结果视为无主。
    pub(super) fn cached_node_owner(&self, world: &World, node: &str, tag: &str) -> Option<bool> {
        let rows = self.projections?.node_members.get()?;
        let owners = rows[world.trade_graph().position[node]].get()?.as_ref()?;
        Some(owners.contains_key(tag))
    }

    /// 只在批内首次遇到该节点时归组。使用节点的原始成员顺序，含非活跃省。
    /// 缺失的省份会令 owned_by 为未知，交回原解释器逐项求值。
    pub(super) fn owned_node_members(
        &self,
        world: &World,
        node: &str,
        owner: &str,
    ) -> Option<&[u32]> {
        let projections = self.projections?;
        let graph = world.trade_graph();
        let nodes = projections
            .node_members
            .get_or_init(|| graph.order.iter().map(|_| OnceLock::new()).collect());
        let owners = nodes[graph.position[node]]
            .get_or_init(|| {
                let mut owners = MembersByOwner::new();
                for &id in &graph.nodes()[node].members {
                    if let Some(tag) = &world.province(id)?.owner {
                        owners.entry(tag.clone()).or_default().push(id);
                    }
                }
                Some(owners)
            })
            .as_ref()?;
        Some(owners.get(owner).map(Vec::as_slice).unwrap_or_default())
    }

    pub(super) fn discovered(&self, world: &World, tag: &str, province: u32) -> Option<bool> {
        self.sync(world);
        if let Some(levels) = self.discovery.borrow().get(tag) {
            return levels.get(province as usize).map(|&level| level > 0);
        }
        let levels = if let Some(projections) = self.projections {
            // 单个观察国无需遍历全世界构造来源表。普通舰队只点亮已知省，
            // 所以直接投影与索引投影的「是否已发现」相同。
            let (first, levels) = projections
                .first_sight
                .get_or_init(|| (tag.to_owned(), world.visibility_for(Some(tag))));
            if first == tag {
                return levels.get(province as usize).map(|&level| level > 0);
            }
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
        let power = world.trade_node_power(node).into_owned();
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
