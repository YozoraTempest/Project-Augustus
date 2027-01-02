// SPDX-License-Identifier: GPL-3.0-only

use super::{TradeForecast, TradePatrols, TradeWeights, World, money, units};
use crate::{DirtyDomains as D, ModifierAccumulator, ModifierKey, Money, script::EffectStmt};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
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
    date: Option<crate::GameDate>,
    pub(super) patrols: TradePatrols,
    nodes: Vec<Node>,
    accounts: Vec<Account>,
    quoted: OnceLock<()>,
    subject_inputs: BTreeSet<usize>,
    pub(super) regions: crate::world::trade_companies::RegionCache,
}

/// 同国在多个节点的共同输入。省份、舰队和商人仍各自在所在节点结算。
#[derive(Default)]
pub(super) struct Account {
    goods_flat: OnceLock<ModifierAccumulator>,
    goods_rate: OnceLock<ModifierAccumulator>,
    tolerance: [Tolerance; 3],
    tolerance_caps: [OnceLock<Money>; 2],
    power_flat: OnceLock<ModifierAccumulator>,
    power_rate: OnceLock<ModifierAccumulator>,
    autonomy_floor: OnceLock<ModifierAccumulator>,
    global: OnceLock<i64>,
    steering: OnceLock<i64>,
    goods_value: OnceLock<ModifierAccumulator>,
    scripted: OnceLock<bool>,
    merchant_base: OnceLock<Money>,
    embargo_efficiency: OnceLock<i64>,
}

#[derive(Default)]
struct Node {
    merchants: Vec<usize>,
    source: OnceLock<Source>,
    previous: Option<Box<Source>>,
    price: OnceLock<Price>,
    flow: OnceLock<Flow>,
}

/// 只读取省权的下游节点可在首次参与现金结算时补算货值。
struct Source {
    local: OnceLock<Money>,
    power: Vec<(usize, i128)>,
    dynamic: bool,
    inputs: Vec<PowerInputs>,
}

/// 与 Source.power 同序。只保留逐省计算时实际读取过的国家输入，
/// 包括修正来源（自治下限会区分缺项和显式零）。
struct PowerInputs {
    capital: Option<u32>,
    mercantilism: u32,
    modifiers: [Option<Vec<crate::ModifierEntry>>; 3],
}

const POWER_KEYS: [ModifierKey; 3] = [
    ModifierKey::ProvinceTradePowerValue,
    ModifierKey::ProvinceTradePowerModifier,
    ModifierKey::MinLocalAutonomy,
];

impl PowerInputs {
    fn capture(world: &World, owner: usize, account: &Account) -> Self {
        let country = world.countries.at(owner);
        Self {
            capital: country.capital,
            mercantilism: country.mercantilism_milli,
            modifiers: [
                &account.power_flat,
                &account.power_rate,
                &account.autonomy_floor,
            ]
            .map(|slot| slot.get().map(|value| value.clone().finish().entries)),
        }
    }

    fn matches(&self, world: &World, owner: usize, account: &Account) -> bool {
        let country = world.countries.at(owner);
        let rows = super::TimedInputs::new();
        let input = super::ModifierCountry::new(world, country.tag());
        self.capital == country.capital
            && self.mercantilism == country.mercantilism_milli
            && POWER_KEYS
                .into_iter()
                .zip(&self.modifiers)
                .all(|(key, old)| {
                    let Some(old) = old else {
                        // 首都不读取自治下限。其他缺项不能证明相等。
                        return key == ModifierKey::MinLocalAutonomy;
                    };
                    let current = account.base(key, || {
                        let mut value = ModifierAccumulator::new(key);
                        world.collect_country_modifiers_for(&input, key, &mut value, Some(&rows));
                        value
                    });
                    current.clone().finish().entries == *old
                })
    }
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

impl Price {
    fn sends_to(&self, target: usize) -> bool {
        self.weights.steering.iter().any(|&(i, _)| i == target)
    }
}

pub(super) struct Flow {
    pub(super) available: i128,
    pub(super) spoils: Vec<(usize, i128)>,
    pub(super) shares: Vec<(Option<usize>, i128)>,
    pub(super) outgoing: Vec<(usize, i128)>,
}

#[derive(Default)]
struct Tolerance {
    base: OnceLock<ModifierAccumulator>,
    flat: OnceLock<Money>,
}

// 修正求值可能重入。只发布已完成的值，不持有初始化锁执行脚本。
fn quote_value<T: Copy>(slot: &OnceLock<T>, read: impl FnOnce() -> T) -> T {
    if let Some(&value) = slot.get() {
        return value;
    }
    let value = read();
    let _ = slot.set(value);
    value
}

impl Account {
    pub(super) fn tolerance_flat(
        &self,
        world: &World,
        owner: &str,
        key: ModifierKey,
        local: impl FnOnce() -> ModifierAccumulator,
    ) -> Money {
        use ModifierKey::*;
        let input = match key {
            ToleranceOwn => &self.tolerance[0],
            ToleranceHeretic => &self.tolerance[1],
            ToleranceHeathen => &self.tolerance[2],
            ToleranceOfHereticsCapacity | ToleranceOfHeathensCapacity => {
                let cap = &self.tolerance_caps[usize::from(key == ToleranceOfHeathensCapacity)];
                return *cap.get_or_init(|| world.country_flat(owner, key));
            }
            _ => unreachable!("not a tolerance input"),
        };
        let base = input.base.get_or_init(|| {
            let mut base = ModifierAccumulator::new(key);
            world.collect_country_modifiers(owner, key, &mut base);
            base
        });
        // 仅无地方项时复用国家合计。有地方项必须按原顺序合并后一次排序、累加。
        let local = local();
        if local.entries().is_empty() {
            return *input.flat.get_or_init(|| base.clone().finish().flat_total);
        }
        let mut combined = base.clone();
        for entry in local.entries() {
            combined.push(entry.clone());
        }
        combined.finish().flat_total
    }

    /// 只缓存省份计算的国家部分，给每个省追加建筑、历史修正后再按来源顺序合计。
    pub(super) fn base(
        &self,
        key: ModifierKey,
        read: impl FnOnce() -> ModifierAccumulator,
    ) -> &ModifierAccumulator {
        match key {
            ModifierKey::TradeValueModifier => &self.goods_value,
            ModifierKey::GoodsProducedFlat => &self.goods_flat,
            ModifierKey::GoodsProducedModifier => &self.goods_rate,
            ModifierKey::ProvinceTradePowerValue => &self.power_flat,
            ModifierKey::ProvinceTradePowerModifier => &self.power_rate,
            ModifierKey::MinLocalAutonomy => &self.autonomy_floor,
            _ => unreachable!("not a trade province input"),
        }
        .get_or_init(read)
    }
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
            date: world.modifier_date.max(world.trading_policy_date),
            regions: crate::world::trade_companies::RegionCache::new(world),
            patrols: world.trade_patrols_by_node(),
            subject_inputs: world.conditional_subject_traders(),
            nodes,
            quoted: OnceLock::new(),
            accounts: (0..world.countries.keys().len())
                .map(|_| Account::default())
                .collect(),
        }
    }

    pub(super) fn account_at(&self, index: usize) -> &Account {
        &self.accounts[index]
    }

    fn account(&self, world: &World, tag: &str) -> &Account {
        self.account_at(world.countries.offset(tag).expect("trade participant"))
    }

    pub(super) fn global_power(&self, world: &World, tag: &str) -> i64 {
        let actor = world.countries.offset(tag).expect("trade participant");
        self.global_power_at(world, tag, actor)
    }

    fn global_power_at(&self, world: &World, tag: &str, actor: usize) -> i64 {
        *self
            .account_at(actor)
            .global
            .get_or_init(|| world.country_rate(tag, ModifierKey::GlobalTradePower))
    }

    pub(super) fn embargo_efficiency(&self, world: &World, tag: &str) -> i64 {
        quote_value(&self.account(world, tag).embargo_efficiency, || {
            world.country_rate(tag, ModifierKey::EmbargoEfficiency)
        })
    }

    pub(super) fn steering(&self, world: &World, tag: &str) -> i64 {
        *self
            .account(world, tag)
            .steering
            .get_or_init(|| world.country_rate(tag, ModifierKey::TradeSteering))
    }

    /// 尚未进入并行评估时，把独立节点分给常驻工作线程。汇流仍按上游顺序执行。
    fn prepare(&self, world: &World, nodes: &[&str]) {
        if nodes.len() < 2 {
            return;
        }
        let graph = world.trade_graph();
        let missing = nodes
            .iter()
            .map(|id| graph.position[*id])
            .filter(|&i| self.nodes[i].price.get().is_none());
        let cost = |i: &usize| graph.nodes()[&graph.order[*i]].members.len();
        if rayon::current_thread_index().is_none()
            && missing.clone().map(|i| cost(&i)).sum::<usize>() >= 256
        {
            let work: Vec<_> = missing.rev().collect();
            self.quoted.get_or_init(|| ());
            let mut local = vec![false; self.nodes.len()];
            for &i in &work {
                local[i] = true;
            }
            // 成员数不能预测共享来源的首读成本。空闲槽从下游开始逐个取报价，
            // 游标只分配唯一位置，结果仍由节点自己的 OnceLock 发布。
            let next = AtomicUsize::new(0);
            crate::compute::map_batch(&work, 2, super::BatchSize::Ordinary, |_| {
                while let Some(&i) = work.get(next.fetch_add(1, Ordering::Relaxed)) {
                    self.price_in_scope(world, i, &local);
                }
            });
        } else if world.economy_rules.trade_propagate_divider > Money::ZERO {
            // 串行先报价下游，避免上游先取省权、下游再扫同一批省份补货值。现金流仍正序结算。
            for i in missing.rev() {
                self.price(world, i);
            }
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

    fn retained_power<'a>(&self, world: &'a World, i: usize) -> BTreeMap<&'a str, i128> {
        let id = &world.trade_graph.order[i];
        let mut retained = BTreeMap::new();
        let Some(old) = &self.nodes[i].previous else {
            return retained;
        };
        // 内政也可能改变外国舰队的封锁效率。只重算涉及港口的省主。
        let mut exposed = BTreeSet::new();
        if !world.war_state.active.is_empty()
            && POWER_KEYS
                .iter()
                .any(|key| world.military_rules.war_costs.blockaded.contains_key(key))
        {
            for &p in &world.trade_graph.nodes()[id].members {
                if world.port_sea(p).is_some()
                    && let Some(owner) = world.province(p).and_then(|p| p.owner.as_deref())
                {
                    exposed.insert(owner);
                }
            }
        }
        // 只从本次已重新建立的国家账户读。旧源的省主在提交时全部清账。
        for (&(owner, weight), inputs) in old.power.iter().zip(&old.inputs) {
            let tag = world.countries.at(owner).tag();
            if !exposed.contains(tag) && inputs.matches(world, owner, &self.accounts[owner]) {
                retained.insert(tag, weight);
            }
        }
        retained
    }

    fn source(&self, world: &World, i: usize, local: bool) -> &Source {
        let id = &world.trade_graph().order[i];
        self.nodes[i].source.get_or_init(|| {
            let mut bases = BTreeMap::new();
            let retained = if local {
                BTreeMap::new()
            } else {
                self.retained_power(world, i)
            };
            let (value, power) = if local {
                world.trade_province_inputs::<true, true>(
                    id,
                    &mut bases,
                    Some(self),
                    &self.regions,
                    None,
                )
            } else if !retained.is_empty()
                && self.nodes[i]
                    .previous
                    .as_ref()
                    .is_some_and(|old| old.power.len() == retained.len())
            {
                (Money::ZERO, retained)
            } else {
                let (value, mut power) = world.trade_province_inputs::<false, true>(
                    id,
                    &mut bases,
                    Some(self),
                    &self.regions,
                    (!retained.is_empty()).then_some(&retained),
                );
                power.extend(retained);
                (value, power)
            };
            let power: Vec<_> = power
                .into_iter()
                .map(|(tag, p)| (world.countries.offset(tag).expect("province owner"), p))
                .collect();
            let dynamic = power.iter().any(|&(actor, _)| {
                self.scripted(world, actor)
                    || (world.economy_rules.league_goods_permille != 0
                        && world
                            .diplomacy
                            .trade_league_leaders
                            .contains_key(world.countries.at(actor).tag()))
            });
            let inputs = if !local && dynamic {
                power
                    .iter()
                    .map(|&(owner, _)| PowerInputs::capture(world, owner, &self.accounts[owner]))
                    .collect()
            } else {
                Vec::new()
            };
            Source {
                local: if local {
                    OnceLock::from(value)
                } else {
                    OnceLock::new()
                },
                dynamic,
                inputs,
                power,
            }
        })
    }

    fn provincial_input<'a>(
        &self,
        world: &'a World,
        i: usize,
        scope: &[bool],
    ) -> (Money, BTreeMap<&'a str, i128>) {
        let id = &world.trade_graph().order[i];
        let source = self.source(world, i, true);
        let local = *source.local.get_or_init(|| {
            world
                .trade_province_inputs::<true, false>(
                    id,
                    &mut BTreeMap::new(),
                    Some(self),
                    &self.regions,
                    None,
                )
                .0
        });
        (local, self.provincial_power(world, id, source, scope))
    }

    fn provincial_power<'a>(
        &self,
        world: &'a World,
        id: &str,
        source: &Source,
        scope: &[bool],
    ) -> BTreeMap<&'a str, i128> {
        let by_tag = |&(actor, weight): &(usize, i128)| (world.countries.at(actor).tag(), weight);
        let mut power = source.power.iter().map(by_tag).collect();
        for target in world.propagation_sources(id) {
            // 并行时任一上游都可能先抵达。只合并本次也要报价的节点，旁支仍只读省权。
            let i = world.trade_graph().position[target];
            let downstream = self.source(world, i, scope.get(i).copied().unwrap_or(false));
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
        let i = world.trade_graph().position[id];
        let mut power = self.provincial_power(world, id, self.source(world, i, false), &[]);
        world.add_trade_patrol_power(
            id,
            world
                .trade_patrol_fleets(&self.patrols, id)
                .filter(|&(other, _)| other != fleet),
            add.then(|| (fleet, &world.fleets()[&fleet])),
            &mut power,
        );
        world.apply_node_trade_power_factors_with(id, &mut power, |tag| {
            world.national_power(tag, id, self.global_power(world, tag))
        });
        power
    }

    pub(super) fn price(&self, world: &World, i: usize) -> &Price {
        self.price_in_scope(world, i, &[])
    }

    fn price_in_scope(&self, world: &World, i: usize, scope: &[bool]) -> &Price {
        let node = &self.nodes[i];
        node.price.get_or_init(|| {
            let graph = world.trade_graph();
            let id = &graph.order[i];
            let offset = |tag: &str| world.countries.offset(tag).expect("registered country");
            let fleets = world.trade_patrol_fleets(&self.patrols, id);
            let raw = self.provincial_input(world, i, scope);
            // 原力量表按标签遍历，与当前国家表的行号同序。只保留本节点的倍率。
            let national = |actor, tag: &str| {
                world.national_power(tag, id, self.global_power_at(world, tag, actor))
            };
            let mut rates = Vec::with_capacity(raw.1.len());
            let input = world.trade_input(id, fleets, raw, false, |tag| {
                let actor = world.countries.offset(tag).expect("trade participant");
                let rate = national(actor, tag);
                rates.push((actor, rate));
                rate
            });
            let warm = (!scope.is_empty()).then_some(self);
            // 每国每节点至多一份派驻，初建和改派都保持国家行号升序。
            let mut bonuses = Vec::new();
            for &actor in &node.merchants {
                let tag = world.countries.at(actor).tag();
                let read = || world.merchant_base(tag);
                let base = match warm {
                    Some(batch) => quote_value(&batch.accounts[actor].merchant_base, read),
                    None => read(),
                };
                let bonus = world.merchant_bonus_from(tag, id, base, || {
                    match rates.binary_search_by_key(&actor, |&(row, _)| row) {
                        Ok(pos) => rates[pos].1,
                        Err(_) => national(actor, tag),
                    }
                });
                if bonus > 0 {
                    bonuses.push((actor, bonus));
                }
            }
            // 清零前的省权、护航和没有正奖励的派驻都要参与后续失效判断。
            let mut participants: Vec<_> = rates.into_iter().map(|(actor, _)| actor).collect();
            participants.extend_from_slice(&node.merchants);
            // 先保存商人和禁运前的力量，原表继续用于本次结算。
            let mut powers = input.power;
            // 新增的转移受益国原本首次由商人任务索引读取，保留缺国时报错。
            let power = powers
                .iter()
                .map(|(&t, &p)| {
                    let actor = world.countries.offset(t).expect("no entry found for key");
                    (actor, p)
                })
                .collect();
            for &(actor, bonus) in &bonuses {
                *powers.entry(world.countries.at(actor).tag()).or_default() += bonus;
            }
            world.apply_merchant_factors(
                id,
                &mut powers,
                |tag| &world.countries[tag].merchants,
                warm,
            );
            // 转移可能引入新受益国。有效力量与参与者共用这次行号查找。
            let effective: Vec<_> = powers.iter().map(|(&t, &p)| (offset(t), p)).collect();
            participants.extend(effective.iter().map(|&(actor, _)| actor));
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
                power,
                bonuses,
                effective,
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
                let parent = &self.nodes[upstream];
                let Some(flow) = parent.flow.get() else {
                    // 实收查询可以裁掉报价未指向本节点的分支。其余入口仍要求上游完整结算。
                    assert!(parent.price.get().is_some_and(|p| !p.sends_to(i)));
                    continue;
                };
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

    /// 已结算的上游直接取流出量。只用已有报价判断出口，冷节点留给 prepare 批量报价。
    fn needs_flow(&self, upstream: usize, target: usize) -> bool {
        let node = &self.nodes[upstream];
        if node.flow.get().is_some() {
            return false;
        }
        if let Some(price) = node.price.get() {
            return price.sends_to(target);
        }
        true
    }

    pub(super) fn income_nodes<'a>(
        &self,
        world: &'a World,
        collectors: impl IntoIterator<Item = &'a str>,
    ) -> Vec<&'a str> {
        super::upstream_trade_nodes(world.trade_graph(), collectors, |upstream, target| {
            self.needs_flow(upstream, target)
        })
    }

    /// 单国预算和共享账本沿用同一套分账、效率与最终截断。
    pub(super) fn settled_income<'a>(
        &self,
        world: &'a World,
        tag: &str,
        collectors: impl IntoIterator<Item = &'a str>,
    ) -> Money {
        let nodes = &self.income_nodes(world, collectors);
        let actor = world.countries.offset(tag).expect("income country");
        let rate = world
            .country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
            .unwrap();
        let mut total = Money::ZERO;
        self.prepare(world, nodes);
        for &id in nodes {
            let i = world.trade_graph().position[id];
            let flow = self.settle(world, i);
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
        retain_power: bool,
    ) {
        let graph = world.trade_graph();
        // 仅在本次只读报价期间复用。任意提交都清空这两项，禁运方可能在节点之外发生变化。
        if self.quoted.take().is_some() {
            for account in &mut self.accounts {
                account.merchant_base.take();
                account.embargo_efficiency.take();
            }
        }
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
        // 只交接相邻的两次读，未再访问的旧源不能越过下一笔事务。
        for node in &mut self.nodes {
            node.previous = None;
        }
        for i in affected {
            if let Some(source) = self.nodes[i].source.take()
                && source.dynamic
            {
                for &(owner, _) in &source.power {
                    self.accounts[owner] = Account::default();
                }
                if retain_power
                    && !source.inputs.is_empty()
                    && (world.companies.members.is_empty()
                        || !graph.nodes()[&graph.order[i]].members.iter().any(|&p| {
                            world
                                .trade_company_region(p)
                                .is_some_and(|r| world.companies.members.contains_key(r))
                        }))
                {
                    self.nodes[i].previous = Some(Box::new(source));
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
        let delta = &world.change_log;
        let retain_power = batch.date.is_some()
            && batch.date == world.modifier_date.max(world.trading_policy_date)
            && !delta.month_ticked
            && !delta.map_ownership_changed
            && delta.map_control_provinces.is_empty()
            && delta.armies.is_empty()
            && (D::ESTATES | D::MODIFIERS | D::SCRIPT | D::TREASURY | D::MONARCH_PWR | D::MANPOWER)
                .contains(delta.domains)
            && power_recheck_allowed(world, effects);
        batch.invalidate(world, Some(actor), BTreeSet::new(), [], retain_power);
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
            false,
        );
    }

    /// 从已结算的节点读取本国分账。效率、主埠加成和最后一次截断均沿用实际入账规则。
    /// 与收入批次共享省权和一跳传播输入。护航、禁运和政策倍率仍按当前状态求值。
    pub(crate) fn node_power<'a>(
        &self,
        world: &'a World,
        id: &'a str,
    ) -> crate::trade::TradeNodePower<&'a str> {
        let batch = self.data.get_or_init(|| Batch::new(world));
        if batch.revision != world.change_log.revision {
            return world.trade_node_power(id);
        }
        // 已有报价保存了加入商人前的节点力量，恰好只需再扣除禁运。
        let i = world.trade_graph.position[id];
        if let Some(price) = batch.nodes[i].price.get() {
            let mut power = price
                .power
                .iter()
                .map(|&(i, v)| (world.countries.at(i).tag(), v))
                .collect();
            world.reduce_embargoes(&mut power);
            return crate::trade::TradeNodePower::new(power);
        }
        let mut power = batch.provincial_power(world, id, batch.source(world, i, false), &[]);
        world.add_trade_patrol_power(id, world.protecting_fleets(id), None, &mut power);
        world.apply_node_trade_power_factors_with(id, &mut power, |tag| {
            world.national_power(tag, id, batch.global_power(world, tag))
        });
        world.reduce_embargoes(&mut power);
        crate::trade::TradeNodePower::new(power)
    }

    pub(crate) fn income(&self, world: &World, tag: &str) -> Money {
        let batch = self.data.get_or_init(|| Batch::new(world));
        if batch.revision != world.change_log.revision {
            return world.trade_income(tag);
        }
        batch.settled_income(world, tag, world.trade_collectors(tag))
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

/// 仅允许留存上次的原始省权供逐省主重新核对。脚本已经执行完，
/// 此处不再求条件。说明和预览没有写入，条件的所有可能分支都要通过。
fn power_recheck_allowed(world: &World, effects: &[EffectStmt]) -> bool {
    use EffectStmt::*;
    effects.iter().all(|effect| match effect {
        SetCountryFlag(_)
        | ClrCountryFlag(_)
        | AddEstateLoyalty { .. }
        | AddEstateInfluenceModifier { .. }
        | AddEstateLoyaltyModifier { .. }
        | ChangeEstateLandShare { .. }
        | AddMercantilism(_)
        | AddTreasury(_)
        | AddAdmPower(_)
        | AddDipPower(_)
        | AddMilPower(_)
        | ScriptDescription(_)
        | PreviewEffects(_) => true,
        If {
            branches,
            otherwise,
        } => {
            branches
                .iter()
                .all(|(_, body)| power_recheck_allowed(world, body))
                && power_recheck_allowed(world, otherwise)
        }
        // 前面的 local_effect 已排除带钩子的特权。未解析的引用仍走完整路径。
        SetEstatePrivilege(id) | RemoveEstatePrivilege(id) => {
            world.estate_rules.privileges.contains_key(id)
        }
        _ => false,
    })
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
