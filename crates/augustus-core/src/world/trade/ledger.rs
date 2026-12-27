// SPDX-License-Identifier: GPL-3.0-only

use super::{
    TradeForecast, TradeModifiers, TradePatrols, TradeWeights, World, money, units,
    with_trade_merchants,
};
use crate::{DirtyDomains as D, ModifierAccumulator, ModifierKey, Money, script::EffectStmt};
use std::{collections::BTreeMap, sync::OnceLock};

/// 只属于一次内政批次。各线程借用同一个只读世界，提交方独占账本更新权。
/// 试算世界不持有账本，失败的订单和脚本事务不会留下缓存。
#[derive(Default)]
pub(crate) struct TradeLedger {
    data: OnceLock<Batch>,
}

pub(super) struct Batch {
    revision: u64,
    patrols: TradePatrols,
    nodes: Vec<Node>,
    accounts: Vec<Account>,
    pub(super) regions: crate::world::trade_companies::RegionCache,
}

/// 同国在多个节点的共同输入。省份、舰队和商人仍各自在所在节点结算。
#[derive(Default)]
struct Account {
    goods_flat: OnceLock<ModifierAccumulator>,
    goods_rate: OnceLock<ModifierAccumulator>,
    power_flat: OnceLock<ModifierAccumulator>,
    power_rate: OnceLock<ModifierAccumulator>,
    global: OnceLock<i64>,
    goods_value: OnceLock<ModifierAccumulator>,
    scripted: OnceLock<bool>,
}

#[derive(Default)]
struct Node {
    merchants: Vec<usize>,
    price: OnceLock<Price>,
    flow: OnceLock<Flow>,
}

/// 行号均来自同一份按标签排序的国家表。换国家、换内容或换日时整批丢弃。
pub(super) struct Price {
    pub(super) participants: Vec<usize>,
    pub(super) dynamic: bool,
    pub(super) local: i128,
    pub(super) power: Vec<(usize, i128)>,
    pub(super) bonuses: Vec<(usize, i128)>,
    pub(super) weights: TradeWeights<usize>,
}

pub(super) struct Flow {
    pub(super) available: i128,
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
            ModifierKey::ProvinceTradePowerValue => &account.power_flat,
            ModifierKey::ProvinceTradePowerModifier => &account.power_rate,
            _ => unreachable!("not a trade province input"),
        }
        .get_or_init(read)
    }

    pub(super) fn global_power(&self, world: &World, tag: &str) -> i64 {
        *self
            .account(world, tag)
            .global
            .get_or_init(|| world.country_factor(tag, ModifierKey::GlobalTradePower))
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
        let weights = world.trade_weights(id, &world.embargo_weights(powers), assignment, |tag| {
            world.steering_for(tag, id)
        });
        let offset = |tag: &str| world.countries.offset(tag).expect("trade participant");
        TradeWeights {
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

    pub(super) fn patrol_power<'a>(
        &self,
        world: &'a World,
        id: &str,
        fleet: u32,
    ) -> BTreeMap<&'a str, i128> {
        let (_, mut power) =
            world.trade_province_inputs::<false>(id, &mut BTreeMap::new(), Some(self));
        world.add_trade_patrol_power(
            id,
            world.trade_patrol_fleets(&self.patrols, id),
            Some((fleet, &world.fleets()[&fleet])),
            &mut power,
        );
        world.apply_node_trade_power_factors_with(&mut power, |tag| {
            self.global_power(world, tag) + world.policy_power(tag, id)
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
            );
            let mut participants: Vec<_> =
                modifiers.global_power.keys().map(|t| offset(t)).collect();
            participants.extend_from_slice(&node.merchants);
            // 忽略零权重之前的参与国也要登记，修正变化可使其重新获得贸易力量。
            let mut merchants = BTreeMap::new();
            for &actor in &node.merchants {
                let tag = world.countries.at(actor).tag();
                let bonus = world.merchant_bonus_with(|| {
                    self.global_power(world, tag) + world.policy_power(tag, id)
                });
                if bonus > 0 {
                    merchants.insert(tag, bonus);
                }
            }
            let updated =
                with_trade_merchants(&input.power, (!merchants.is_empty()).then_some(&merchants));
            let powers = updated.as_ref().unwrap_or(&input.power);
            participants.extend(powers.keys().map(|t| offset(t)));
            participants.sort_unstable();
            participants.dedup();
            let dynamic = participants.iter().any(|&actor| {
                *self.accounts[actor].scripted.get_or_init(|| {
                    world.has_scripted_trade_inputs(world.countries.at(actor).tag())
                })
            });
            let weights = self.weights(world, id, powers, |tag| {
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
            let (shares, outgoing) = price.weights.clone().distribute(available);
            Flow {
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
    }

    /// 直接变化点已清除，按拓扑顺序从每条边的下游检查上游是否仍已结算。
    /// 一个已结算节点的全部上游必已就绪，因此不会清掉旁支已有的流量。
    fn invalidate(&mut self, world: &World, country: Option<usize>) {
        let graph = world.trade_graph();
        if let Some(actor) = country {
            self.accounts[actor] = Account::default();
            for id in world.owned_land_provinces(world.countries.at(actor).tag()) {
                if let Some(region) = world.trade_company_region(id) {
                    self.regions.invalidate(world, region);
                }
            }
        }
        for i in 0..self.nodes.len() {
            if self.nodes[i].price.get().is_some_and(|price| {
                price.dynamic
                    || country.is_some_and(|actor| price.participants.binary_search(&actor).is_ok())
            }) {
                if self.nodes[i].price.get().is_some_and(|price| price.dynamic) {
                    for &id in &graph.nodes()[&graph.order[i]].members {
                        if let Some(region) = world.trade_company_region(id) {
                            self.regions.invalidate(world, region);
                        }
                    }
                }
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
        batch.invalidate(world, Some(actor));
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
        let local = D::SCRIPT
            | D::TREASURY
            | D::MONARCH_PWR
            | D::MODIFIERS
            | D::MILITARY
            | D::DIPLOMACY
            | D::ESTATES
            | D::MANPOWER;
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
        if batch.revision != previous || batch.accounts.len() != world.countries.keys().len() {
            self.data.take();
            return;
        }
        let graph = world.trade_graph();
        for (i, id) in graph.order.iter().enumerate() {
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
        for &id in nodes {
            batch.clear_price(graph.position[id]);
        }
        for &province in region_provinces {
            if let Some(region) = world.trade_company_region(province) {
                batch.regions.invalidate(world, region);
            }
            if let Some(id) = graph.province_node(province) {
                batch.clear_price(graph.position[id]);
            }
        }
        for &(tag, id) in merchants {
            batch.update_merchant(world, tag, id);
        }
        batch.invalidate(world, country.and_then(|tag| world.countries.offset(tag)));
    }

    /// 从已结算的节点读取本国分账。效率、主埠加成和最后一次截断均沿用实际入账规则。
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
            | TradeValueModifier
            | ProvinceTradePowerValue
            | ProvinceTradePowerModifier
            | GlobalTradePower
            | TradeSteering
            | GlobalShipTradePower
    )
}

impl World {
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
