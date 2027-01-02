// SPDX-License-Identifier: GPL-3.0-only

use super::{TradeForecast, TradeModifiers, TradePatrols, TradeWeights, World, money, units};
use crate::{DirtyDomains as D, ModifierAccumulator, ModifierKey, Money, script::EffectStmt};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

/// 只属于一次内政批次。各线程借用同一个只读世界，提交方独占账本更新权。
/// 试算世界不持有账本，失败的订单和脚本事务不会留下缓存。
#[derive(Default)]
pub(crate) struct TradeLedger {
    pub(super) review: Option<super::policies::PolicyReview>,
    data: OnceLock<Batch>,
}

pub(super) struct Batch {
    revision: u64,
    pub(super) patrols: TradePatrols,
    nodes: Vec<Node>,
    accounts: Vec<Account>,
    subject_inputs: BTreeSet<usize>,
    pub(super) regions: crate::world::trade_companies::RegionCache,
}

/// 同国在多个节点的共同输入。省份、舰队和商人仍各自在所在节点结算。
#[derive(Default)]
struct Account {
    goods_flat: OnceLock<ModifierAccumulator>,
    goods_rate: OnceLock<ModifierAccumulator>,
    tolerance: [OnceLock<ModifierAccumulator>; 5],
    power_flat: OnceLock<ModifierAccumulator>,
    power_rate: OnceLock<ModifierAccumulator>,
    autonomy_floor: OnceLock<ModifierAccumulator>,
    global: OnceLock<i64>,
    steering: OnceLock<i64>,
    goods_value: OnceLock<ModifierAccumulator>,
    scripted: OnceLock<bool>,
}

#[derive(Default)]
struct Node {
    merchants: Vec<usize>,
    source: OnceLock<Source>,
    price: OnceLock<Price>,
    flow: OnceLock<Flow>,
}

/// 只读取省权的下游节点可在首次参与现金结算时补算货值。
struct Source {
    local: OnceLock<Money>,
    power: Vec<(usize, i128)>,
    dynamic: bool,
}

/// 行号均来自同一份按标签排序的国家表。换国家、换内容或换日时整批丢弃。
pub(super) struct Price {
    pub(super) participants: Vec<usize>,
    pub(super) dynamic: bool,
    pub(super) local: i128,
    pub(super) power: Vec<(usize, i128)>,
    pub(super) bonuses: Vec<(usize, i128)>,
    pub(super) effective: Vec<(usize, i128)>,
    pub(super) weights: TradeWeights<usize>,
}

pub(super) struct Flow {
    pub(super) available: i128,
    pub(super) spoils: Vec<(usize, i128)>,
    pub(super) shares: Vec<(Option<usize>, i128)>,
    pub(super) outgoing: Vec<(usize, i128)>,
}

impl Batch {
    pub(super) fn new(world: &World) -> Self {
        let graph = world.trade_graph();
        let mut nodes: Vec<Node> = graph.order.iter().map(|_| Node::default()).collect();
        for (i, country) in world.countries.values().enumerate() {
            for id in country.merchants.keys() {
                if let Some(&node) = graph.position.get(id) {
                    nodes[node].merchants.push(i);
                }
            }
        }
        Self {
            revision: world.change_log.revision,
            regions: crate::world::trade_companies::RegionCache::new(world),
            patrols: world.trade_patrols_by_node(),
            subject_inputs: world.conditional_subject_traders(),
            nodes,
            accounts: (0..world.countries.keys().len())
                .map(|_| Account::default())
                .collect(),
        }
    }

    fn account(&self, world: &World, tag: &str) -> &Account {
        &self.accounts[world.countries.offset(tag).expect("trade participant")]
    }

    /// 只缓存省份计算的国家部分，给每个省追加建筑、历史修正后再按来源顺序合计。
    pub(super) fn base(
        &self,
        world: &World,
        tag: &str,
        key: ModifierKey,
        read: impl FnOnce() -> ModifierAccumulator,
    ) -> &ModifierAccumulator {
        let account = self.account(world, tag);
        match key {
            ModifierKey::TradeValueModifier => &account.goods_value,
            ModifierKey::GoodsProducedFlat => &account.goods_flat,
            ModifierKey::GoodsProducedModifier => &account.goods_rate,
            ModifierKey::ToleranceOwn => &account.tolerance[0],
            ModifierKey::ToleranceHeretic => &account.tolerance[1],
            ModifierKey::ToleranceHeathen => &account.tolerance[2],
            ModifierKey::ToleranceOfHereticsCapacity => &account.tolerance[3],
            ModifierKey::ToleranceOfHeathensCapacity => &account.tolerance[4],
            ModifierKey::ProvinceTradePowerValue => &account.power_flat,
            ModifierKey::ProvinceTradePowerModifier => &account.power_rate,
            ModifierKey::MinLocalAutonomy => &account.autonomy_floor,
            _ => unreachable!("not a trade province input"),
        }
        .get_or_init(read)
    }

    pub(super) fn global_power(&self, world: &World, tag: &str) -> i64 {
        *self
            .account(world, tag)
            .global
            .get_or_init(|| world.country_rate(tag, ModifierKey::GlobalTradePower))
    }

    pub(super) fn steering(&self, world: &World, tag: &str) -> i64 {
        *self
            .account(world, tag)
            .steering
            .get_or_init(|| world.country_rate(tag, ModifierKey::TradeSteering))
    }

    /// 尚未进入并行评估时，把独立节点分给常驻工作线程。汇流仍按上游顺序执行。
    fn prepare(&self, world: &World, nodes: &[&str]) {
        if nodes.len() < 2 || rayon::current_thread_index().is_some() {
            return;
        }
        let graph = world.trade_graph();
        let missing = nodes
            .iter()
            .map(|id| graph.position[*id])
            .filter(|&i| self.nodes[i].price.get().is_none());
        let cost = |i: &usize| graph.nodes()[&graph.order[*i]].members.len();
        if missing.clone().map(|i| cost(&i)).sum::<usize>() >= 256 {
            let work: Vec<_> = missing.collect();
            super::per_owner(&work, 2, super::BatchSize::Ordinary, cost, |&i| {
                self.price(world, i);
            });
        }
    }

    pub(super) fn weights<'a>(
        &self,
        world: &'a World,
        id: &str,
        powers: &BTreeMap<&'a str, i128>,
        assignment: impl Fn(&'a str) -> Option<&'a crate::MerchantAssignment>,
    ) -> TradeWeights<usize> {
        let weights = world.trade_weights(id, powers, assignment, |tag| {
            (1_000 + self.steering(world, tag) + world.investment_steering(tag, id)).max(0)
        });
        let offset = |tag: &str| world.countries.offset(tag).expect("trade participant");
        let raiders = world
            .trade_patrol_fleets(&self.patrols, id)
            .filter_map(|(i, f)| world.active_privateer(i, f, id).then_some(f));
        TradeWeights {
            total_power: weights.total_power,
            pirates: world
                .privateer_weights(powers, raiders)
                .into_iter()
                .map(|(t, p)| (offset(t), p))
                .collect(),
            collection: weights
                .collection
                .into_iter()
                .map(|(t, w)| (t.map(offset), w))
                .collect(),
            steering: weights
                .steering
                .into_iter()
                .map(|(t, w)| (world.trade_graph().position[t], w))
                .collect(),
        }
    }

    fn scripted(&self, world: &World, actor: usize) -> bool {
        *self.accounts[actor].scripted.get_or_init(|| {
            self.subject_inputs.contains(&actor)
                || world.has_scripted_trade_inputs(world.countries.at(actor).tag())
        })
    }

    fn source(&self, world: &World, id: &str, local: bool) -> &Source {
        self.nodes[world.trade_graph().position[id]]
            .source
            .get_or_init(|| {
                let mut bases = BTreeMap::new();
                let (value, power) = if local {
                    world.trade_province_inputs::<true, true>(
                        id,
                        &mut bases,
                        Some(self),
                        &self.regions,
                    )
                } else {
                    world.trade_province_inputs::<false, true>(
                        id,
                        &mut bases,
                        Some(self),
                        &self.regions,
                    )
                };
                let power: Vec<_> = power
                    .into_iter()
                    .map(|(tag, p)| (world.countries.offset(tag).expect("province owner"), p))
                    .collect();
                Source {
                    local: if local {
                        OnceLock::from(value)
                    } else {
                        OnceLock::new()
                    },
                    // Member output depends on all competitors, patrols and one-hop propagation.
                    dynamic: power.iter().any(|&(actor, _)| {
                        self.scripted(world, actor)
                            || (world.economy_rules.league_goods_permille != 0
                                && world
                                    .diplomacy
                                    .trade_league_leaders
                                    .contains_key(world.countries.at(actor).tag()))
                    }),
                    power,
                }
            })
    }

    fn provincial_input<'a>(&self, world: &'a World, id: &str) -> (Money, BTreeMap<&'a str, i128>) {
        let source = self.source(world, id, true);
        let local = *source.local.get_or_init(|| {
            world
                .trade_province_inputs::<true, false>(
                    id,
                    &mut BTreeMap::new(),
                    Some(self),
                    &self.regions,
                )
                .0
        });
        (local, self.provincial_power(world, id))
    }

    fn provincial_power<'a>(&self, world: &'a World, id: &str) -> BTreeMap<&'a str, i128> {
        let source = self.source(world, id, false);
        let by_tag = |&(actor, weight): &(usize, i128)| (world.countries.at(actor).tag(), weight);
        let mut power = source.power.iter().map(by_tag).collect();
        for target in world.propagation_sources(id) {
            let downstream = self.source(world, target, false);
            world.add_propagated_power(&mut power, downstream.power.iter().map(by_tag));
        }
        power
    }

    pub(super) fn patrol_power<'a>(
        &self,
        world: &'a World,
        id: &str,
        fleet: u32,
        add: bool,
    ) -> BTreeMap<&'a str, i128> {
        let (_, mut power) = self.provincial_input(world, id);
        world.add_trade_patrol_power(
            id,
            world
                .trade_patrol_fleets(&self.patrols, id)
                .filter(|&(other, _)| other != fleet),
            add.then(|| (fleet, &world.fleets()[&fleet])),
            &mut power,
        );
        world.apply_node_trade_power_factors_with(id, &mut power, |tag| {
            self.global_power(world, tag)
        });
        power
    }

    pub(super) fn price(&self, world: &World, i: usize) -> &Price {
        let node = &self.nodes[i];
        node.price.get_or_init(|| {
            let graph = world.trade_graph();
            let id = &graph.order[i];
            let offset = |tag: &str| world.countries.offset(tag).expect("registered country");
            let mut modifiers = TradeModifiers::default();
            let input = world.trade_input(
                id,
                world.trade_patrol_fleets(&self.patrols, id),
                &mut modifiers,
                Some(self),
                self.provincial_input(world, id),
            );
            let mut participants: Vec<_> =
                modifiers.global_power.keys().map(|t| offset(t)).collect();
            participants.extend_from_slice(&node.merchants);
            // 忽略零权重之前的参与国也要登记，修正变化可使其重新获得贸易力量。
            let mut merchants = BTreeMap::new();
            for &actor in &node.merchants {
                let tag = world.countries.at(actor).tag();
                let bonus = world.merchant_bonus_with(tag, id, || self.global_power(world, tag));
                if bonus > 0 {
                    merchants.insert(tag, bonus);
                }
            }
            let powers = world.with_trade_merchants(id, input.power.clone(), Some(&merchants));
            participants.extend(powers.keys().map(|t| offset(t)));
            participants.extend(
                world
                    .trade_patrol_fleets(&self.patrols, id)
                    .map(|(_, f)| offset(&f.country)),
            );
            participants.sort_unstable();
            participants.dedup();
            let dynamic = participants
                .iter()
                .any(|&actor| self.scripted(world, actor));
            let weights = self.weights(world, id, &powers, |tag| {
                world.countries[tag].merchants.get(id)
            });
            Price {
                participants,
                dynamic,
                local: input.local,
                power: input
                    .power
                    .into_iter()
                    .map(|(t, p)| (offset(t), p))
                    .collect(),
                bonuses: merchants.into_iter().map(|(t, p)| (offset(t), p)).collect(),
                effective: powers.into_iter().map(|(t, p)| (offset(t), p)).collect(),
                weights,
            }
        })
    }

    /// 按上游到下游的顺序结算。上游已经就绪，初始化当前节点时不等待其他节点。
    pub(super) fn settle(&self, world: &World, i: usize) -> &Flow {
        self.nodes[i].flow.get_or_init(|| {
            let price = self.price(world, i);
            let mut available = price.local;
            for &upstream in &world.trade_graph().incoming[i] {
                let flow = self.nodes[upstream].flow.get().expect("upstream settled");
                if let Some((_, n)) = flow.outgoing.iter().find(|&&(target, _)| target == i) {
                    available += *n;
                }
            }
            let super::Distribution {
                shares,
                outgoing,
                spoils,
            } = price.weights.clone().distribute(available);
            Flow {
                spoils,
                available,
                shares,
                outgoing,
            }
        })
    }

    fn clear_price(&mut self, i: usize) {
        let node = &mut self.nodes[i];
        if let Some(old) = node.price.take()
            && old.dynamic
        {
            // 动态条件能跨国取值；同一节点其余未检查的参与国也一并重读。
            for tag in old.participants {
                self.accounts[tag] = Account::default();
            }
        }
        node.flow.take();
    }

    fn update_merchant(&mut self, world: &World, tag: &str, id: &str) {
        let actor = world.countries.offset(tag).expect("merchant country");
        let i = world.trade_graph().position[id];
        let merchants = &mut self.nodes[i].merchants;
        match (
            merchants.binary_search(&actor),
            world.countries.at(actor).merchants.contains_key(id),
        ) {
            (Ok(pos), false) => {
                merchants.remove(pos);
            }
            (Err(pos), true) => merchants.insert(pos, actor),
            _ => {}
        }
        self.accounts[actor] = Account::default();
        self.clear_price(i);
        if let Some(home) = world.main_trade_node(tag)
            && home != id
            && world.economy_rules.trade_power_home_bonus != Money::ZERO
        {
            self.clear_price(world.trade_graph().position[home]);
        }
    }

    /// 报价与提交共享省权变化范围，包括只读过省权、尚未结算的节点。
    pub(super) fn affected_sources<'a>(
        &self,
        world: &'a World,
        country: Option<usize>,
        regions: &mut BTreeSet<&'a str>,
    ) -> BTreeSet<usize> {
        let graph = world.trade_graph();
        let mut affected = BTreeSet::new();
        // 公司分母还可能读取本批未单独报价的其他节点省份。
        for actor in country
            .into_iter()
            .chain(self.subject_inputs.iter().copied())
        {
            regions.extend(
                world
                    .companies
                    .regions_by_country
                    .get(world.countries.at(actor).tag())
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .filter(|&region| world.companies.members.contains_key(region)),
            );
        }
        for (i, node) in self.nodes.iter().enumerate() {
            let Some(source) = node.source.get() else {
                continue;
            };
            if source.dynamic
                || country.is_some_and(|actor| {
                    source
                        .power
                        .binary_search_by_key(&actor, |&(owner, _)| owner)
                        .is_ok()
                })
            {
                affected.insert(i);
            }
            if !world.companies.members.is_empty()
                && (source.dynamic || node.price.get().is_some_and(|price| price.dynamic))
            {
                regions.extend(
                    graph.nodes()[&graph.order[i]]
                        .members
                        .iter()
                        .filter_map(|&id| world.trade_company_region(id))
                        .filter(|&region| world.companies.members.contains_key(region)),
                );
            }
        }
        // 公司份额以整个地区为分母，地区与贸易节点的边界并不总是重合。
        for &region in regions.iter() {
            for &province in &world.trade_company_rules().regions[region] {
                if let Some(id) = graph.province_node(province) {
                    affected.insert(graph.position[id]);
                }
            }
        }
        affected
    }

    /// 省权只反向影响一跳的价格，现金流随后沿拓扑顺序失效。
    fn invalidate<'a>(
        &mut self,
        world: &'a World,
        country: Option<usize>,
        mut regions: BTreeSet<&'a str>,
        direct: impl IntoIterator<Item = usize>,
    ) {
        let graph = world.trade_graph();
        let mut affected = self.affected_sources(world, country, &mut regions);
        affected.extend(direct);
        if let Some(actor) = country {
            self.accounts[actor] = Account::default();
        }
        // 份额查询可以只读护航国的全国倍率，不一定留下该国的省权或报价。
        for &actor in &self.subject_inputs {
            self.accounts[actor] = Account::default();
        }
        for region in regions {
            self.regions.invalidate(world, region);
        }
        for i in affected {
            if let Some(source) = self.nodes[i].source.take()
                && source.dynamic
            {
                for (owner, _) in source.power {
                    self.accounts[owner] = Account::default();
                }
            }
            self.clear_price(i);
            if world.economy_rules.trade_propagate_divider > Money::ZERO {
                for &upstream in &graph.incoming[i] {
                    self.clear_price(upstream);
                }
            }
        }
        for i in 0..self.nodes.len() {
            if self.nodes[i].price.get().is_some_and(|price| {
                price.dynamic
                    || country.is_some_and(|actor| price.participants.binary_search(&actor).is_ok())
            }) {
                self.clear_price(i);
            } else if graph.incoming[i]
                .iter()
                .any(|&p| self.nodes[p].flow.get().is_none())
            {
                self.nodes[i].flow.take();
            }
        }
        self.revision = world.change_log.revision;
    }
}

impl TradeLedger {
    /// 发现未经过本批次登记的写入时，下一次读取重新建账。
    pub(crate) fn sync(&mut self, world: &World) {
        if self
            .data
            .get()
            .is_some_and(|batch| batch.revision != world.change_log.revision)
        {
            self.data.take();
        }
    }

    /// 仅在提交后的局部变更已知时保留其他国家的节点。动态作用域与跨国效果重新建账。
    fn country_committed(
        &mut self,
        world: &World,
        previous: u64,
        tag: &str,
        effects: &[EffectStmt],
    ) {
        let Some(batch) = self.data.get_mut() else {
            return;
        };
        if previous != batch.revision || !effects.iter().all(|e| local_effect(world, e)) {
            self.data.take();
            return;
        }
        let actor = world.countries.offset(tag).expect("committed country");
        batch.invalidate(world, Some(actor), BTreeSet::new(), []);
    }

    /// 事务已完成政策、信仰和议会复核，尚未把本次变更合并进当天记录。
    pub(crate) fn transaction_committed(
        &mut self,
        world: &World,
        previous: u64,
        tag: &str,
        effects: &[EffectStmt],
    ) {
        let delta = &world.change_log;
        let mut local = D::SCRIPT
            | D::TREASURY
            | D::MONARCH_PWR
            | D::MODIFIERS
            | D::MILITARY
            | D::DIPLOMACY
            | D::ESTATES
            | D::MANPOWER;
        // 厌战会重算所属省份的产量。省份本身未改写时，按所有者刷新已读节点及关联现金流。
        if delta.domains.intersects(D::REBELS)
            && effects
                .iter()
                .any(|e| matches!(e, EffectStmt::AddWarExhaustion(_)))
        {
            local.insert(super::super::politics::war_exhaustion_domains());
        }
        if !delta.provinces.is_empty()
            && effects.iter().all(|effect| {
                matches!(
                    effect,
                    EffectStmt::CedeProvince(_)
                        | EffectStmt::AddBaseProduction(_)
                        | EffectStmt::AddBaseTax(_)
                        | EffectStmt::AddBaseManpower(_)
                        | EffectStmt::AddLocalAutonomy(_)
                        | EffectStmt::AddLocalAutonomyNoAuthorityEffect(_)
                )
            })
        {
            let mut affected = delta.provinces.clone();
            if delta.map_ownership_changed {
                for country in &delta.countries {
                    affected.extend(world.owned_land_provinces(country));
                }
            }
            self.land_committed(world, previous, &affected.into_iter().collect::<Vec<_>>());
            return;
        }
        if delta.countries.len() != 1
            || !delta.countries.contains(tag)
            || !delta.provinces.is_empty()
            || !local.contains(delta.domains)
        {
            self.data.take();
        } else {
            self.country_committed(world, previous, tag, effects);
        }
    }

    /// State, development and transfer writes also affect competitors. Compare
    /// the batch roster with final assignments so a recall at another node
    /// invalidates that price even when its provinces are unchanged.
    pub(crate) fn land_committed(&mut self, world: &World, previous: u64, ids: &[u32]) {
        let Some(batch) = self.data.get_mut() else {
            return;
        };
        // 一港的发展度或归属会改变同海区其他国家的分配，以及该国所有节点的权重。
        if (!world.war_state.active.is_empty()
            && ids.iter().any(|&id| world.port_sea(id).is_some()))
            || batch.revision != previous
            || batch.accounts.len() != world.countries.keys().len()
        {
            self.data.take();
            return;
        }
        let graph = world.trade_graph();
        for (i, id) in graph.order.iter().enumerate() {
            // 发展度与所有权会改变远处驻站的商队力量，包括失去省份的一方。
            if world.economy_rules.caravan_factor > Money::ZERO
                && graph.is_inland(id)
                && !batch.nodes[i].merchants.is_empty()
            {
                batch.clear_price(i);
            }
            let removed: Vec<_> = batch.nodes[i]
                .merchants
                .iter()
                .copied()
                .filter(|&actor| !world.countries.at(actor).merchants.contains_key(id))
                .collect();
            for actor in removed {
                batch.update_merchant(world, world.countries.at(actor).tag(), id);
            }
        }
        for &id in ids {
            if let Some(tag) = world.provinces[&id].owner.as_deref() {
                batch.accounts[world.countries.offset(tag).unwrap()] = Account::default();
            }
        }
        self.local_committed(world, previous, &[], ids, &[]);
    }

    pub(in crate::world) fn merchant_committed(
        &mut self,
        world: &World,
        previous: u64,
        tag: &str,
        id: &str,
    ) {
        self.local_committed(world, previous, &[], &[], &[(tag, id)]);
    }

    /// 仅用于已知完整影响范围的提交。地区传旧新成员及受益省的并集，按省反查节点，
    /// 不依赖旧参与国。只影响商品或节点政策时只传节点，派驻传所有变动的 (国, 节点)。
    /// 全国修正、舰队索引或未知跨国写入仍走原事务路径或 sync。
    pub(in crate::world) fn local_committed(
        &mut self,
        world: &World,
        previous: u64,
        nodes: &[&str],
        region_provinces: &[u32],
        merchants: &[(&str, &str)],
    ) {
        self.regional_committed(world, previous, nodes, region_provinces, merchants, None);
    }

    pub(in crate::world) fn regional_committed(
        &mut self,
        world: &World,
        previous: u64,
        nodes: &[&str],
        region_provinces: &[u32],
        merchants: &[(&str, &str)],
        country: Option<&str>,
    ) {
        let Some(batch) = self.data.get_mut() else {
            return;
        };
        if previous != batch.revision {
            self.data.take();
            return;
        }
        let graph = world.trade_graph();
        let regions = region_provinces
            .iter()
            .filter_map(|&province| world.trade_company_region(province))
            .collect();
        let direct = nodes.iter().map(|&id| graph.position[id]).chain(
            region_provinces
                .iter()
                .filter_map(|&p| graph.province_node(p).map(|id| graph.position[id])),
        );
        for &(tag, id) in merchants {
            batch.update_merchant(world, tag, id);
        }
        batch.invalidate(
            world,
            country.and_then(|tag| world.countries.offset(tag)),
            regions,
            direct,
        );
    }

    /// 从已结算的节点读取本国分账。效率、主埠加成和最后一次截断均沿用实际入账规则。
    /// 与收入批次共享省权和一跳传播输入。护航、禁运和政策倍率仍按当前状态求值。
    pub(crate) fn node_power(&self, world: &World, id: &str) -> crate::trade::TradeNodePower {
        let batch = self.data.get_or_init(|| Batch::new(world));
        if batch.revision != world.change_log.revision {
            return world.trade_node_power(id);
        }
        // 已有报价保存了加入商人前的节点力量，恰好只需再扣除禁运。
        if let Some(price) = batch.nodes[world.trade_graph.position[id]].price.get() {
            let mut power = price
                .power
                .iter()
                .map(|&(i, v)| (world.countries.at(i).tag(), v))
                .collect();
            world.reduce_embargoes(&mut power);
            return crate::trade::TradeNodePower::new(power);
        }
        let mut power = batch.provincial_power(world, id);
        world.add_trade_patrol_power(id, world.protecting_fleets(id), None, &mut power);
        world.apply_node_trade_power_factors_with(id, &mut power, |tag| {
            batch.global_power(world, tag)
        });
        world.reduce_embargoes(&mut power);
        crate::trade::TradeNodePower::new(power)
    }

    pub(crate) fn income(&self, world: &World, tag: &str) -> Money {
        let batch = self.data.get_or_init(|| Batch::new(world));
        if batch.revision != world.change_log.revision {
            return world.trade_income(tag);
        }
        let actor = world.countries.offset(tag).expect("income country");
        let rate = world
            .country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
            .unwrap();
        let mut total = Money::ZERO;
        let nodes = world.trade_income_nodes(tag, None);
        batch.prepare(world, &nodes);
        for id in nodes {
            let i = world.trade_graph().position[id];
            let flow = batch.settle(world, i);
            total += world.privateer_receipt(&flow.spoils, actor);
            if let Some(&(_, amount)) = flow.shares.iter().find(|(t, _)| *t == Some(actor))
                && amount != 0
            {
                let assignment = world.countries.at(actor).merchants.get(id);
                let base = world.trade_collection_base(tag, id, money(amount), assignment);
                total += rate.apply(base, Money::ZERO).max(Money::ZERO);
            }
        }
        money(units(total))
    }

    pub(super) fn forecast<'a>(
        &'a mut self,
        world: &'a World,
        tag: &'a str,
        nodes: &[&str],
    ) -> TradeForecast<'a> {
        self.sync(world);
        let batch = self.data.get_or_init(|| Batch::new(world));
        batch.prepare(world, nodes);
        TradeForecast::new(world, tag, batch, nodes)
    }
}

fn local_effect(world: &World, effect: &EffectStmt) -> bool {
    use EffectStmt::*;
    let local = |body: &[EffectStmt]| body.iter().all(|e| local_effect(world, e));
    match effect {
        AddEstateLoyalty { .. }
        | AddEstateInfluenceModifier { .. }
        | AddEstateLoyaltyModifier { .. }
        | ChangeEstateLandShare { .. }
        | AddPrestige(_)
        | AddLegitimacy(_)
        | AddTreasury(_)
        | AddYearsOfIncome(_)
        | AddYearsOfEstateLandIncome(_)
        | AddMercantilism(_)
        | AddAdmPower(_)
        | AddDipPower(_)
        | AddMilPower(_)
        | AddStability(_)
        | AddStabilityOrAdmPower(_)
        | SetCountryFlag(_)
        | ClrCountryFlag(_)
        | AddSubjectsDevelopmentDucats(_)
        | AddSubjectsDevelopmentManpower(_)
        | AddManpower(_)
        | AddYearlyManpower(_)
        | AddWarExhaustion(_)
        | Variable(..)
        | ScriptDescription(_)
        | PreviewEffects(_)
        | ScheduleEvent { .. }
        | UnsupportedNamed(_)
        | Unsupported
        | SaveEventTargetAs(_)
        | RemoveModifier(_)
        | AddModifier { .. } => true,
        // 有钩子的特权可以间接改变其他国家或省份；免钩子操作只动本国阶层。
        RemoveEstatePrivilege(id) => world
            .estate_rules
            .privileges
            .get(id)
            .is_none_or(|def| def.on_revoked.is_empty()),
        SetEstatePrivilege(id) => world
            .estate_rules
            .privileges
            .get(id)
            .is_none_or(|def| def.on_granted.is_empty()),
        Scope(_, body) | RandomOwnedProvince { body, .. } => body.iter().all(|e| {
            matches!(
                e,
                SaveEventTargetAs(_)
                    | ScriptDescription(_)
                    | PreviewEffects(_)
                    | AddClaim(_)
                    | UnsupportedNamed(_)
                    | Unsupported
            )
        }),
        Random { body, .. } => local(body),
        RandomList(items) => items.iter().all(|(_, body)| local(body)),
        If {
            branches,
            otherwise,
        } => branches.iter().all(|(_, body)| local(body)) && local(otherwise),
        _ => false,
    }
}

fn trade_key(key: ModifierKey) -> bool {
    use ModifierKey::*;
    matches!(
        key,
        GoodsProducedFlat
            | GoodsProducedModifier
            | ToleranceOwn
            | ToleranceHeretic
            | ToleranceHeathen
            | ToleranceOfHereticsCapacity
            | ToleranceOfHeathensCapacity
            | TradeValueModifier
            | MinLocalAutonomy
            | ProvinceTradePowerValue
            | ProvinceTradePowerModifier
            | GlobalTradePower
            | GlobalOwnTradePower
            | PlacedMerchantPower
            | PlacedMerchantPowerModifier
            | CaravanPower
            | TradeSteering
            | EmbargoEfficiency
            | PrivateerEfficiency
            | GlobalShipTradePower
    )
}

impl World {
    /// 属国奖励在属国作用域求值，FROM 为宗主。只登记可能受益的国家，
    /// 不用当前条件真假推断下一次提交后是否仍能复用。
    fn conditional_subject_traders(&self) -> BTreeSet<usize> {
        use crate::script::TriggerExpr;
        let mut actors = BTreeSet::new();
        let mut blockade = false;
        let mut record = |tag: &str, key: ModifierKey, conditions: &[TriggerExpr]| {
            if conditions.is_empty() || conditions.contains(&TriggerExpr::Always(true)) {
                return;
            }
            if trade_key(key) {
                actors.extend(self.countries.offset(tag));
            } else if key == ModifierKey::BlockadeEfficiency
                && self.war_state.by_country.contains_key(tag)
            {
                blockade = true;
            }
        };
        let ties = self
            .diplomacy
            .subjects
            .iter()
            .map(|(tag, tie)| (tag, &tie.overlord, tie.script_type_id()))
            .chain(
                self.diplomacy
                    .tributary_overlords
                    .iter()
                    .map(|(tag, owner)| (tag, owner, "tributary_state")),
            );
        for (subject, owner, ty) in ties {
            if let Some(pair) = self.economy_rules.subject_benefits.get(ty) {
                for (tag, side) in [(subject, &pair.subject), (owner, &pair.overlord)] {
                    for bonus in side.values().filter(|b| b.unconditional == 0) {
                        for &key in bonus.values.keys() {
                            record(tag, key, &bonus.conditions);
                        }
                    }
                }
            }
            if let Some(conditions) = self.economy_rules.subject_nation_by_type.get(ty) {
                for &(key, _) in &self.colony_rules.subject_nation_modifiers {
                    record(subject, key, conditions);
                }
            }
        }
        // 封锁预算在同海区敌对港口间分配，受影响的省主可以是其他参战国。
        if blockade {
            actors.extend(
                self.war_state
                    .by_country
                    .keys()
                    .filter_map(|tag| self.countries.offset(tag)),
            );
        }
        actors
    }

    /// 改革和特权的条件可引用其他国家。存在这类输入时，每次提交均重估所在节点。
    fn has_scripted_trade_inputs(&self, tag: &str) -> bool {
        if let Some(government) = self.government(tag)
            && self.any_government_reform_layer(government, |r| {
                r.conditionals.iter().any(|c| {
                    // DLC 门在装载时已定。运行时贤能旗标会同时切换正统性和贤能修正。
                    c.gate.is_dynamic()
                        && (c.flags.has_meritocracy.is_some()
                            || c.modifiers.iter().any(|&(key, _)| trade_key(key)))
                }) || r
                    .government_abilities
                    .iter()
                    .chain(r.conditionals.iter().flat_map(|c| &c.government_abilities))
                    .any(|id| {
                        self.government_rules().mechanic(id).is_some_and(|m| {
                            m.powers.iter().any(|p| {
                                p.modifiers
                                    .iter()
                                    .any(|w| w.values.iter().any(|&(key, _)| trade_key(key)))
                            })
                        })
                    })
            })
        {
            return true;
        }
        let Some(state) = self.estates.countries.get(tag) else {
            return false;
        };
        let rules = &self.estate_rules;
        state.slots.iter().any(|(id, slot)| {
            rules
                .definitions
                .iter()
                .find(|d| d.id == *id)
                .is_some_and(|d| {
                    [
                        &d.country_modifier_happy,
                        &d.country_modifier_neutral,
                        &d.country_modifier_angry,
                    ]
                    .iter()
                    .any(|m| m.modifiers.iter().any(|&(key, _)| trade_key(key)))
                })
                || slot.privileges.iter().any(|p| {
                    rules.privileges.get(&p.id).is_some_and(|d| {
                        d.conditional_modifiers
                            .iter()
                            .any(|m| m.bundle.modifiers.iter().any(|&(key, _)| trade_key(key)))
                    })
                })
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/trade/subject.rs"]
mod tests;
