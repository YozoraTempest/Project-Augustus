// SPDX-License-Identifier: GPL-3.0-only
use std::collections::{BTreeMap, BTreeSet};

use crate::{
    DirtyDomains, Fleet, FleetMission, MerchantAssignment, ModifierAccumulator, ModifierKey, Money,
    ProvinceKind, TradeError, TradeGraph, TradeProjection,
    compute::{BatchSize, per_owner},
    trade::TradeNodePower,
};

use super::World;

pub(super) mod forecast;
use forecast::TradeForecast;

type MerchantPowers<'a> = BTreeMap<&'a str, BTreeMap<&'a str, i128>>;
type TradePatrols = BTreeMap<String, Vec<u32>>;
type TradeShares<K> = Vec<(Option<K>, i128)>;
type TradeTransfers<K> = Vec<(K, i128)>;

#[derive(Clone)]
struct TradeWeights<K> {
    collection: TradeShares<K>,
    steering: TradeTransfers<K>,
}

impl<K> TradeWeights<K> {
    fn distribute(self, available: i128) -> (TradeShares<K>, TradeTransfers<K>) {
        let shares = split(available, self.collection);
        let outgoing = match (shares.first(), self.steering.is_empty()) {
            (Some(&(None, amount)), false) => split(amount, self.steering),
            _ => Vec::new(),
        };
        (shares, outgoing)
    }
}

struct TradeInput<'a> {
    local: i128,
    power: BTreeMap<&'a str, i128>,
}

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

mod ledger;
mod policies;
pub(crate) use ledger::TradeLedger;

#[derive(Default)]
struct TradeModifiers<'a> {
    province_bases: BTreeMap<(&'a str, ModifierKey), ModifierAccumulator>,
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

    /// 返回现有领土和贸易范围内的节点；同一次面板查询的各报价共用结果。
    pub(crate) fn merchant_reach<'a>(&'a self, tag: &str) -> BTreeSet<&'a str> {
        let range = self.merchant_range(tag);
        let owned = self.owned_land_provinces(tag);
        let mut nodes: BTreeSet<_> = owned
            .filter_map(|id| self.trade_graph.province_node(id))
            .collect();
        if range > 0 {
            let seas = self.colonial_seas(tag);
            nodes.extend(self.trade_graph.nodes().iter().filter_map(|(id, node)| {
                node.members
                    .iter()
                    .any(|&province| {
                        self.is_active_land(province)
                            && self
                                .colonial_distance(tag, province, &seas)
                                .is_some_and(|d| d <= range)
                    })
                    .then_some(id.as_str())
            }));
        }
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
            let occupied = country.merchants.len() - usize::from(source.is_some());
            if occupied >= self.merchant_capacity(tag).unwrap() {
                return Err(TradeError::Capacity);
            }
            if !self.owns_trade_node_member(tag, definition)
                && !self.merchant_reach(tag).contains(node)
            {
                return Err(TradeError::NoPresence);
            }
        }
        self.quote_merchant_mission(tag, node, definition, assignment)
    }

    pub(crate) fn owns_trade_node_member(&self, tag: &str, definition: &crate::TradeNode) -> bool {
        definition.members.iter().any(|&id| {
            self.province(id)
                .is_some_and(|p| p.owner.as_deref() == Some(tag))
        })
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
            .saturating_sub(country.merchants.len());
        if available == 0 || candidates.is_empty() {
            return;
        }
        let reach = self.merchant_reach(tag);
        let mut accepted = BTreeMap::new();
        for (id, assignment) in candidates {
            if country.merchants.contains_key(&id) || accepted.contains_key(&id) {
                continue;
            }
            let Some(definition) = self.trade_graph.nodes().get(&id) else {
                continue;
            };
            if (reach.contains(id.as_str()) || self.owns_trade_node_member(tag, definition))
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
                && !*available.get_or_insert_with(|| {
                    country.merchants.len() < self.merchant_capacity(tag).unwrap()
                })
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
        // 非收集节点只有在能把贸易值传入收集节点时，才会改变该国收入。
        // 每国读取前一国已提交的订单，候选变动只作用于临时预测。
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

    /// 按上游到下游的顺序，返回现有及备选收集点所依赖的节点。
    fn trade_income_nodes<'a>(
        &'a self,
        tag: &str,
        extra_collectors: impl IntoIterator<Item = &'a str>,
    ) -> Vec<&'a str> {
        let collectors = self.countries[tag]
            .merchants
            .iter()
            .filter_map(|(id, assignment)| {
                matches!(assignment, MerchantAssignment::Collect).then_some(id.as_str())
            });
        upstream_trade_nodes(
            &self.trade_graph,
            collectors
                .chain(self.main_trade_node(tag))
                .chain(extra_collectors)
                .collect(),
        )
    }

    pub(crate) fn highest_trade_node(&self) -> Option<(String, String)> {
        let inputs = self.trade_inputs();
        let projection = self.project_trade::<true>(&inputs, None);
        let (node, _) = projection
            .nodes
            .iter()
            .max_by_key(|(_, f)| f.local + f.incoming)?;
        let (_, input) = inputs.iter().find(|(id, _)| *id == node.as_str())?;
        let effective = self.embargo_weights(&input.power);
        let leader = effective
            .iter()
            .max_by_key(|(_, v)| *v)
            .map_or("", |(t, _)| *t);
        Some((node.clone(), leader.into()))
    }
    pub fn trade_projection(&self) -> TradeProjection {
        self.project_trade::<true>(&self.trade_inputs(), None)
    }

    /// 按国家返回月贸易收入，不生成供界面展示的节点明细。
    pub(crate) fn trade_incomes(&self) -> BTreeMap<String, Money> {
        self.project_trade::<false>(&self.trade_inputs(), None)
            .income
    }

    pub(super) fn trade_income(&self, tag: &str) -> Money {
        let inputs = self.prepare_trade_inputs(&self.trade_income_nodes(tag, None));
        self.project_trade::<false>(&inputs, Some(tag))
            .income
            .remove(tag)
            .unwrap_or_default()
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

    pub(crate) fn trade_node_power(&self, node: &str) -> TradeNodePower {
        let (_, mut power) = self.trade_province_inputs::<false>(node, &mut BTreeMap::new(), None);
        self.add_trade_patrol_power(node, self.protecting_fleets(node), None, &mut power);
        self.apply_node_trade_power_factors_with(&mut power, |tag| {
            self.country_factor(tag, ModifierKey::GlobalTradePower) + self.policy_power(tag, node)
        });
        self.reduce_embargoes(&mut power);
        TradeNodePower::new(power)
    }
    fn trade_inputs(&self) -> Vec<(&str, TradeInput<'_>)> {
        let nodes: Vec<_> = self.trade_graph.order.iter().map(String::as_str).collect();
        self.prepare_trade_inputs(&nodes)
    }

    /// 同一只读时点按节点规模分批。产值与力量彼此独立，汇流仍按拓扑顺序执行。
    fn prepare_trade_inputs<'a>(&'a self, nodes: &[&'a str]) -> Vec<(&'a str, TradeInput<'a>)> {
        if nodes.is_empty() {
            return Vec::new();
        }
        self.prepare_trade_inputs_with_patrols(nodes, &self.trade_patrols_by_node())
    }

    fn prepare_trade_inputs_with_patrols<'a>(
        &'a self,
        nodes: &[&'a str],
        by_node: &TradePatrols,
    ) -> Vec<(&'a str, TradeInput<'a>)> {
        let input = |id: &'a str, modifiers: &mut TradeModifiers<'a>| {
            let fleets = self.trade_patrol_fleets(by_node, id);
            (id, self.trade_input(id, fleets, modifiers, None))
        };
        let cost = |id: &&str| self.trade_graph.nodes()[*id].members.len();
        // 外层并行决议可能正持有共享投影的 OnceLock。初始化时不能再窃取等待该锁的任务。
        if rayon::current_thread_index().is_none() && nodes.iter().map(cost).sum::<usize>() >= 256 {
            per_owner(nodes, 2, BatchSize::Ordinary, cost, |&id| {
                input(id, &mut TradeModifiers::default())
            })
        } else {
            let mut modifiers = TradeModifiers::default();
            nodes.iter().map(|&id| input(id, &mut modifiers)).collect()
        }
    }

    fn trade_patrols(&self) -> impl Iterator<Item = (&str, u32, &Fleet)> {
        self.fleets().iter().filter_map(|(&id, fleet)| {
            let FleetMission::ProtectTrade { node_id } = fleet.mission.as_ref()?;
            (!fleet.retreating).then_some((node_id.as_str(), id, fleet))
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

    fn trade_input<'a>(
        &'a self,
        id: &str,
        fleets: impl Iterator<Item = (u32, &'a Fleet)>,
        modifiers: &mut TradeModifiers<'a>,
        batch: Option<&ledger::Batch>,
    ) -> TradeInput<'a> {
        let (local, mut power) =
            self.trade_province_inputs::<true>(id, &mut modifiers.province_bases, batch);
        self.add_trade_patrol_power(id, fleets, None, &mut power);
        self.apply_node_trade_power_factors_with(&mut power, |tag| {
            self.policy_power(tag, id)
                + *modifiers
                    .global_power
                    .entry(tag)
                    .or_insert_with(|| match batch {
                        Some(batch) => batch.global_power(self, tag),
                        None => self.country_factor(tag, ModifierKey::GlobalTradePower),
                    })
        });
        TradeInput {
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
            if Some(fleet_id) != candidate.map(|(fleet_id, _)| fleet_id)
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
        Some(
            self.province_power_inputs(id, province, province.owner.as_deref()?, |key| {
                self.province_modifiers(id, province, key)
            }),
        )
    }

    fn province_power_inputs(
        &self,
        id: u32,
        province: &crate::Province,
        owner: &str,
        mut modifiers: impl FnMut(ModifierKey) -> ModifierAccumulator,
    ) -> ProvincePowerInputs {
        let flat = modifiers(ModifierKey::ProvinceTradePowerValue)
            .finish()
            .flat_total;
        let mut rate = modifiers(ModifierKey::ProvinceTradePowerModifier).finish();
        rate.permille_total -=
            i64::try_from((self.blockade_coverage(id) * Money::from(1000)).round()).unwrap();
        let autonomy_factor = self.autonomy_factor(id, self.autonomy_curve(id).trade_power);
        let before_mercantilism =
            rate.apply((Money::ONE + flat).max(Money::ZERO), Money::ZERO) * autonomy_factor;
        let mercantilism = Money::new(i64::from(self.countries[owner].mercantilism_milli) * 2, 5);
        let after_mercantilism = before_mercantilism * (Money::ONE + mercantilism);
        ProvincePowerInputs {
            flat,
            local_permille: rate.permille_total,
            stored_autonomy_milli: province.local_autonomy_milli,
            effective_autonomy_milli: self
                .province_effective_autonomy_milli(id)
                .unwrap_or_default(),
            autonomy_factor,
            before_mercantilism,
            after_mercantilism,
            weight: units(after_mercantilism) * 2,
        }
    }

    /// 计算贸易节点的本地货物价值与各国未折算的省份贸易权重。
    pub(crate) fn trade_node_province_inputs<'a>(
        &'a self,
        id: &str,
    ) -> (Money, BTreeMap<&'a str, i128>) {
        self.trade_province_inputs::<true>(id, &mut BTreeMap::new(), None)
    }

    fn trade_province_inputs<'a, const LOCAL: bool>(
        &'a self,
        id: &str,
        by_owner: &mut BTreeMap<(&'a str, ModifierKey), ModifierAccumulator>,
        batch: Option<&ledger::Batch>,
    ) -> (Money, BTreeMap<&'a str, i128>) {
        let mut local = Money::ZERO;
        let mut power = BTreeMap::<&'a str, i128>::new();
        let uncached;
        let regions = if let Some(batch) = batch {
            &batch.regions
        } else {
            uncached = super::trade_companies::RegionCache::new(self);
            &uncached
        };
        // 同一只读批次复用各国的共同修正，再为每省追加自己的修正条目。
        for &id in &self.trade_graph.nodes()[id].members {
            if !self.active_provinces.contains(&id) {
                continue;
            }
            let province = &self.provinces[&id];
            if province.kind != ProvinceKind::Land {
                continue;
            }
            let mut modifiers = |key| {
                let base = match province.owner.as_deref() {
                    None => ModifierAccumulator::new(key),
                    Some(owner) => {
                        let read = || {
                            let mut base = ModifierAccumulator::new(key);
                            self.collect_country_modifiers(owner, key, &mut base);
                            base
                        };
                        match batch {
                            Some(batch) => batch.base(self, owner, key, read),
                            None => by_owner.entry((owner, key)).or_insert_with(read),
                        }
                        .clone()
                    }
                };
                self.add_local_modifiers(
                    id,
                    province,
                    key,
                    base,
                    || self.intolerance_tax(id),
                    Some(regions),
                )
            };
            if LOCAL && let Some(output) = self.goods_with_modifiers(province, &mut modifiers) {
                local += output.node_value.max(Money::ZERO);
            }
            if let Some(owner) = province.owner.as_deref() {
                let weight = self
                    .trade_company_region(id)
                    .and_then(|region| regions.inputs(self, region))
                    .and_then(|input| input.power.get(&id).copied())
                    .unwrap_or_else(|| {
                        self.province_power_inputs(id, province, owner, modifiers)
                            .weight
                    });
                *power.entry(owner).or_default() += weight;
            }
        }
        (local, power)
    }

    fn colony_trade_transfer_permille(&self) -> i128 {
        i128::from(
            self.diplomacy_rules
                .colony_trade_transfer_permille
                .min(1_000),
        )
    }

    /// 先按 GlobalTradePower 折算各国有效贸易权重，再把殖民领的有效权重按配置比例转给宗主。
    pub(crate) fn apply_node_trade_power_factors<'a>(
        &'a self,
        node: &str,
        power: &mut BTreeMap<&'a str, i128>,
    ) {
        self.apply_node_trade_power_factors_with(power, |tag| {
            self.country_factor(tag, ModifierKey::GlobalTradePower) + self.policy_power(tag, node)
        });
        self.reduce_embargoes(power);
    }

    fn apply_node_trade_power_factors_with<'a>(
        &'a self,
        power: &mut BTreeMap<&'a str, i128>,
        mut factor: impl FnMut(&'a str) -> i64,
    ) {
        for (tag, value) in power.iter_mut() {
            *value = *value * i128::from(factor(tag)) / 1000;
        }
        let transfer_permille = self.colony_trade_transfer_permille();
        if transfer_permille > 0 {
            for (colony, tie) in &self.diplomacy.subjects {
                if tie.kind != crate::SubjectKind::Colony {
                    continue;
                }
                let Some(remaining) = power.get_mut(colony.as_str()) else {
                    continue;
                };
                let moved = *remaining * transfer_permille / 1_000;
                if moved <= 0 {
                    continue;
                }
                *remaining -= moved;
                *power.entry(tie.overlord.as_str()).or_default() += moved;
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
        for (actor, value) in incoming {
            *power.entry(actor).or_default() += value;
        }
        power.retain(|_, value| *value > 0);
    }

    fn trade_merchant_bonus(&self, tag: &str, node: &str) -> i128 {
        self.merchant_bonus_with(|| {
            self.country_factor(tag, ModifierKey::GlobalTradePower) + self.policy_power(tag, node)
        })
    }

    fn merchant_bonus_with(&self, factor: impl FnOnce() -> i64) -> i128 {
        let base = units(self.economy_rules.merchant_power) * 2;
        if base > 0 {
            base * i128::from(factor()) / 1_000
        } else {
            0
        }
    }

    fn trade_merchants<'a>(
        &'a self,
        mut includes: impl FnMut(&str) -> bool,
        mut bonus: impl FnMut(&str, &str) -> i128,
    ) -> MerchantPowers<'a> {
        let mut merchants = MerchantPowers::new();
        if self.economy_rules.merchant_power > Money::ZERO {
            for (tag, country) in self.countries.iter() {
                let mut nodes = country
                    .merchants
                    .keys()
                    .filter(|id| includes(id))
                    .peekable();
                if nodes.peek().is_none() {
                    continue;
                }
                for id in nodes {
                    let bonus = bonus(tag, id);
                    if bonus > 0 {
                        merchants.entry(id).or_default().insert(tag, bonus);
                    }
                }
            }
        }
        merchants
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
        for (&tag, &power) in power {
            let tag = self.steering_beneficiary(tag);
            if self.main_trade_node(tag) == Some(id) {
                collection.push((Some(tag), power));
                continue;
            }
            match assignment(tag) {
                Some(MerchantAssignment::Collect) => {
                    collection.push((Some(tag), power / 2));
                    transfer += power / 2;
                }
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
        inputs: &[(&str, TradeInput<'_>)],
        income_for: Option<&str>,
    ) -> TradeProjection {
        let mut result = TradeProjection::default();
        let mut incoming = vec![Money::ZERO; self.trade_graph.order.len()];
        let mut incomes = BTreeMap::<&str, Money>::new();
        let mut rates = BTreeMap::new();
        let subset = (inputs.len() != self.trade_graph.order.len())
            .then(|| inputs.iter().map(|(id, _)| *id).collect::<BTreeSet<_>>());
        let merchants = self.trade_merchants(
            |id| subset.as_ref().is_none_or(|ids| ids.contains(id)),
            |tag, id| self.trade_merchant_bonus(tag, id),
        );
        let efficiency = income_for.map(|tag| {
            self.country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
                .unwrap()
        });
        for &(id, ref input) in inputs {
            let received = incoming[self.trade_graph.position[id]];
            let mut flow = FLOWS.then(|| result.nodes.entry(id.to_owned()).or_default());
            let available = input.local + units(received);
            let updated = with_trade_merchants(&input.power, merchants.get(id));
            let effective = self.embargo_weights(updated.as_ref().unwrap_or(&input.power));
            let powers = effective.as_ref();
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
            let (shares, outgoing) = self
                .trade_weights(
                    id,
                    powers,
                    |tag| self.countries[tag].merchants.get(id),
                    |tag| self.steering_for(tag, id),
                )
                .distribute(available);
            for (tag, amount) in shares {
                if let Some(tag) = tag {
                    if let Some(flow) = &mut flow {
                        flow.collected.insert(tag.to_owned(), money(amount));
                    }
                    if amount != 0 && income_for.is_none_or(|country| tag == country) {
                        let assignment = self.countries[tag].merchants.get(id);
                        let collected =
                            self.trade_collection_base(tag, id, money(amount), assignment);
                        let income = match &efficiency {
                            Some(rate) => rate.apply(collected, Money::ZERO),
                            None => rates
                                .entry(tag)
                                .or_insert_with(|| {
                                    self.country_modifier_breakdown(
                                        tag,
                                        ModifierKey::TradeEfficiency,
                                    )
                                    .unwrap()
                                })
                                .apply(collected, Money::ZERO),
                        }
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

fn with_trade_merchants<'a>(
    power: &BTreeMap<&'a str, i128>,
    merchants: Option<&BTreeMap<&'a str, i128>>,
) -> Option<BTreeMap<&'a str, i128>> {
    let merchants = merchants?;
    let mut power = power.clone();
    for (&tag, &bonus) in merchants {
        *power.entry(tag).or_default() += bonus;
    }
    Some(power)
}

fn upstream_trade_nodes<'a>(graph: &'a TradeGraph, mut needed: BTreeSet<&'a str>) -> Vec<&'a str> {
    let mut ordered = Vec::new();
    for id in graph.order.iter().map(String::as_str).rev() {
        if needed.contains(id)
            || graph.nodes()[id]
                .outgoing
                .iter()
                .any(|edge| needed.contains(edge.as_str()))
        {
            needed.insert(id);
            ordered.push(id);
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
pub(super) mod test_fixtures {
    use super::test_fixtures as common;
    use crate as augustus_core;

    include!("../../tests/common/mod.rs");

    pub mod coast {
        use crate as augustus_core;
        include!("../../tests/common/coast.rs");
    }
}

#[cfg(test)]
mod tests {
    use super::test_fixtures::{coast, military_rules};
    use super::*;
    use crate::TradeNode;

    #[test]
    fn home_collects_with_a_merchant_but_rejects_steering() {
        let mut country = crate::Country::new("AAA");
        country.capital = Some(1);
        let mut province = crate::Province::new(ProvinceKind::Land);
        province.owner = Some("AAA".into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        let graph = TradeGraph::new(BTreeMap::from([
            (
                "home".into(),
                TradeNode {
                    members: [1].into(),
                    outgoing: ["next".into()].into(),
                },
            ),
            (
                "next".into(),
                TradeNode {
                    members: BTreeSet::new(),
                    outgoing: BTreeSet::new(),
                },
            ),
        ]))
        .unwrap();
        let mut world = World::new(
            [country],
            BTreeMap::from([(1, province)]),
            [1],
            [],
            military_rules(),
            [],
        )
        .unwrap()
        .with_trade_graph(graph);
        assert_eq!(
            world.set_merchant(
                "AAA",
                "home".into(),
                Some(MerchantAssignment::Steer {
                    target: "next".into(),
                })
            ),
            Err(TradeError::HomeNode)
        );
        world
            .set_merchant("AAA", "home".into(), Some(MerchantAssignment::Collect))
            .unwrap();
        assert_eq!(
            world.country("AAA").unwrap().merchants.get("home"),
            Some(&MerchantAssignment::Collect)
        );
        world.set_merchant("AAA", "home".into(), None).unwrap();
        assert_eq!(
            world.quote_merchant("AAA", "home", None),
            Err(TradeError::NoMerchant)
        );
    }

    fn merchant_world() -> World {
        let mut a = crate::Country::new("AAA");
        a.capital = Some(1);
        let mut b = crate::Country::new("BBB");
        b.capital = Some(7);
        let provinces: BTreeMap<_, _> = (1..=9)
            .map(|id| {
                let mut p = crate::Province::new(ProvinceKind::Land);
                p.owner = Some(if id <= 5 { "AAA" } else { "BBB" }.into());
                p.development.tax = Some(1);
                p.development.production = Some(id * 2);
                p.development.manpower = Some(1);
                (id, p)
            })
            .collect();
        let definitions: [(&str, &[u32], &[&str]); 6] = [
            ("home", &[1, 8], &[]),
            ("source", &[2, 6], &["branch_a", "branch_b"]),
            ("branch_a", &[3], &["home", "outside"]),
            ("branch_b", &[4, 9], &["home"]),
            ("remote", &[5], &[]),
            ("outside", &[7], &[]),
        ];
        let graph = TradeGraph::new(
            definitions
                .into_iter()
                .map(|(id, members, outgoing)| {
                    (
                        id.to_owned(),
                        TradeNode {
                            members: members.iter().copied().collect(),
                            outgoing: outgoing.iter().map(|edge| (*edge).to_owned()).collect(),
                        },
                    )
                })
                .collect(),
        )
        .unwrap();
        World::new([a, b], provinces, 1..=9, [], military_rules(), [])
            .unwrap()
            .with_trade_graph(graph)
            .with_economy_rules(crate::EconomyRules {
                base_merchants: 3,
                merchant_power: Money::new(1579, 3),
                home_merchant_income_bonus: Money::new(1, 1),
                ..Default::default()
            })
    }

    fn confluence() -> World {
        use crate::{BuildingDefinition, Country, ModifierValue, Province, ShipKind};
        let mut a = Country::new("AAA");
        a.capital = Some(6);
        a.mercantilism_milli = 12_500;
        let mut b = Country::new("BBB");
        b.capital = Some(3);
        b.mercantilism_milli = 0;
        let mut c = Country::new("CCC");
        c.capital = Some(1);
        c.mercantilism_milli = 0;
        c.dip_tech = Some(1);
        let mut provinces = BTreeMap::from([(4, Province::new(ProvinceKind::Sea))]);
        for (id, owner) in [
            (1, "CCC"),
            (2, "AAA"),
            (3, "BBB"),
            (5, "AAA"),
            (6, "AAA"),
            (7, "BBB"),
        ] {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(owner.into());
            p.controller = p.owner.clone();
            p.cores.insert(owner.into());
            p.development.tax = Some(1);
            p.development.production = Some(id);
            p.development.manpower = Some(1);
            p.local_autonomy_milli = if id == 2 { 80_000 } else { 0 };
            provinces.insert(id, p);
        }
        let market = BuildingDefinition {
            id: "market".into(),
            cost: Money::ZERO,
            months: 1,
            modifiers: [
                (
                    ModifierKey::ProvinceTradePowerValue,
                    ModifierValue::Flat(Money::new(123, 3)),
                ),
                (
                    ModifierKey::ProvinceTradePowerModifier,
                    ModifierValue::Permille(250),
                ),
                (
                    ModifierKey::GoodsProducedFlat,
                    ModifierValue::Flat(Money::ONE),
                ),
            ]
            .into(),
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level: 0,
            replaces: None,
            constructible: true,
        };
        let graph = TradeGraph::new(
            [
                (
                    "west".into(),
                    TradeNode {
                        members: [2, 3, 4].into(),
                        outgoing: ["home".into()].into(),
                    },
                ),
                (
                    "east".into(),
                    TradeNode {
                        members: [1, 5].into(),
                        outgoing: ["home".into()].into(),
                    },
                ),
                (
                    "home".into(),
                    TradeNode {
                        members: [6, 7].into(),
                        ..Default::default()
                    },
                ),
            ]
            .into(),
        )
        .unwrap();
        let world =
            World::new([a, b, c], provinces, 1..=7, [market], military_rules(), []).unwrap();
        let mut world = coast::maritime(world)
            .with_trade_graph(graph)
            .with_economy_rules(crate::EconomyRules {
                base_merchants: 2,
                merchant_power: Money::ONE,
                home_merchant_income_bonus: Money::new(1, 1),
                goods_produced_per_dev: Money::ONE,
                default_trade_good_price: Money::from(12),
                ..Default::default()
            });
        let date = coast::date();
        world.start_ship("CCC", 1, ShipKind::Light, date).unwrap();
        let next = date.checked_add_days(1).unwrap();
        world.advance_navy(next);
        let fleet = *world.fleets().keys().next().unwrap();
        world
            .set_protection("CCC", fleet, Some("west"), next)
            .unwrap();
        world.advance_navy(next.checked_add_days(30).unwrap());
        for id in ["home", "west"] {
            world
                .set_merchant("AAA", id.into(), Some(MerchantAssignment::Collect))
                .unwrap();
        }
        world
    }

    fn open_markets(world: &mut World, provinces: &[u32]) {
        let date = coast::date().checked_add_days(32).unwrap();
        for &id in provinces {
            world.start_construction("AAA", id, "market", date).unwrap();
        }
        world.complete_constructions(date.checked_add_days(60).unwrap(), None);
    }

    #[test]
    fn province_power_excludes_merchants_and_foreign_patrols() {
        let mut world = confluence();
        open_markets(&mut world, &[2]);
        let input = world.province_trade_power(2).unwrap();
        assert_eq!(input.flat, Money::new(123, 3));
        assert_eq!(input.local_permille, 250);
        assert_eq!(input.stored_autonomy_milli, 80_000);
        assert_eq!(input.before_mercantilism, Money::new(140375, 5));
        assert_eq!(input.after_mercantilism, Money::new(17546875, 7));
        assert_eq!(input.weight, 3508);
        assert_eq!(world.province_trade_power(5).unwrap().weight, 2500);
        assert!(world.province_trade_power(4).is_none());
        let (goods, power) = world.trade_node_province_inputs("west");
        assert_eq!(goods, Money::from(72));
        assert_eq!(power, [("AAA", 3508), ("BBB", 2000)].into());
        assert_eq!(world.node_power(2, "AAA"), Some((368, false)));
        let projection = world.trade_projection();
        let west = &projection.nodes["west"];
        assert_eq!(west.powers["AAA"], Money::new(2754, 3));
        assert_eq!(west.powers["CCC"], Money::TWO);
        assert_eq!(west.local, Money::from(6));
        assert_eq!(west.collected["AAA"], Money::new(1436, 3));
        assert_eq!(projection.nodes["home"].incoming, Money::new(6856, 3));
        let budget = world
            .forecast_country_monthly_budget("AAA", coast::date())
            .unwrap();
        assert_eq!(budget.trade, Money::new(16556, 3));
        assert_eq!(budget.trade, projection.income["AAA"]);
        assert_eq!(TradeLedger::default().income(&world, "AAA"), budget.trade);
    }

    #[test]
    fn simultaneous_markets_and_merchant_orders_match_each_countrys_income() {
        use MerchantAssignment::Collect;
        use forecast::NodeChange;
        let world = confluence();
        let original = world.trade_projection();
        let mut ledger = TradeLedger::default();
        for (build, move_merchant) in [(true, true), (false, true), (true, false), (true, true)] {
            let mut committed = world.clone();
            if !move_merchant {
                open_markets(&mut committed, &[2, 5, 6]);
            } else if build {
                open_markets(&mut committed, &[2, 5]);
            }
            let market = || NodeChange {
                local: 1000,
                power: [("AAA", 1008)].into(),
                ..Default::default()
            };
            let mut west = build.then(market).unwrap_or_default();
            let mut east = build.then(market).unwrap_or_default();
            if move_merchant {
                committed
                    .reassign_merchant("AAA", "west", "east".into(), Collect)
                    .unwrap();
                west.assignments.insert("AAA", None);
                east.assignments.insert("AAA", Some(&Collect));
            }
            let mut changes = BTreeMap::from([("west", west), ("east", east)]);
            if !move_merchant {
                // 汇合点同时有本地变化，且成为另一国的新收集点。
                committed
                    .set_merchant("BBB", "home".into(), Some(Collect))
                    .unwrap();
                committed.set_merchant("AAA", "home".into(), None).unwrap();
                changes.insert(
                    "home",
                    NodeChange {
                        assignments: [("AAA", None), ("BBB", Some(&Collect))].into(),
                        ..market()
                    },
                );
            }
            let full = committed.trade_projection();
            for source in ["west", "east"] {
                assert_ne!(full.nodes[source].outgoing, original.nodes[source].outgoing);
            }
            for tag in ["AAA", "BBB", "CCC"] {
                assert_eq!(
                    ledger.quote_income(&world, tag, &changes),
                    full.income[tag],
                    "{tag}"
                );
                assert_eq!(ledger.income(&world, tag), original.income[tag]);
            }
        }
    }

    #[test]
    fn regional_commits_refresh_dependents_and_preserve_the_other_branch() {
        let mut world = confluence();
        let mut ledger = TradeLedger::default();
        let original = world.trade_projection();
        for tag in ["AAA", "BBB", "CCC"] {
            assert_eq!(ledger.income(&world, tag), original.income[tag]);
        }
        let previous = world.change_log().revision;
        open_markets(&mut world, &[5]);
        ledger.local_committed(&world, previous, &[], &[5], &[]);
        let updated = world.trade_projection();
        assert_eq!(original.nodes["west"], updated.nodes["west"]);
        assert_ne!(
            original.nodes["home"].incoming,
            updated.nodes["home"].incoming
        );
        for tag in ["AAA", "BBB", "CCC"] {
            assert_eq!(ledger.income(&world, tag), updated.income[tag], "{tag}");
        }
        let previous = world.change_log().revision;
        world.set_merchant("AAA", "west".into(), None).unwrap();
        open_markets(&mut world, &[6]);
        ledger.local_committed(&world, previous, &["home"], &[], &[("AAA", "west")]);
        let final_income = world.trade_projection().income;
        assert_ne!(updated.income["AAA"], final_income["AAA"]);
        assert_eq!(ledger.income(&world, "AAA"), final_income["AAA"]);

        // 漏登记的上一步写入不能被本次局部更新掩盖。
        world.set_merchant("AAA", "home".into(), None).unwrap();
        let previous = world.change_log().revision;
        open_markets(&mut world, &[2]);
        ledger.local_committed(&world, previous, &[], &[2], &[]);
        let rebuilt = world.trade_projection().income;
        assert_ne!(rebuilt["AAA"], final_income["AAA"]);
        assert_eq!(ledger.income(&world, "AAA"), rebuilt["AAA"]);
    }

    #[test]
    fn full_merchant_roster_offers_atomic_reassignment() {
        use crate::query::{LedgerPolicy, QueryRequest, QueryResponse};
        use crate::sync::SeatSyncTarget;
        use crate::{Command, CommandError, CommandOutcome, GameDate};
        use MerchantAssignment::{Collect, Steer};

        let mut world = merchant_world();
        let date = GameDate::new(1444, 11, 11).unwrap();
        let old_mission = Steer {
            target: "branch_a".into(),
        };
        world.seed_opening_merchants(
            "AAA",
            vec![
                ("source".into(), old_mission.clone()),
                ("home".into(), Collect),
                ("branch_b".into(), Collect),
            ],
        );
        assert_eq!(world.merchant_capacity("AAA"), Some(3));
        let destination = "branch_a";
        let new_mission = Steer {
            target: "home".into(),
        };
        let check_forecast = |world: &World| {
            let (budget, amounts) = world.forecast_with_merchants("AAA", date).unwrap();
            assert_eq!(
                Some(budget),
                world.forecast_country_monthly_budget("AAA", date)
            );
            let QueryResponse::TradeOverview(overview) = world.execute_query(
                &SeatSyncTarget::Country("AAA".into()),
                &[1; 10],
                LedgerPolicy::Standard,
                date,
                &QueryRequest::TradeOverview,
            ) else {
                panic!("expected trade overview");
            };
            let full: BTreeMap<_, _> = overview
                .into_iter()
                .filter_map(|row| {
                    let amount = match row.mission? {
                        Collect => row.collection,
                        Steer { .. } => row.transferred,
                    };
                    Some((row.summary.id, amount))
                })
                .collect();
            assert_eq!(amounts, full);
        };
        let QueryResponse::TradeOverview(rows) = world.execute_query(
            &SeatSyncTarget::Country("AAA".into()),
            &[1; 10],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::TradeOverview,
        ) else {
            panic!("expected a trade overview");
        };
        let row = rows
            .iter()
            .find(|row| row.summary.id == destination)
            .unwrap();
        assert!(row.assignments.contains(&new_mission));
        let outside = rows.iter().find(|row| row.summary.id == "outside").unwrap();
        assert!(outside.assignments.is_empty());

        assert_eq!(
            world.execute(
                Command::SetMerchant {
                    country: "AAA".into(),
                    node: destination.into(),
                    assignment: Some(new_mission.clone()),
                },
                date,
            ),
            Err(CommandError::Trade(TradeError::Capacity)),
        );
        let order = |source: &str, node: &str, assignment| Command::ReassignMerchant {
            country: "AAA".into(),
            source: source.into(),
            node: node.into(),
            assignment,
        };
        let before = world.country("AAA").unwrap().merchants.clone();
        assert_eq!(before.get("source"), Some(&old_mission));
        for (source, node, assignment, error) in [
            ("outside", destination, Collect, TradeError::NoMerchant),
            (
                "source",
                "branch_b",
                Collect,
                TradeError::MerchantAlreadyAssigned,
            ),
            ("source", "outside", Collect, TradeError::NoPresence),
            (
                "source",
                destination,
                Steer {
                    target: "remote".into(),
                },
                TradeError::InvalidEdge,
            ),
        ] {
            assert_eq!(
                world.execute(order(source, node, assignment), date),
                Err(CommandError::Trade(error)),
            );
            assert_eq!(world.country("AAA").unwrap().merchants, before);
        }
        check_forecast(&world);

        assert_eq!(
            world.execute(order("source", destination, new_mission.clone()), date),
            Ok(CommandOutcome::Applied),
        );
        check_forecast(&world);
        assert_eq!(
            world.country("AAA").unwrap().merchants,
            BTreeMap::from([
                (destination.into(), new_mission),
                ("home".into(), Collect),
                ("branch_b".into(), Collect),
            ]),
        );
    }

    #[test]
    fn trade_income_follows_another_countrys_privilege_merchant_and_land_changes() {
        use crate::script::TriggerExpr;
        use crate::{Command, EstateDef, EstatePrivilegeDef, EstateRules, GameDate, ModifierValue};
        let mut privilege = EstatePrivilegeDef {
            id: "charter".into(),
            estate_id: "guild".into(),
            is_valid: TriggerExpr::Always(true),
            can_select: TriggerExpr::Always(true),
            ..Default::default()
        };
        privilege
            .benefits
            .modifiers
            .push((ModifierKey::GlobalTradePower, ModifierValue::Permille(1000)));
        let rules = EstateRules {
            definitions: vec![EstateDef {
                id: "guild".into(),
                trigger: TriggerExpr::Always(true),
                privileges: vec![privilege.id.clone()],
                ..Default::default()
            }],
            privileges: [(privilege.id.clone(), privilege)].into(),
            max_concurrent_privileges: 1,
            ..Default::default()
        };
        let mut world = merchant_world().with_estates(rules, Default::default());
        let date = GameDate::new(1444, 11, 11).unwrap();
        let mut ledger = TradeLedger::default();
        let read = |ledger: &TradeLedger, world: &World| {
            let amount = ledger.income(world, "AAA");
            assert_eq!(amount, world.trade_projection().income["AAA"]);
            amount
        };
        let original = read(&ledger, &world);
        let earlier = world.take_change_log();
        world
            .execute(
                Command::GrantEstatePrivilege {
                    country: "BBB".into(),
                    estate_id: "guild".into(),
                    privilege_id: "charter".into(),
                },
                date,
            )
            .unwrap();
        ledger.transaction_committed(&world, earlier.revision, "BBB", &[]);
        world.commit_change_log(earlier);
        let granted = read(&ledger, &world);
        assert!(granted < original);
        let previous = world.change_log().revision;
        world
            .set_merchant("BBB", "home".into(), Some(MerchantAssignment::Collect))
            .unwrap();
        ledger.merchant_committed(&world, previous, "BBB", "home");
        let competing = read(&ledger, &world);
        assert!(competing < granted);
        world.transfer_debug_province(8, "AAA", true, date, None);
        ledger.sync(&world);
        assert!(read(&ledger, &world) > competing);
    }

    #[test]
    fn diet_flag_updates_another_countrys_conditional_trade_income() {
        check_diet_income(false);
        check_diet_income(true);
    }

    fn check_diet_income(meritocracy_bonus: bool) {
        use crate::script::{EffectStmt, ScopeRef, ScriptCatalog, TriggerExpr};
        use crate::{
            CelestialClause, CelestialDeclaration, CelestialModifier, CelestialScope, Command,
            CrownLandInteractionDef, EstateDef, EstateRules, GameDate, GovernmentDef,
            GovernmentPublic, ModifierValue,
        };

        let mut world = merchant_world();
        world.countries.get_mut("BBB").unwrap().government = Some(GovernmentPublic {
            kind: "court".into(),
            base_rank: 1,
            slots: vec![],
            legacy: None,
        });
        let mut rules = world.economy_rules().clone();
        let mut catalog = ScriptCatalog::default();
        catalog.celestial_rules.enabled = true;
        let key = ModifierKey::GoodsProducedModifier;
        let bonus = ModifierValue::Permille(1000);
        if meritocracy_bonus {
            catalog
                .celestial_rules
                .static_modifiers
                .push(CelestialDeclaration {
                    id: "low_meritocracy".into(),
                    cost: None,
                    duration_days: None,
                    clauses: vec![CelestialClause::Modifier {
                        scope: CelestialScope::Country,
                        value: CelestialModifier::Mapped(key, bonus),
                    }],
                    gaps: vec![],
                    ai_gaps: vec![],
                });
        } else {
            rules.legitimacy_modifiers.insert(key, bonus);
        }
        let allow = TriggerExpr::Scope(
            ScopeRef::CountryTag("AAA".into()),
            Box::new(TriggerExpr::HasCountryFlag("switched".into())),
        );
        let reform = serde_json::from_value(serde_json::json!({
            "id":"court", "conditionals":[{"allow": allow, "gate":"runtime", "flags":{"has_meritocracy":true}}]
        })).unwrap();
        catalog
            .government_rules
            .reforms
            .insert("court".into(), reform);
        catalog.government_rules.governments.insert(
            "court".into(),
            GovernmentDef {
                id: "court".into(),
                basic_reform: Some("court".into()),
                ..Default::default()
            },
        );
        let mut estates = EstateRules::default();
        estates.definitions.push(EstateDef {
            id: "guild".into(),
            trigger: TriggerExpr::Always(true),
            ..Default::default()
        });
        estates
            .crown_land
            .interactions
            .push(CrownLandInteractionDef {
                id: "summon_the_diet".into(),
                cooldown_months: 1,
                trigger: TriggerExpr::Always(true),
                effect: vec![EffectStmt::SetCountryFlag("switched".into())],
                ai_will_do: Default::default(),
            });
        let mut world = world
            .with_economy_rules(rules)
            .with_script_catalog(catalog)
            .with_estates(estates, Default::default());
        let mut ledger = TradeLedger::default();
        assert!(!world.uses_meritocracy("BBB"));
        let before = ledger.income(&world, "BBB");
        world
            .execute_in_batch(
                Command::TriggerCrownLandInteraction {
                    country: "AAA".into(),
                    interaction_id: "summon_the_diet".into(),
                },
                GameDate::new(1444, 11, 11).unwrap(),
                None,
                Some(&[]),
                Some(&mut ledger),
            )
            .unwrap();
        assert!(world.uses_meritocracy("BBB"));
        let after = ledger.income(&world, "BBB");
        assert_eq!(after, world.trade_income("BBB"));
        if meritocracy_bonus {
            assert!(after > before);
        } else {
            assert!(after < before);
        }
    }

    #[test]
    fn merchant_candidates_match_executed_orders_and_keep_sort_order() {
        use MerchantAssignment::{Collect, Steer};
        let mut world = merchant_world();
        let steer = |target: &str| Steer {
            target: target.into(),
        };
        for (tag, node, assignment) in [
            ("AAA", "home", Collect),
            ("AAA", "source", Collect),
            ("BBB", "source", steer("branch_b")),
            ("BBB", "branch_b", Collect),
        ] {
            world
                .set_merchant(tag, node.into(), Some(assignment))
                .unwrap();
        }
        let income = |w: &World| w.trade_projection().income["AAA"];
        let mut best_income = income(&world);
        let mut best = None;
        let nodes = world.trade_income_nodes("AAA", ["branch_a", "branch_b", "remote"]);
        let mut batch = TradeLedger::default();
        let forecast = batch.forecast(&world, "AAA", &nodes);
        assert!(best_income > Money::ZERO);
        assert_eq!(forecast.income(), best_income);
        for (node, assignment) in [
            ("branch_a", Some(Collect)),
            ("branch_a", Some(steer("home"))),
            ("branch_a", Some(steer("outside"))),
            ("branch_b", Some(Collect)),
            ("branch_b", Some(steer("home"))),
            ("home", None),
            ("remote", Some(Collect)),
            ("source", None),
            ("source", Some(steer("branch_a"))),
            ("source", Some(steer("branch_b"))),
        ] {
            let mut committed = world.clone();
            committed
                .set_merchant("AAA", node.into(), assignment.clone())
                .unwrap();
            let committed_income = income(&committed);
            assert_eq!(
                forecast.merchant_income(node, assignment.as_ref()),
                committed_income,
                "{node}: {assignment:?}"
            );
            if committed_income > best_income {
                best_income = committed_income;
                best = Some((node.to_owned(), assignment));
            }
        }
        assert!(best.is_some());
        assert_eq!(world.best_merchant_order("AAA", &mut batch), best);
        assert_eq!(world.best_merchant_order("AAA", &mut batch), best);

        world
            .set_merchant("BBB", "source".into(), Some(steer("branch_a")))
            .unwrap();
        assert_eq!(
            world.best_merchant_order("AAA", &mut batch),
            world.best_merchant_order("AAA", &mut TradeLedger::default())
        );
    }

    #[test]
    fn opening_merchants_fill_only_legal_vacancies_in_candidate_order() {
        use MerchantAssignment::{Collect, Steer};
        let mut world = merchant_world();
        let steer = Steer {
            target: "branch_a".into(),
        };
        world
            .set_merchant("AAA", "source".into(), Some(steer.clone()))
            .unwrap();
        world.seed_opening_merchants(
            "AAA",
            vec![
                ("outside".into(), Collect),
                ("home".into(), steer.clone()),
                ("source".into(), Collect),
                ("remote".into(), Collect),
                ("remote".into(), Collect),
                ("branch_b".into(), Collect),
                ("branch_a".into(), Collect),
            ],
        );
        assert_eq!(
            world.country("AAA").unwrap().merchants,
            BTreeMap::from([
                ("source".into(), steer),
                ("remote".into(), Collect),
                ("branch_b".into(), Collect),
            ])
        );
    }

    #[test]
    fn income_nodes_follow_every_upstream_edge_but_skip_unrelated_branches() {
        let graph = TradeGraph::new(
            [
                ("source", &["crossing", "outside"][..]),
                ("crossing", &["home", "outside"]),
                ("home", &["outside"]),
                ("outside", &[]),
                ("other_source", &["other_market"]),
                ("other_market", &[]),
            ]
            .into_iter()
            .map(|(id, outgoing)| {
                (
                    id.to_owned(),
                    TradeNode {
                        members: BTreeSet::new(),
                        outgoing: outgoing.iter().map(|edge| (*edge).to_owned()).collect(),
                    },
                )
            })
            .collect(),
        )
        .unwrap();
        assert_eq!(
            upstream_trade_nodes(&graph, ["home"].into()),
            ["source", "crossing", "home"]
        );
        assert_eq!(
            upstream_trade_nodes(&graph, ["home", "other_market"].into()),
            ["other_source", "other_market", "source", "crossing", "home"]
        );
    }
}
