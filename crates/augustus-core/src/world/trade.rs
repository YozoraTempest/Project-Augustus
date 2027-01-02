// SPDX-License-Identifier: GPL-3.0-only
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use crate::{
    DirtyDomains, Fleet, FleetMission, MerchantAssignment, ModifierAccumulator, ModifierKey, Money,
    ProvinceKind, TradeError, TradeGraph, TradeProjection,
    compute::{BatchSize, per_owner},
    trade::TradeNodePower,
};

use super::{ModifierCountry, World, script::TimedInputs, trade_companies::RegionCache};

pub(super) mod forecast;
use forecast::TradeForecast;

type MerchantPowers<'a> = BTreeMap<&'a str, BTreeMap<&'a str, i128>>;
type TradePatrols = BTreeMap<String, Vec<u32>>;
type TradeShares<K> = Vec<(Option<K>, i128)>;
type TradeTransfers<K> = Vec<(K, i128)>;

#[derive(Clone)]
struct TradeWeights<K> {
    total_power: i128,
    pirates: TradeTransfers<K>,
    collection: TradeShares<K>,
    steering: TradeTransfers<K>,
}

impl<K> TradeWeights<K> {
    fn distribute(self, available: i128) -> Distribution<K> {
        // The pirate pool competes once, before the ordinary collection/steering split.
        let stolen = if self.pirates.is_empty() {
            0
        } else {
            let pirate: i128 = self.pirates.iter().map(|(_, w)| *w).sum();
            available * pirate / (pirate + self.total_power)
        };
        let shares = split(available - stolen, self.collection);
        let outgoing = match (shares.first(), self.steering.is_empty()) {
            (Some(&(None, amount)), false) => split(amount, self.steering),
            _ => Vec::new(),
        };
        Distribution {
            shares,
            outgoing,
            spoils: split(stolen, self.pirates),
        }
    }
}
struct Distribution<K> {
    shares: TradeShares<K>,
    outgoing: TradeTransfers<K>,
    spoils: TradeTransfers<K>,
}

enum TradePreparation {
    Query,
    MonthlyBudget,
}

struct TradeInput<'a> {
    raiders: Vec<&'a Fleet>,
    local: i128,
    power: BTreeMap<&'a str, i128>,
}

type ProvinceSource<'a> = OnceLock<(Money, BTreeMap<&'a str, i128>)>;

/// 单省贡献。只应用贸易力对应的自治曲线。
/// 两列贸易力均未截断，只有分账权重使用双倍千分单位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvincePowerInputs {
    pub flat: Money,
    pub local_permille: i64,
    pub stored_autonomy_milli: u32,
    pub effective_autonomy_milli: u32,
    pub autonomy_factor: Money,
    pub before_mercantilism: Money,
    pub after_mercantilism: Money,
    pub weight: i128,
}

mod journeys;
mod ledger;
mod policies;
mod privateering;
pub(crate) use ledger::TradeLedger;

#[derive(Default)]
struct TradeModifiers<'a> {
    province_bases: BTreeMap<&'a str, Box<ledger::Account>>,
    global_power: BTreeMap<&'a str, i64>,
}

impl World {
    pub fn with_trade_graph(mut self, graph: TradeGraph) -> Self {
        self.trade_graph = graph.into();
        self
    }

    pub fn trade_graph(&self) -> &TradeGraph {
        &self.trade_graph
    }

    pub fn main_trade_node(&self, tag: &str) -> Option<&str> {
        self.home_node(tag)
    }

    pub fn merchant_capacity(&self, tag: &str) -> Option<usize> {
        self.country(tag)?;
        Some(if self.trade_graph.nodes().is_empty() {
            0
        } else {
            usize::try_from(
                Money::from(self.economy_rules.base_merchants)
                    + self.country_flat(tag, ModifierKey::Merchants),
            )
            .unwrap_or_default()
        })
    }

    /// 按外交科技与国家贸易范围修正，返回商人可达距离。
    pub fn merchant_range(&self, tag: &str) -> u32 {
        let base = self.country_flat(tag, ModifierKey::TradeRangeFromTechnology);
        let range = base * Money::new(self.country_factor(tag, ModifierKey::TradeRange), 3);
        u32::try_from(range.trunc()).unwrap_or_default()
    }

    /// 同一国家的一批候选共用一次海路搜索。只派到本国节点时不必计算海路。
    fn merchant_range_check<'a>(
        &'a self,
        tag: &'a str,
    ) -> impl FnMut(&crate::TradeNode) -> bool + 'a {
        let range = self.merchant_range(tag);
        let mut seas = None;
        move |node| {
            range > 0
                && node.members.iter().any(|&province| {
                    self.is_active_land(province)
                        && self
                            .colonial_distance(
                                tag,
                                province,
                                seas.get_or_insert_with(|| self.colonial_seas(tag)),
                            )
                            .is_some_and(|d| d <= range)
                })
        }
    }

    /// 返回现有领土和贸易范围内的节点；同一次面板查询的各报价共用结果。
    pub(crate) fn merchant_reach<'a>(&'a self, tag: &str) -> BTreeSet<&'a str> {
        let mut in_range = self.merchant_range_check(tag);
        let owned = self.owned_land_provinces(tag);
        let mut nodes: BTreeSet<_> = owned
            .filter_map(|id| self.trade_graph.province_node(id))
            .collect();
        nodes.extend(
            self.trade_graph
                .nodes()
                .iter()
                .filter_map(|(id, node)| in_range(node).then_some(id.as_str())),
        );
        nodes
    }

    pub fn quote_merchant(
        &self,
        tag: &str,
        node: &str,
        assignment: Option<&MerchantAssignment>,
    ) -> Result<(), TradeError> {
        self.quote_merchant_order(tag, node, assignment, None)
    }

    fn quote_merchant_order(
        &self,
        tag: &str,
        node: &str,
        assignment: Option<&MerchantAssignment>,
        source: Option<&str>,
    ) -> Result<(), TradeError> {
        let country = self.country(tag).ok_or(TradeError::UnknownCountry)?;
        let existing = country.merchants.contains_key(node);
        if let Some(source) = source {
            if !country.merchants.contains_key(source) {
                return Err(TradeError::NoMerchant);
            }
            if existing {
                return Err(TradeError::MerchantAlreadyAssigned);
            }
        }
        let Some(assignment) = assignment else {
            return if existing {
                Ok(())
            } else {
                Err(TradeError::NoMerchant)
            };
        };
        let definition = self
            .trade_graph
            .nodes()
            .get(node)
            .ok_or(TradeError::UnknownNode)?;
        if !existing {
            if country.merchant_en_route(node) {
                return Err(TradeError::MerchantAlreadyAssigned);
            }
            let occupied = country.busy_merchants() - usize::from(source.is_some());
            if occupied >= self.merchant_capacity(tag).unwrap() {
                return Err(TradeError::Capacity);
            }
            if !self.owns_trade_node_member(tag, definition)
                && !self.merchant_range_check(tag)(definition)
            {
                return Err(TradeError::NoPresence);
            }
        }
        self.quote_merchant_mission(tag, node, definition, assignment)
    }

    pub(crate) fn owns_trade_node_member(&self, tag: &str, definition: &crate::TradeNode) -> bool {
        self.trade_node_owners(definition).any(|owner| owner == tag)
    }

    pub(crate) fn trade_node_owners<'a>(
        &'a self,
        definition: &'a crate::TradeNode,
    ) -> impl Iterator<Item = &'a str> {
        definition
            .members
            .iter()
            .filter_map(move |&id| self.province(id)?.owner.as_deref())
    }

    /// 为国家 `tag` 按 `candidates` 的顺序填补开局商人空位。
    ///
    /// 候选由贸易节点 ID 与任务组成；保留已有派驻，跳过不可达节点和不合法的任务，
    /// 到达商人容量即停止。未知国家不变更任何状态。
    pub fn seed_opening_merchants(
        &mut self,
        tag: &str,
        candidates: Vec<(String, MerchantAssignment)>,
    ) {
        let Some(country) = self.country(tag) else {
            return;
        };
        let available = self
            .merchant_capacity(tag)
            .unwrap()
            .saturating_sub(country.busy_merchants());
        if available == 0 || candidates.is_empty() {
            return;
        }
        let mut in_range = self.merchant_range_check(tag);
        let mut accepted = BTreeMap::new();
        for (id, assignment) in candidates {
            if country.merchants.contains_key(&id)
                || country.merchant_en_route(&id)
                || accepted.contains_key(&id)
            {
                continue;
            }
            let Some(definition) = self.trade_graph.nodes().get(&id) else {
                continue;
            };
            if (self.owns_trade_node_member(tag, definition) || in_range(definition))
                && self
                    .quote_merchant_mission(tag, &id, definition, &assignment)
                    .is_ok()
            {
                accepted.insert(id, assignment);
                if accepted.len() == available {
                    break;
                }
            }
        }
        drop(in_range);
        if !accepted.is_empty() {
            let nodes: Vec<_> = accepted.keys().cloned().collect();
            self.countries
                .get_mut(tag)
                .unwrap()
                .merchants
                .extend(accepted);
            if !self.trading_policy_rules.policies.is_empty() {
                self.merchants_changed(tag, &nodes.iter().map(String::as_str).collect::<Vec<_>>());
            }
            self.change_log.country(DirtyDomains::TRADE, tag);
        }
    }

    pub(crate) fn quote_merchant_mission(
        &self,
        tag: &str,
        node: &str,
        definition: &crate::TradeNode,
        assignment: &MerchantAssignment,
    ) -> Result<(), TradeError> {
        if self.main_trade_node(tag) == Some(node)
            && matches!(assignment, MerchantAssignment::Steer { .. })
        {
            return Err(TradeError::HomeNode);
        }
        if let MerchantAssignment::Steer { target } = assignment
            && !definition.outgoing.contains(target)
        {
            return Err(TradeError::InvalidEdge);
        }
        Ok(())
    }

    pub(crate) fn trade_collection_income(
        &self,
        tag: &str,
        node: &str,
        base: Money,
        assignment: Option<&MerchantAssignment>,
    ) -> Money {
        if base == Money::ZERO {
            return base;
        }
        self.country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
            .map_or(base, |rate| {
                rate.apply(
                    self.trade_collection_base(tag, node, base, assignment),
                    Money::ZERO,
                )
            })
            .max(Money::ZERO)
    }

    fn trade_collection_base(
        &self,
        tag: &str,
        node: &str,
        base: Money,
        assignment: Option<&MerchantAssignment>,
    ) -> Money {
        if self.main_trade_node(tag) == Some(node)
            && matches!(assignment, Some(MerchantAssignment::Collect))
        {
            base * (Money::ONE + self.economy_rules.home_merchant_income_bonus)
        } else {
            base
        }
    }

    pub(crate) fn set_merchant(
        &mut self,
        tag: &str,
        node: String,
        assignment: Option<MerchantAssignment>,
    ) -> Result<(), TradeError> {
        self.quote_merchant(tag, &node, assignment.as_ref())?;
        let merchants = &mut self.countries.get_mut(tag).unwrap().merchants;
        if let Some(assignment) = assignment {
            merchants.insert(node.clone(), assignment);
        } else {
            merchants.remove(&node);
        }
        self.merchants_changed(tag, &[&node]);
        self.change_log.country(DirtyDomains::TRADE, tag);
        Ok(())
    }

    /// Replaces the assignment at `source` with the order for `node` after validating both.
    /// A rejected order leaves all of `tag`'s merchants in place.
    pub(crate) fn reassign_merchant(
        &mut self,
        tag: &str,
        source: &str,
        node: String,
        assignment: MerchantAssignment,
    ) -> Result<(), TradeError> {
        self.quote_merchant_order(tag, &node, Some(&assignment), Some(source))?;
        let merchants = &mut self.countries.get_mut(tag).unwrap().merchants;
        merchants.remove(source);
        merchants.insert(node.clone(), assignment);
        self.merchants_changed(tag, &[source, &node]);
        self.change_log.country(DirtyDomains::TRADE, tag);
        Ok(())
    }

    pub(super) fn best_merchant_order(
        &self,
        tag: &str,
        batch: &mut TradeLedger,
    ) -> Option<(String, Option<MerchantAssignment>)> {
        let country = self.country(tag)?;
        let home = self.main_trade_node(tag);
        let mut nodes: BTreeSet<_> = self
            .owned_land_provinces(tag)
            .filter_map(|id| self.trade_graph.province_node(id))
            .filter(|&node| home != Some(node))
            .collect();
        nodes.extend(country.merchants.keys().map(String::as_str));
        if nodes.is_empty() {
            return None;
        }
        let mut options = Vec::new();
        let mut available = None;
        for node in nodes {
            let current = country.merchants.get(node);
            // 每个未派驻的候选节点都来自本国陆地省份，不需要逐任务重查容量和范围。
            if current.is_none()
                && (country.merchant_en_route(node)
                    || !*available.get_or_insert_with(|| {
                        country.busy_merchants() < self.merchant_capacity(tag).unwrap()
                    }))
            {
                continue;
            }
            if current.is_some() {
                options.push((node, None));
            }
            let Some(definition) = self.trade_graph.nodes().get(node) else {
                continue;
            };
            if current != Some(&MerchantAssignment::Collect) {
                options.push((node, Some(MerchantAssignment::Collect)));
            }
            if home != Some(node) {
                for target in &definition.outgoing {
                    let assignment = MerchantAssignment::Steer {
                        target: target.clone(),
                    };
                    if current != Some(&assignment) {
                        options.push((node, Some(assignment)));
                    }
                }
            }
        }
        if options.is_empty() {
            return None;
        }
        // 汇流只覆盖收集点上游；其他驻站的派遣和撤回仍会改变本埠力量。
        let nodes = self.trade_income_nodes(
            tag,
            options.iter().filter_map(|(node, assignment)| {
                matches!(assignment, Some(MerchantAssignment::Collect)).then_some(*node)
            }),
        );
        let forecast = batch.forecast(self, tag, &nodes);
        let mut best_income = forecast.income();
        let incomes = per_owner(
            &options,
            if nodes.len() >= 32 { 4 } else { usize::MAX },
            BatchSize::Ordinary,
            |_| 1,
            |(node, assignment)| forecast.merchant_income(node, assignment.as_ref()),
        );
        let mut best = None;
        for ((node, assignment), income) in options.into_iter().zip(incomes) {
            if income > best_income {
                best_income = income;
                best = Some((node.to_owned(), assignment));
            }
        }
        best
    }

    fn trade_collectors<'a>(&'a self, tag: &str) -> impl Iterator<Item = &'a str> {
        let country = &self.countries[tag];
        country
            .merchants
            .iter()
            .filter_map(|(id, assignment)| {
                matches!(assignment, MerchantAssignment::Collect).then_some(id.as_str())
            })
            .chain(self.main_trade_node(tag))
            .chain(
                self.fleets()
                    .values()
                    .filter_map(move |f| match &f.mission {
                        Some(FleetMission::Privateer { node_id }) if f.country == country.tag() => {
                            Some(node_id.as_str())
                        }
                        _ => None,
                    }),
            )
    }

    /// 改派和试算可以改变转运方向，必须保留所有可能汇入的路径。
    fn trade_income_nodes<'a>(
        &'a self,
        tag: &str,
        extra_collectors: impl IntoIterator<Item = &'a str>,
    ) -> Vec<&'a str> {
        upstream_trade_nodes(
            &self.trade_graph,
            self.trade_collectors(tag).chain(extra_collectors),
            |_, _| true,
        )
    }

    pub(crate) fn highest_trade_node(&self) -> Option<(String, String)> {
        let projection = self.trade_projection();
        let (node, _) = projection
            .nodes
            .iter()
            .max_by_key(|(_, f)| f.local + f.incoming)?;
        let leader = projection.nodes[node]
            .powers
            .iter()
            .max_by_key(|(_, v)| *v)
            .map_or("", |(t, _)| t.as_str());
        Some((node.clone(), leader.into()))
    }
    pub fn trade_projection(&self) -> TradeProjection {
        let sources = self.province_sources();
        let mut result = self
            .project_trade::<true>(self.prepare_trade_inputs(&sources, TradePreparation::Query));
        // 反向箭头显示每条边上的省权，直接取本批次的来源，不重复扫描省份。
        if self.economy_rules.trade_propagate_divider > Money::ZERO {
            for (id, source) in self.trade_graph.order.iter().zip(sources) {
                let (_, power) = source.into_inner().expect("full trade projection");
                let flow = result.nodes.get_mut(id).unwrap();
                flow.propagating
                    .extend(power.into_iter().filter_map(|(tag, weight)| {
                        self.propagated_power(weight)
                            .map(|amount| (tag.to_owned(), amount))
                    }));
            }
        }
        result
    }

    /// 按国家返回月贸易收入，不生成供界面展示的节点明细。
    pub(crate) fn trade_incomes(&self) -> BTreeMap<String, Money> {
        self.trade_incomes_for(TradePreparation::Query)
    }

    /// 只供月初预算作业使用。该作业不在共享查询的初始化闭包内运行。
    pub(super) fn monthly_trade_incomes(&self) -> BTreeMap<String, Money> {
        self.trade_incomes_for(TradePreparation::MonthlyBudget)
    }

    fn trade_incomes_for(&self, preparation: TradePreparation) -> BTreeMap<String, Money> {
        let inputs = self.prepare_trade_inputs(&self.province_sources(), preparation);
        self.project_trade::<false>(inputs).income
    }

    pub(crate) fn trade_income(&self, tag: &str) -> Money {
        let mut collectors = self.trade_collectors(tag).peekable();
        if collectors.peek().is_none() {
            return Money::ZERO;
        }
        // 同一只读世界内按国家共享跨节点修正，独立报价包含商人和转运，最后按原序汇流。
        ledger::Batch::new(self).settled_income(self, tag, collectors)
    }

    /// 对国家 `tag` 一次结算本埠、收集点和派驻商人的上游，返回总收入与各派驻点的显示金额。
    pub(super) fn trade_income_and_missions(&self, tag: &str) -> (Money, BTreeMap<String, Money>) {
        let missions = &self.countries[tag].merchants;
        let nodes = self.trade_income_nodes(tag, missions.keys().map(String::as_str));
        let mut ledger = TradeLedger::default();
        let forecast = ledger.forecast(self, tag, &nodes);
        (forecast.income(), forecast.merchant_amounts())
    }

    /// 转运额按本国力量占比分摊节点价值，最高为节点流出总额，零力量时为零。
    pub(crate) fn transferred_amount(
        value: Money,
        own: Money,
        power: Money,
        outgoing: Money,
    ) -> Money {
        (value * own.checked_div(power).unwrap_or_default()).min(outgoing)
    }

    pub(crate) fn node_power(&self, province: u32, tag: &str) -> Option<(i64, bool)> {
        let node = self.trade_graph.province_node(province)?;
        self.trade_node_power(node).for_country(tag)
    }

    pub(crate) fn trade_node_power<'a>(&'a self, node: &'a str) -> TradeNodePower<&'a str> {
        let mut power =
            self.base_node_power(node, &RegionCache::new(self), &self.province_sources());
        self.apply_node_trade_power_factors(node, &mut power);
        TradeNodePower::new(power)
    }

    fn base_node_power<'a>(
        &'a self,
        node: &'a str,
        regions: &RegionCache,
        sources: &[ProvinceSource<'a>],
    ) -> BTreeMap<&'a str, i128> {
        let (_, mut power) = self.provincial_input(
            node,
            sources,
            &mut TradeModifiers::default(),
            regions,
            |_| false,
        );
        self.add_trade_patrol_power(node, self.protecting_fleets(node), None, &mut power);
        power
    }

    /// 按完整贸易投影的力量排序返回指定节点的国家；同分按标签升序，跳过未知节点。
    /// 商船旗帜读取本地与相邻下游省权、护航和商人，无需计算货值、流量和收入。
    pub fn trade_power_rankings<'a>(
        &'a self,
        nodes: &BTreeSet<&'a str>,
    ) -> BTreeMap<&'a str, Vec<&'a str>> {
        let merchants = self.trade_merchants(|id| nodes.contains(id));
        let regions = RegionCache::new(self);
        let sources = self.province_sources();
        let mut rankings = BTreeMap::new();
        for &id in nodes {
            if !self.trade_graph.nodes().contains_key(id) {
                continue;
            }
            let mut base = self.base_node_power(id, &regions, &sources);
            self.apply_node_trade_power_factors_with(id, &mut base, |tag| {
                self.national_power(
                    tag,
                    id,
                    self.country_rate(tag, ModifierKey::GlobalTradePower),
                )
            });
            let powers = self.with_trade_merchants(id, base, merchants.get(id), None);
            let mut ranked: Vec<_> = powers.into_iter().collect();
            ranked.sort_unstable_by_key(|&(tag, power)| (std::cmp::Reverse(power), tag));
            rankings.insert(id, ranked.into_iter().map(|(tag, _)| tag).collect());
        }
        rankings
    }

    /// 全图投影用每个节点的本地货值和省权，汇流仍按拓扑顺序执行。
    fn prepare_trade_inputs<'a>(
        &'a self,
        sources: &[ProvinceSource<'a>],
        preparation: TradePreparation,
    ) -> Vec<(&'a str, TradeInput<'a>)> {
        let nodes: Vec<_> = self.trade_graph.order.iter().map(String::as_str).collect();
        if nodes.is_empty() {
            return Vec::new();
        }
        let regions = RegionCache::new(self);
        let by_node = self.trade_patrols_by_node();
        let input = |id: &'a str, modifiers: &mut TradeModifiers<'a>| {
            let fleets = self.trade_patrol_fleets(&by_node, id);
            let raw = self.provincial_input(id, sources, modifiers, &regions, |_| true);
            let input = self.trade_input(id, fleets, raw, true, |tag| {
                let global = modifiers
                    .global_power
                    .entry(tag)
                    .or_insert_with(|| self.country_rate(tag, ModifierKey::GlobalTradePower));
                self.national_power(tag, id, *global)
            });
            (id, input)
        };
        let cost = |id: &&str| self.trade_graph.nodes()[*id].members.len();
        // 外层并行决议可能正持有共享投影的 OnceLock。初始化时不能再窃取等待该锁的任务。
        let parallel = matches!(preparation, TradePreparation::MonthlyBudget)
            || rayon::current_thread_index().is_none();
        if parallel && nodes.iter().map(cost).sum::<usize>() >= 256 {
            per_owner(&nodes, 2, BatchSize::Ordinary, cost, |&id| {
                input(id, &mut TradeModifiers::default())
            })
        } else {
            let mut modifiers = TradeModifiers::default();
            nodes.iter().map(|&id| input(id, &mut modifiers)).collect()
        }
    }

    fn trade_patrols(&self) -> impl Iterator<Item = (&str, u32, &Fleet)> {
        self.fleets().iter().filter_map(|(&id, fleet)| {
            let node_id = fleet.mission.as_ref()?.node_id();
            (!fleet.retreating).then_some((node_id, id, fleet))
        })
    }

    fn trade_patrols_by_node(&self) -> TradePatrols {
        let mut by_node = TradePatrols::new();
        for (node, id, _) in self.trade_patrols() {
            by_node.entry(node.to_owned()).or_default().push(id);
        }
        by_node
    }

    fn trade_patrol_fleets<'a>(
        &'a self,
        patrols: &TradePatrols,
        node: &str,
    ) -> impl Iterator<Item = (u32, &'a Fleet)> {
        patrols
            .get(node)
            .into_iter()
            .flatten()
            .map(move |&id| (id, &self.fleets()[&id]))
    }

    fn protecting_fleets<'a>(&'a self, node: &'a str) -> impl Iterator<Item = (u32, &'a Fleet)> {
        self.trade_patrols()
            .filter_map(move |(assigned, id, fleet)| (assigned == node).then_some((id, fleet)))
    }

    /// 与 active_trade_nodes 相同，按派驻、所有权和巡航判断，不要求正贸易力量。
    /// 每次进入节点只遍历一遍成员省和舰队，标签去重后沿用 landed_country_tags 的顺序。
    pub(crate) fn active_trade_countries<'a>(&'a self, node: &'a str) -> BTreeSet<&'a str> {
        let owners = self.trade_node_owners(&self.trade_graph.nodes()[node]);
        let merchants = self
            .country_entries()
            .filter(|(_, country)| country.merchants.contains_key(node))
            .map(|(tag, _)| tag.as_str());
        let patrols = self
            .protecting_fleets(node)
            .map(|(_, fleet)| fleet.country.as_str());
        let mut active: BTreeSet<_> = owners.chain(merchants).chain(patrols).collect();
        active.retain(|tag| self.owned_land.contains_key(*tag));
        active
    }

    fn province_sources(&self) -> Vec<ProvinceSource<'_>> {
        self.trade_graph
            .order
            .iter()
            .map(|_| OnceLock::new())
            .collect()
    }

    fn provincial_input<'a>(
        &'a self,
        id: &str,
        sources: &[ProvinceSource<'a>],
        modifiers: &mut TradeModifiers<'a>,
        regions: &RegionCache,
        local: impl Fn(usize) -> bool,
    ) -> (Money, BTreeMap<&'a str, i128>) {
        let mut read = |node: &str| {
            let i = self.trade_graph.position[node];
            sources[i].get_or_init(|| {
                let bases = &mut modifiers.province_bases;
                if local(i) {
                    self.trade_province_inputs::<true, true>(node, bases, None, regions, None)
                } else {
                    self.trade_province_inputs::<false, true>(node, bases, None, regions, None)
                }
            })
        };
        let (value, mut power) = read(id).clone();
        for target in self.propagation_sources(id) {
            self.add_propagated_power(&mut power, read(target).1.iter().map(|(&t, &p)| (t, p)));
        }
        (value, power)
    }

    fn propagation_sources(&self, id: &str) -> impl Iterator<Item = &str> {
        (self.economy_rules.trade_propagate_divider > Money::ZERO)
            .then(|| &self.trade_graph.nodes()[id].outgoing)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    fn propagated_power(&self, weight: i128) -> Option<Money> {
        let rules = &self.economy_rules;
        let amount = money(weight / 2).checked_div(rules.trade_propagate_divider)?;
        (amount >= rules.trade_propagate_threshold).then(|| amount.trunc_with_scale(3))
    }

    /// 每条出边单独用下游本国省权判定门槛；传入权重不再沿下一条边传播。
    fn add_propagated_power<'a>(
        &self,
        power: &mut BTreeMap<&'a str, i128>,
        source: impl Iterator<Item = (&'a str, i128)>,
    ) {
        for (tag, weight) in source {
            if let Some(amount) = self.propagated_power(weight) {
                *power.entry(tag).or_default() += units(amount) * 2;
            }
        }
    }

    fn trade_input<'a>(
        &'a self,
        id: &str,
        fleets: impl Iterator<Item = (u32, &'a Fleet)>,
        (local, mut power): (Money, BTreeMap<&'a str, i128>),
        collect_raiders: bool,
        national: impl FnMut(&'a str) -> i64,
    ) -> TradeInput<'a> {
        let mut raiders = Vec::new();
        let escorts = fleets.filter(|&(fleet_id, f)| {
            if matches!(f.mission, Some(FleetMission::Privateer { .. })) {
                if collect_raiders && self.active_privateer(fleet_id, f, id) {
                    raiders.push(f);
                }
                false
            } else {
                true
            }
        });
        self.add_trade_patrol_power(id, escorts, None, &mut power);
        self.apply_node_trade_power_factors_with(id, &mut power, national);
        TradeInput {
            raiders,
            local: units(local / Money::from(12)),
            power,
        }
    }

    fn add_trade_patrol_power<'a>(
        &self,
        id: &str,
        fleets: impl Iterator<Item = (u32, &'a Fleet)>,
        candidate: Option<(u32, &'a Fleet)>,
        power: &mut BTreeMap<&'a str, i128>,
    ) {
        let mut seas = None;
        for (fleet_id, f) in fleets {
            if matches!(f.mission, Some(FleetMission::ProtectTrade { .. }))
                && Some(fleet_id) != candidate.map(|(fleet_id, _)| fleet_id)
                && !self.fleet_engaged(fleet_id)
                && seas
                    .get_or_insert_with(|| self.trade_seas(id))
                    .contains(&f.province)
            {
                *power.entry(&f.country).or_default() += units(self.protection_power(f)) * 2;
            }
        }
        if let Some((_, fleet)) = candidate {
            *power.entry(&fleet.country).or_default() += units(self.protection_power(fleet)) * 2;
        }
    }

    /// 省份明细与地区统计只读取省贡献，不含护航、商人、节点倍率和殖民转移。
    pub fn province_trade_power(&self, id: u32) -> Option<ProvincePowerInputs> {
        let province = self.province(id)?;
        if province.kind != ProvinceKind::Land || !self.active_provinces.contains(&id) {
            return None;
        }
        let country = &self.countries[province.owner.as_deref()?];
        Some(self.province_power_inputs(id, province, country, |key| {
            (
                self.province_modifiers_with_yields(id, province, key, self.modifier_date),
                None,
            )
        }))
    }

    fn province_power_inputs<'a>(
        &self,
        id: u32,
        province: &crate::Province,
        country: &crate::Country,
        mut modifiers: impl FnMut(
            ModifierKey,
        ) -> (super::LocalModifiers, Option<&'a ModifierAccumulator>),
    ) -> ProvincePowerInputs {
        let capital = country.capital == Some(id);
        let mut flat = modifiers(ModifierKey::ProvinceTradePowerValue)
            .0
            .modifiers
            .finish()
            .flat_total;
        let rules = &self.economy_rules;
        if capital {
            flat += rules.trade_capital_power;
        }
        let base = rules.trade_power_per_dev.map_or(Money::ONE, |per_dev| {
            per_dev * Money::from(province.development.total().unwrap_or_default())
        });
        let mut rate = modifiers(ModifierKey::ProvinceTradePowerModifier)
            .0
            .modifiers
            .finish();
        if rules.coastal_trade_power_permille != 0 && self.port_sea(id).is_some() {
            rate.permille_total = rate
                .permille_total
                .saturating_add(rules.coastal_trade_power_permille);
        }
        // 明细和权重共用同一次自治下限计算，国家修正也沿用本批次的省权缓存。
        let effective_autonomy_milli = if capital {
            0
        } else {
            province.local_autonomy_milli.max(
                self.autonomy_floor_with(id, province, || modifiers(ModifierKey::MinLocalAutonomy)),
            )
        };
        let autonomy_factor = Self::autonomy_factor_for(
            effective_autonomy_milli,
            self.autonomy_curve(id).trade_power,
        );
        let before_mercantilism =
            rate.apply((base + flat).max(Money::ZERO), Money::ZERO) * autonomy_factor;
        let mercantilism =
            Money::new(i64::from(country.mercantilism_milli), 5) * rules.mercantilism_trade_power;
        let after_mercantilism = before_mercantilism * (Money::ONE + mercantilism).max(Money::ZERO);
        ProvincePowerInputs {
            flat,
            local_permille: rate.permille_total,
            stored_autonomy_milli: province.local_autonomy_milli,
            effective_autonomy_milli,
            autonomy_factor,
            before_mercantilism,
            after_mercantilism,
            weight: units(after_mercantilism) * 2,
        }
    }

    fn trade_province_inputs<'a, const LOCAL: bool, const POWER: bool>(
        &'a self,
        id: &str,
        by_owner: &mut BTreeMap<&'a str, Box<ledger::Account>>,
        batch: Option<&ledger::Batch>,
        regions: &RegionCache,
        retained: Option<&BTreeMap<&str, i128>>,
    ) -> (Money, BTreeMap<&'a str, i128>) {
        let mut local = Money::ZERO;
        let mut power = BTreeMap::<&'a str, i128>::new();
        // 同一只读批次复用各国的共同修正，再为每省追加自己的修正条目。
        for &id in &self.trade_graph.nodes()[id].members {
            if !self.active_provinces.contains(&id) {
                continue;
            }
            let province = &self.provinces[&id];
            if province.kind != ProvinceKind::Land {
                continue;
            }
            if !LOCAL
                && let Some(retained) = retained
                && province
                    .owner
                    .as_deref()
                    .is_some_and(|owner| retained.contains_key(owner))
            {
                continue;
            }
            // 账本与国家表共用行号。直接路径只在确实需要省权时读取国家行。
            let participant = province.owner.as_deref().map(|owner| {
                let (account, row): (&ledger::Account, _) = match batch {
                    Some(batch) => {
                        let index = self.countries.offset(owner).expect("trade participant");
                        (batch.account_at(index), Some(index))
                    }
                    None => (by_owner.entry(owner).or_default(), None),
                };
                (owner, account, row)
            });
            let country_rows = TimedInputs::new();
            let national = |key| {
                let (owner, account, _) = participant?;
                Some(account.base(key, || {
                    let mut base = ModifierAccumulator::new(key);
                    self.collect_country_modifiers_for(
                        &ModifierCountry::new(self, owner),
                        key,
                        &mut base,
                        Some(&country_rows),
                    );
                    base
                }))
            };
            // 货值与省权只在当前成员省内共享行，未取任何修正时也不查表。
            let timed = std::cell::OnceCell::new();
            let modifiers = |key| {
                let row = Some(*timed.get_or_init(|| self.timed_province_row(id)));
                // 自治地方来源只追加条目，保留国家借用直到知道地方项是否为空。
                let base = national(key);
                let (initial, deferred) = if key == ModifierKey::MinLocalAutonomy {
                    (ModifierAccumulator::new(key), base)
                } else {
                    (
                        base.cloned()
                            .unwrap_or_else(|| ModifierAccumulator::new(key)),
                        None,
                    )
                };
                let local = self.local_modifiers_with_yields(
                    id,
                    province,
                    key,
                    initial,
                    || {
                        let (owner, account, _) = participant?;
                        self.tolerance_with(id, |faith, scope| {
                            Some(account.tolerance_flat(self, owner, faith, || {
                                let local = ModifierAccumulator::new(faith);
                                if scope == crate::ModifierScope::Country {
                                    return local;
                                }
                                self.add_local_modifiers(
                                    id,
                                    province,
                                    faith,
                                    local,
                                    || self.province_tolerance(id),
                                    super::LocalContext {
                                        timed: row,
                                        ..Default::default()
                                    },
                                )
                            }))
                        })
                    },
                    super::LocalContext {
                        active_land: Some(province),
                        timed: row,
                        regions: Some(regions),
                        ..Default::default()
                    },
                );
                (local, deferred)
            };
            if LOCAL
                && let Some(output) =
                    self.goods_with_modifiers(province, |key| modifiers(key).0.modifiers)
            {
                local += output.node_value.max(Money::ZERO);
            }
            if POWER && let Some((owner, _, row)) = participant {
                let weight = self
                    .trade_company_region(id)
                    .and_then(|region| regions.inputs(self, region))
                    .and_then(|input| input.power.get(&id).copied())
                    .unwrap_or_else(|| {
                        let country = match row {
                            Some(index) => self.countries.at(index),
                            None => &self.countries[owner],
                        };
                        self.province_power_inputs(id, province, country, modifiers)
                            .weight
                    });
                *power.entry(owner).or_default() += weight;
            }
        }
        (local, power)
    }

    fn national_power(&self, tag: &str, node: &str, global_rate: i64) -> i64 {
        let domestic = if self.main_trade_node(tag) == Some(node) {
            self.country_rate(tag, ModifierKey::GlobalOwnTradePower)
        } else {
            0
        };
        1_000 + global_rate + domestic
    }

    fn node_power_factor(&self, tag: &str, node: &str, national: i64) -> i64 {
        (national + self.policy_power(tag, node)).max(0)
    }

    /// 先按节点倍率折算有效贸易权重，再按属国类型规则转给宗主。
    pub(crate) fn apply_node_trade_power_factors<'a>(
        &'a self,
        node: &str,
        power: &mut BTreeMap<&'a str, i128>,
    ) {
        self.apply_node_trade_power_factors_with(node, power, |tag| {
            self.national_power(
                tag,
                node,
                self.country_rate(tag, ModifierKey::GlobalTradePower),
            )
        });
        self.reduce_embargoes(power);
    }

    fn apply_node_trade_power_factors_with<'a>(
        &'a self,
        node: &str,
        power: &mut BTreeMap<&'a str, i128>,
        mut national: impl FnMut(&'a str) -> i64,
    ) {
        for (tag, value) in power.iter_mut() {
            let factor = self.node_power_factor(tag, node, national(tag));
            *value = *value * i128::from(factor) / 1000;
        }
        let transfer_permille = i128::from(
            self.diplomacy_rules
                .colony_trade_transfer_permille
                .min(1_000),
        );
        if transfer_permille > 0 {
            let mut transfers = Vec::new();
            for (subject, remaining) in power.iter_mut() {
                let Some(tie) = self.diplomacy.subject(subject) else {
                    continue;
                };
                if !self
                    .subject_rules(subject)
                    .map_or(tie.kind == crate::SubjectKind::Colony, |rules| {
                        rules.transfer_trade_power
                    })
                {
                    continue;
                }
                let moved = *remaining * transfer_permille / 1_000;
                if moved <= 0 {
                    continue;
                }
                *remaining -= moved;
                transfers.push((tie.overlord.as_str(), moved));
            }
            // 下级上缴的权重不再作为上级向更高宗主转出的基数。
            for (overlord, moved) in transfers {
                *power.entry(overlord).or_default() += moved;
            }
        }
        // Move each payer's own contribution once. Received shares are not re-exported.
        let mut incoming = BTreeMap::<&str, i128>::new();
        for truce in self
            .war_state
            .truces
            .iter()
            .filter(|t| t.trade.is_some() && t.active_on(self.government_eval_date()))
        {
            let treaty = truce.trade.as_ref().unwrap();
            let [left, right] = truce.countries();
            let payer = if left == &treaty.recipient {
                right
            } else {
                left
            };
            if let Some(own) = power.get_mut(payer.as_str()) {
                let moved = *own * i128::from(treaty.share_permille) / 1000;
                *own -= moved;
                *incoming.entry(treaty.recipient.as_str()).or_default() += moved;
            }
        }
        // League dues use the same pre-merchant weights as compulsory trade transfers.
        for (member, leader) in &self.diplomacy.trade_league_leaders {
            if let Some(own) = power.get_mut(member.as_str()) {
                let moved = *own / 2;
                *own -= moved;
                *incoming.entry(leader.as_str()).or_default() += moved;
            }
        }
        for (actor, value) in incoming {
            *power.entry(actor).or_default() += value;
        }
        power.retain(|_, value| *value > 0);
    }

    fn merchant_base(&self, tag: &str) -> Money {
        let rows = TimedInputs::new();
        let input = ModifierCountry::new(self, tag);
        let known = input.get().is_some();
        let read = |key| {
            let mut value = ModifierAccumulator::new(key);
            if known {
                self.collect_country_modifiers_for(&input, key, &mut value, Some(&rows));
            }
            value.finish()
        };
        let base =
            self.economy_rules.merchant_power + read(ModifierKey::PlacedMerchantPower).flat_total;
        let rate = read(ModifierKey::PlacedMerchantPowerModifier).permille_total;
        base * Money::new((1000 + rate).max(0), 3)
    }

    fn merchant_bonus_with(&self, tag: &str, id: &str, global_rate: impl FnOnce() -> i64) -> i128 {
        self.merchant_bonus_from(tag, id, self.merchant_base(tag), || {
            self.national_power(tag, id, global_rate())
        })
    }

    fn merchant_bonus_from(
        &self,
        tag: &str,
        id: &str,
        mut amount: Money,
        national: impl FnOnce() -> i64,
    ) -> i128 {
        let rules = &self.economy_rules;
        if rules.caravan_factor > Money::ZERO && self.trade_graph.is_inland(id) {
            let development: u64 = self
                .owned_land_provinces(tag)
                .filter_map(|p| self.provinces[&p].development.total())
                .sum();
            let caravan = (Money::from(development) / rules.caravan_factor)
                .max(rules.caravan_power_min)
                .min(rules.caravan_power_max);
            amount += caravan * Money::new(self.country_factor(tag, ModifierKey::CaravanPower), 3);
        }
        let base = units(amount) * 2;
        if base > 0 {
            base * i128::from(self.node_power_factor(tag, id, national())) / 1_000
        } else {
            0
        }
    }

    fn trade_merchants<'a>(&'a self, mut includes: impl FnMut(&str) -> bool) -> MerchantPowers<'a> {
        let mut merchants = MerchantPowers::new();
        for (tag, country) in self.countries.iter() {
            let mut base = None;
            for id in country.merchants.keys().filter(|id| includes(id)) {
                let bonus = self.merchant_bonus_with(tag, id, || {
                    *base.get_or_insert_with(|| {
                        self.country_rate(tag, ModifierKey::GlobalTradePower)
                    })
                });
                if bonus > 0 {
                    merchants.entry(id).or_default().insert(tag, bonus);
                }
            }
        }
        merchants
    }

    fn with_trade_merchants<'a>(
        &self,
        id: &str,
        mut power: BTreeMap<&'a str, i128>,
        merchants: Option<&BTreeMap<&'a str, i128>>,
        batch: Option<&ledger::Batch>,
    ) -> BTreeMap<&'a str, i128> {
        if let Some(merchants) = merchants {
            for (&tag, &bonus) in merchants {
                *power.entry(tag).or_default() += bonus;
            }
        }
        self.apply_merchant_factors(id, &mut power, |tag| &self.countries[tag].merchants, batch);
        power
    }

    fn apply_merchant_factors<'a>(
        &self,
        id: &str,
        power: &mut BTreeMap<&str, i128>,
        orders: impl Fn(&str) -> &'a BTreeMap<String, MerchantAssignment>,
        batch: Option<&ledger::Batch>,
    ) {
        let rules = &self.economy_rules;
        power.retain(|&tag, value| {
            let missions = orders(tag);
            let bonus = if self.main_trade_node(tag) == Some(id) {
                let mut count = 0u32;
                for (node, order) in missions {
                    if node != id {
                        if matches!(order, MerchantAssignment::Collect) {
                            return true;
                        }
                        count += 1;
                    }
                }
                (rules.trade_power_home_bonus * Money::from(count))
                    .min(rules.trade_power_home_bonus_max)
            } else if matches!(missions.get(id), Some(MerchantAssignment::Collect)) {
                rules.trade_non_capital_office.unwrap_or_default()
            } else {
                return true;
            };
            *value = *value * (1000 + units(bonus)).max(0) / 1000;
            *value > 0
        });
        match batch {
            Some(batch) => {
                self.reduce_embargoes_with(power, |tag| batch.embargo_efficiency(self, tag))
            }
            None => self.reduce_embargoes(power),
        }
    }

    pub fn steering_for(&self, tag: &str, node: &str) -> i64 {
        (1000
            + self.country_rate(tag, ModifierKey::TradeSteering)
            + self.investment_steering(tag, node))
        .max(0)
    }

    pub(crate) fn steering_beneficiary<'a>(&'a self, tag: &'a str) -> &'a str {
        self.war_state
            .truces
            .iter()
            .find_map(|truce| {
                let obligation = truce.trade.as_ref()?;
                (obligation.steer
                    && obligation.recipient != tag
                    && truce.countries().iter().any(|t| t == tag)
                    && truce.active_on(self.government_eval_date()))
                .then_some(obligation.recipient.as_str())
            })
            .unwrap_or(tag)
    }
    fn trade_weights<'a>(
        &'a self,
        id: &str,
        power: &BTreeMap<&'a str, i128>,
        assignment: impl Fn(&'a str) -> Option<&'a MerchantAssignment>,
        mut steering_factor: impl FnMut(&'a str) -> i64,
    ) -> TradeWeights<&'a str> {
        let node = &self.trade_graph.nodes()[id];
        // 转运的 None 排在各收集国前面，余数按这个顺序逐份分配。
        let mut collection = vec![(None, 0)];
        let mut transfer = 0;
        let mut steering = BTreeMap::<&str, i128>::new();
        let redirected;
        let power = if self
            .war_state
            .truces
            .iter()
            .any(|t| t.trade.as_ref().is_some_and(|term| term.steer))
        {
            // 每个实际权重只归属一次；接受同一条约的多份权重合并后再分账。
            redirected = power
                .iter()
                .fold(BTreeMap::new(), |mut weights, (&tag, &amount)| {
                    *weights.entry(self.steering_beneficiary(tag)).or_default() += amount;
                    weights
                });
            &redirected
        } else {
            power
        };
        for (&tag, &power) in power {
            if self.main_trade_node(tag) == Some(id) {
                collection.push((Some(tag), power));
                continue;
            }
            match assignment(tag) {
                // 缺少异地收集定义的微世界沿用对半分流，显式零值则全额收集。
                Some(MerchantAssignment::Collect)
                    if self.economy_rules.trade_non_capital_office.is_none() =>
                {
                    collection.push((Some(tag), power / 2));
                    transfer += power / 2;
                }
                Some(MerchantAssignment::Collect) => collection.push((Some(tag), power)),
                // 单出口节点总是把完整转运量送向同一个下游。
                Some(MerchantAssignment::Steer { target })
                    if node.outgoing.len() > 1 && node.outgoing.contains(target) =>
                {
                    let weight = power * i128::from(steering_factor(tag)) / 1_000;
                    if weight > 0 {
                        *steering.entry(target.as_str()).or_default() += weight;
                    }
                    transfer += power;
                }
                _ => transfer += power,
            }
        }
        if collection.len() == 1 {
            transfer = transfer.max(1);
        }
        if transfer > 0 {
            collection[0].1 = transfer;
        } else {
            collection.remove(0);
        }
        TradeWeights {
            total_power: power.values().sum(),
            pirates: vec![],
            collection,
            steering: if transfer == 0 {
                Vec::new()
            } else if steering.is_empty() {
                node.outgoing
                    .iter()
                    .map(|edge| (edge.as_str(), 1))
                    .collect()
            } else {
                steering.into_iter().collect()
            },
        }
    }

    fn project_trade<const FLOWS: bool>(
        &self,
        inputs: Vec<(&str, TradeInput<'_>)>,
    ) -> TradeProjection {
        let mut result = TradeProjection::default();
        let mut incoming = vec![Money::ZERO; self.trade_graph.order.len()];
        let mut incomes = BTreeMap::<&str, Money>::new();
        let mut rates = BTreeMap::new();
        let merchants = self.trade_merchants(|_| true);
        for (id, input) in inputs {
            let received = incoming[self.trade_graph.position[id]];
            let mut flow = FLOWS.then(|| result.nodes.entry(id.to_owned()).or_default());
            let available = input.local + units(received);
            let powers = self.with_trade_merchants(id, input.power, merchants.get(id), None);
            if let Some(flow) = &mut flow {
                flow.local = money(input.local);
                flow.incoming = received;
                // The allocator doubles all weights to preserve half-power collection.
                flow.powers.extend(
                    powers
                        .iter()
                        .map(|(&tag, &power)| (tag.to_owned(), money(power) / Money::TWO)),
                );
            }
            let mut weights = self.trade_weights(
                id,
                &powers,
                |tag| self.countries[tag].merchants.get(id),
                |tag| self.steering_for(tag, id),
            );
            weights.pirates = self.privateer_weights(&powers, input.raiders);
            if let Some(flow) = &mut flow {
                flow.privateer_power.extend(
                    weights
                        .pirates
                        .iter()
                        .map(|&(tag, p)| (tag.to_owned(), money(p) / Money::TWO)),
                );
            }
            let Distribution {
                shares,
                outgoing,
                spoils,
            } = weights.distribute(available);
            for (tag, gross) in spoils {
                let paid = self.privateer_payment(gross);
                if let Some(flow) = &mut flow {
                    flow.privateer_income.insert(tag.to_owned(), paid);
                    flow.unclaimed += money(gross) - paid;
                }
                if !paid.is_zero() {
                    *incomes.entry(tag).or_default() += paid;
                }
            }
            for (tag, amount) in shares {
                if let Some(tag) = tag {
                    if let Some(flow) = &mut flow {
                        flow.collected.insert(tag.to_owned(), money(amount));
                    }
                    if amount != 0 {
                        let assignment = self.countries[tag].merchants.get(id);
                        let collected =
                            self.trade_collection_base(tag, id, money(amount), assignment);
                        let income = rates
                            .entry(tag)
                            .or_insert_with(|| {
                                self.country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
                                    .unwrap()
                            })
                            .apply(collected, Money::ZERO)
                            .max(Money::ZERO);
                        *incomes.entry(tag).or_default() += income;
                    }
                } else if outgoing.is_empty()
                    && let Some(flow) = &mut flow
                {
                    flow.unclaimed += money(amount);
                }
            }
            if let Some(flow) = flow {
                flow.outgoing.extend(
                    outgoing
                        .iter()
                        .map(|&(target, value)| (target.to_owned(), money(value))),
                );
            }
            for (target, amount) in outgoing {
                incoming[self.trade_graph.position[target]] += money(amount);
            }
        }
        result.income = incomes
            .into_iter()
            .map(|(tag, income)| (tag.to_owned(), money(units(income))))
            .collect();
        result
    }
}

fn upstream_trade_nodes<'a>(
    graph: &'a TradeGraph,
    collectors: impl IntoIterator<Item = &'a str>,
    mut needs_flow: impl FnMut(usize, usize) -> bool,
) -> Vec<&'a str> {
    let mut needed = vec![false; graph.order.len()];
    for id in collectors {
        if let Some(&i) = graph.position.get(id) {
            needed[i] = true;
        }
    }
    // 逆拓扑只展开需要结算的入边。下游反向传播的省权仍由 propagation_sources 单独读取。
    let mut ordered = Vec::new();
    for i in (0..needed.len()).rev() {
        if needed[i] {
            ordered.push(graph.order[i].as_str());
            for &upstream in &graph.incoming[i] {
                if !needed[upstream] && needs_flow(upstream, i) {
                    needed[upstream] = true;
                }
            }
        }
    }
    ordered.reverse();
    ordered
}

fn units(value: Money) -> i128 {
    let mut value = value.trunc_with_scale(3);
    value.rescale(3);
    value.mantissa()
}

fn money(units: i128) -> Money {
    Money::from_i128_with_scale(units, 3)
}

fn split<K>(amount: i128, mut shares: Vec<(K, i128)>) -> Vec<(K, i128)> {
    let total = shares.iter().map(|&(_, weight)| weight).sum::<i128>();
    let mut remainder = amount;
    for (_, weight) in &mut shares {
        *weight = amount * *weight / total;
        remainder -= *weight;
    }
    for (_, value) in shares.iter_mut().take(remainder as usize) {
        *value += 1;
    }
    shares
}

impl World {
    pub(super) fn best_privateering(&self, id: u32) -> Option<String> {
        let tag = &self.fleets()[&id].country;
        if !self.rewards_privateering(tag) {
            return None;
        }
        let nodes = self
            .merchant_reach(tag)
            .into_iter()
            .filter(|id| !self.trade_graph.is_inland(id))
            .collect::<Vec<_>>();
        let quotes = TradeLedger::default().protection_quotes(self, tag, id, &nodes);
        let best_escort = quotes
            .iter()
            .map(|q| q.projected_monthly_income_delta)
            .max()?
            .max(Money::ZERO);
        quotes
            .into_iter()
            .filter_map(|q| Some((q.privateer?.income_delta, q.node_id)))
            .max()
            .filter(|(delta, _)| *delta > best_escort)
            .map(|(_, node)| node)
    }

    pub(super) fn best_protection(&self, id: u32) -> Option<String> {
        let f = &self.fleets()[&id];
        let tag = f.country.as_str();
        let mut nodes: BTreeSet<_> = self
            .owned_land_provinces(tag)
            .filter_map(|p| self.trade_graph.province_node(p))
            .collect();
        nodes.extend(self.countries[tag].merchants.keys().map(String::as_str));
        let mut options = nodes
            .into_iter()
            .filter(|n| self.protection_route(f, n).is_ok())
            .peekable();
        let first = options.next()?;
        if options.peek().is_none() {
            return Some(first.into());
        }
        let nodes = self.trade_income_nodes(tag, None);
        let mut ledger = TradeLedger::default();
        let forecast = ledger.forecast(self, tag, &nodes);
        let mut best = None;
        for node in std::iter::once(first).chain(options) {
            let income = forecast.protection_income(node, id);
            if best.is_none_or(|(v, _)| income > v) {
                best = Some((income, node))
            }
        }
        best.map(|(_, n)| n.into())
    }
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../../tests/unit/world/trade_fixtures.rs"]
pub(super) mod test_fixtures;

#[cfg(test)]
#[path = "../../tests/unit/world/trade.rs"]
mod tests;
