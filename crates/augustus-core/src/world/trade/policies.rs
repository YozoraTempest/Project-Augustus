// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    DirtyDomains as D, GameDate, TradingPolicyDef, TradingPolicyError as Error, TradingPolicyRules,
    TradingPolicySlot, TradingPolicySnapshot,
    espionage::NetworkKey,
    script::{Evaluator, TriBool, TriggerExpr},
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

/// 派驻国和输入行都按标签严格递增。缺行时保留下一国，命中时只比较一次。
fn take_country_row<'a, T: 'a>(
    rows: &mut std::iter::Peekable<impl Iterator<Item = (&'a String, &'a T)>>,
    tag: &str,
) -> Option<&'a T> {
    use std::cmp::Ordering;
    loop {
        match rows.peek()?.0.as_str().cmp(tag) {
            Ordering::Less => {
                rows.next()?;
            }
            Ordering::Equal => return rows.next().map(|(_, row)| row),
            Ordering::Greater => return None,
        }
    }
}

/// 本批次已通过复核的节点中，只有完全依赖派驻国自身旗标的政策可以局部重查。
/// 任意跨作用域、贸易份额、传教或未落定的槽位均按原顺序逐次复核。
pub(super) struct PolicyReview {
    date: GameDate,
    revision: u64,
    global: BTreeSet<String>,
}

fn local_flags(expr: &TriggerExpr) -> bool {
    match expr {
        TriggerExpr::HasCountryFlag(_) => true,
        TriggerExpr::Not(inner) => local_flags(inner),
        TriggerExpr::And(items) | TriggerExpr::Or(items) => items.iter().all(local_flags),
        _ => false,
    }
}

impl PolicyReview {
    fn new(w: &World, date: GameDate) -> Self {
        let local: BTreeSet<_> = w
            .trading_policy_rules
            .policies
            .iter()
            .filter_map(|(id, def)| {
                (!def.propagation
                    && def.potential.as_ref().is_none_or(local_flags)
                    && def.can_maintain.as_ref().is_none_or(local_flags))
                .then_some(id)
            })
            .collect();
        let global = w
            .trading_policies
            .slots
            .iter()
            .filter(|(_, slots)| {
                slots
                    .values()
                    .any(|s| s.policy.as_ref().is_none_or(|id| !local.contains(id)))
            })
            .map(|(node, _)| node.clone())
            .collect();
        Self {
            date,
            revision: w.change_log.revision,
            global,
        }
    }

    fn affected(&self, w: &World, date: GameDate, previous: u64) -> Option<BTreeSet<String>> {
        let log = &w.change_log;
        if self.date != date
            || self.revision != previous
            || log.map_ownership_changed
            || log
                .domains
                .intersects(D::TRADE | D::MAP_CONTROL | D::IDENTITY | D::DYNAMIC_COUNTRIES)
        {
            return None;
        }
        if log.revision == previous && log.domains.is_empty() {
            return Some(BTreeSet::new());
        }
        let mut nodes = self.global.clone();
        for actor in &log.countries {
            nodes.extend(w.country(actor)?.merchants.keys().cloned());
        }
        Some(nodes)
    }
}

impl World {
    pub fn with_trading_policy_rules(mut self, rules: TradingPolicyRules, date: GameDate) -> Self {
        self.trading_policy_rules = rules.into();
        self.reconcile_trading_policies(date);
        self
    }

    pub fn trading_policy_rules(&self) -> &TradingPolicyRules {
        &self.trading_policy_rules
    }

    /// 政策槽与有地国家都按标签升序排列。撤派后只剩冷却时间的槽不含政策。
    pub(crate) fn landed_policy_holders(&self, node: &str) -> impl Iterator<Item = &String> {
        self.trading_policies
            .slots
            .get(node)
            .into_iter()
            .flatten()
            .filter_map(|(tag, slot)| {
                (slot.policy.is_some() && self.owned_land.contains_key(tag)).then_some(tag)
            })
    }

    pub fn trading_policy_slot(&self, actor: &str, node: &str) -> Option<&TradingPolicySlot> {
        self.trading_policies.slots.get(node)?.get(actor)
    }

    pub fn trading_policy(&self, actor: &str, node: &str) -> Option<&str> {
        self.trading_policy_slot(actor, node)?.policy.as_deref()
    }

    pub fn has_trading_policy(
        &self,
        actor: &str,
        node: &str,
        policy: &str,
        include_upgrade: bool,
    ) -> bool {
        self.trading_policy(actor, node).is_some_and(|id| {
            id == policy
                || (include_upgrade
                    && self
                        .trading_policy_rules
                        .upgrades
                        .get(policy)
                        .is_some_and(|up| up == id))
        })
    }

    /// 单国查询仍按节点 ID 顺序短路。只有商人和省主都未命中时才读巡航，
    /// 一次遍历只收集本国实际执行任务的舰队，不要求有地或正贸易力量。
    pub(crate) fn active_trade_nodes<'a>(
        &'a self,
        actor: &'a str,
        cached_owner: impl Fn(usize, &str, &crate::TradeNode) -> Option<bool> + 'a,
    ) -> impl Iterator<Item = &'a String> + 'a {
        let country = self.country(actor);
        let mut patrols = None;
        self.trade_graph.nodes().iter().enumerate().filter_map(
            move |(index, (node, definition))| {
                let active = country.is_some_and(|c| c.merchants.contains_key(node))
                    || cached_owner(index, node, definition)
                        .unwrap_or_else(|| self.owns_trade_node_member(actor, definition))
                    || patrols
                        .get_or_insert_with(|| {
                            self.trade_patrols()
                                .filter_map(|(assigned, _, fleet)| {
                                    (fleet.country == actor).then_some(assigned)
                                })
                                .collect::<BTreeSet<_>>()
                        })
                        .contains(node.as_str());
                active.then_some(node)
            },
        )
    }

    fn policy_def(&self, actor: &str, node: &str) -> Option<&TradingPolicyDef> {
        self.trading_policy_rules
            .policies
            .get(self.trading_policy(actor, node)?)
    }

    pub(super) fn policy_power(&self, actor: &str, node: &str) -> i64 {
        self.policy_def(actor, node).map_or(0, |p| p.power_permille)
    }

    fn policy_gate(
        &self,
        actor: &str,
        node: &str,
        date: GameDate,
        gate: &Option<TriggerExpr>,
    ) -> bool {
        gate.as_ref().is_none_or(|expr| {
            Evaluator::new(self, date, None).eval_trading_policy(actor, node, expr) == TriBool::True
        })
    }

    /// Evaluate on the current world, before changing any power or reservations.
    pub fn quote_trading_policy(
        &self,
        actor: &str,
        node: &str,
        id: &str,
        date: GameDate,
    ) -> Result<Option<GameDate>, Error> {
        let def = self
            .trading_policy_rules
            .policies
            .get(id)
            .ok_or(Error::Unknown)?;
        if self.shadow_target.is_some()
            || !self.is_playable_country(actor)
            || !self.trade_graph.nodes().contains_key(node)
        {
            return Err(Error::Unavailable);
        }
        if !self.countries[actor].merchants.contains_key(node) {
            return Err(Error::NoMerchant);
        }
        if self.trading_policy(actor, node) == Some(id) {
            return Err(Error::Unchanged);
        }
        if !self.policy_gate(actor, node, date, &def.potential) {
            return Err(Error::Unavailable);
        }
        if def.unique
            && self
                .trading_policies
                .slots
                .get(node)
                .is_some_and(|slots| slots.values().any(|s| s.policy.as_deref() == Some(id)))
        {
            return Err(Error::Occupied);
        }
        if !self.policy_gate(actor, node, date, &def.can_select) {
            return Err(Error::CannotSelect);
        }
        if def.propagation && self.script_catalog.faith_rules.propagate_religion.is_none() {
            return Err(Error::Unavailable);
        }
        let until = self
            .trading_policy_slot(actor, node)
            .and_then(|s| s.cooldown_until)
            .filter(|d| *d > date);
        if def.no_cooldown {
            return Ok(until);
        }
        if let Some(until) = until {
            return Err(Error::Cooldown(until));
        }
        date.checked_add_months(self.trading_policy_rules.cooldown_months)
            .map(Some)
            .ok_or(Error::InvalidState)
    }

    pub fn trading_policy_quote(
        &self,
        actor: &str,
        node: &str,
        id: &str,
        date: GameDate,
    ) -> Result<crate::TradingPolicyQuote, Error> {
        Ok(crate::TradingPolicyQuote {
            node: node.into(),
            policy: id.into(),
            date,
            previous: self.trading_policy_slot(actor, node).cloned(),
            cooldown_until: self.quote_trading_policy(actor, node, id, date)?,
        })
    }

    pub fn set_trading_policy(
        &mut self,
        actor: &str,
        node: &str,
        id: &str,
        date: GameDate,
        human: bool,
    ) -> Result<(), Error> {
        let cooldown_until = self.quote_trading_policy(actor, node, id, date)?;
        if self.trading_policy_rules.policies[id].propagation {
            // The complete maintenance expression owns the changing share
            // threshold. The conversion engine only manages its target and clock.
            self.activate_trade_propagation(
                actor,
                node,
                date,
                0,
                self.trading_policy_rules.propagation_unit_days,
                human,
            )
            .map_err(|_| Error::Unavailable)?;
        } else if self.policy_def(actor, node).is_some_and(|p| p.propagation) {
            self.withdraw_trade_propagation(actor, node);
        }
        self.trading_policy_date = Some(date);
        self.trading_policies
            .slots
            .entry(node.into())
            .or_default()
            .insert(
                actor.into(),
                TradingPolicySlot {
                    policy: Some(id.into()),
                    cooldown_until,
                },
            );
        self.change_log.country(D::TRADE | D::FAITH, actor);
        if self.review_node(node, date, None) {
            self.refresh_policy_consumers();
        } else {
            self.refresh_postings(Some(&BTreeSet::from([actor.to_owned()])));
        }
        Ok(())
    }

    fn maintains_policy(
        &self,
        actor: &str,
        node: &str,
        date: GameDate,
        def: &TradingPolicyDef,
        ledger: Option<&super::TradeLedger>,
    ) -> bool {
        self.is_playable_country(actor)
            && (!def.propagation || self.trade_propagation(actor, node).is_some())
            && self.policy_gate(actor, node, date, &def.potential)
            && def.can_maintain.as_ref().is_none_or(|expr| {
                Evaluator::new(self, date, None).with_trade_ledger(ledger, |eval| {
                    eval.eval_trading_policy(actor, node, expr) == TriBool::True
                })
            })
    }

    /// Settle in stable order. Each posting can fall back only once, even if
    /// another country's fallback changes the denominator again.
    fn review_node(
        &mut self,
        node: &str,
        date: GameDate,
        ledger: Option<&super::TradeLedger>,
    ) -> bool {
        let mut changed = false;
        let mut retired = BTreeSet::new();
        while let Some(slots) = self.trading_policies.slots.get(node) {
            let mut again = false;
            let updates: Vec<_> = slots
                .iter()
                .filter_map(|(tag, slot)| {
                    if retired.contains(tag) {
                        return None;
                    }
                    let posted = self
                        .country(tag)
                        .is_some_and(|c| c.merchants.contains_key(node));
                    let maintained = posted
                        && slot
                            .policy
                            .as_ref()
                            .and_then(|id| self.trading_policy_rules.policies.get(id))
                            .is_some_and(|def| self.maintains_policy(tag, node, date, def, ledger));
                    if maintained && slot.cooldown_until.is_none_or(|d| d > date) {
                        return None;
                    }
                    let mut next = slot.clone();
                    next.cooldown_until = next.cooldown_until.filter(|d| *d > date);
                    if !maintained {
                        next.policy = self
                            .trading_policy_rules
                            .default_policy
                            .as_ref()
                            .filter(|id| {
                                posted && self.quote_trading_policy(tag, node, id, date).is_ok()
                            })
                            .cloned();
                    }
                    (next != *slot || (!posted && next.cooldown_until.is_none()))
                        .then(|| (tag.clone(), next, posted))
                })
                .collect();
            for (actor, next, posted) in updates {
                if next.policy.as_deref() != self.trading_policy(&actor, node) {
                    if self
                        .policy_def(&actor, node)
                        .is_some_and(|def| def.propagation)
                    {
                        self.withdraw_trade_propagation(&actor, node);
                    }
                    retired.insert(actor.clone());
                    again = true;
                }
                self.change_log.country(D::TRADE | D::FAITH, &actor);
                let slots = self.trading_policies.slots.get_mut(node).unwrap();
                if !posted && next.cooldown_until.is_none() {
                    slots.remove(&actor);
                } else {
                    slots.insert(actor, next);
                }
                changed = true;
            }
            if !again {
                break;
            }
        }
        if self
            .trading_policies
            .slots
            .get(node)
            .is_some_and(BTreeMap::is_empty)
        {
            self.trading_policies.slots.remove(node);
        }
        changed
    }

    pub(in crate::world) fn merchants_changed(&mut self, actor: &str, nodes: &[&str]) {
        let Some(date) = self.modifier_date.max(self.trading_policy_date) else {
            return;
        };
        if self.trading_policy_rules.policies.is_empty() {
            return;
        }
        // 变更派驻时，同节点的其他国家也会获得或失去对应的双边加成。
        let mut affected = BTreeSet::from([actor.to_owned()]);
        for &node in nodes {
            if let Some(slots) = self.trading_policies.slots.get(node) {
                affected.extend(slots.keys().cloned());
            }
            if self.countries[actor].merchants.contains_key(node) {
                self.trading_policies
                    .slots
                    .entry(node.into())
                    .or_default()
                    .entry(actor.into())
                    .or_default();
            }
            self.review_node(node, date, None);
        }
        self.refresh_postings(Some(&affected));
    }

    /// 全查时按实际订单检查派驻和冷却，同一国家只取一次资格与旗标行。
    /// 只保留节点是否需要完整复核，首笔更新后剩余节点不再使用预判。
    fn policy_review_nodes<'g>(
        &self,
        date: GameDate,
        graph: &'g crate::TradeGraph,
    ) -> Vec<(Cow<'g, str>, bool)> {
        let orders = &self.trading_policies.slots;
        let positions = &graph.position;
        if orders.values().any(BTreeMap::is_empty)
            || orders.values().map(BTreeMap::len).sum::<usize>()
                < self.countries.keys().len().max(positions.len())
        {
            return orders
                .keys()
                .map(|node| (Cow::Owned(node.clone()), true))
                .collect();
        }

        // 只借用订单的结构，规则、冷却和国家状态均取本次世界。
        let index = orders.by_country();
        let definitions: Vec<_> = index
            .policies
            .iter()
            .map(|id| {
                self.trading_policy_rules
                    .policies
                    .get(id)
                    .filter(|def| !def.propagation)
            })
            .collect();
        let mut nodes: Vec<_> = orders
            .keys()
            .zip(&index.earliest)
            .map(|(node, until)| match positions.get_key_value(node) {
                Some((name, _)) => (
                    Cow::Borrowed(name.as_str()),
                    until.is_some_and(|d| d <= date),
                ),
                None => (Cow::Owned(node.clone()), true),
            })
            .collect();

        let mut countries = self.countries.iter().peekable();
        let mut flags = self.script_state.country_flags.iter().peekable();
        let mut land = self.owned_land.iter().peekable();
        for (tag, postings) in &index.postings {
            let country = take_country_row(&mut countries, tag);
            let playable = tag != crate::REBEL_TAG
                && take_country_row(&mut land, tag).is_some_and(|ids| !ids.is_empty());
            let row = take_country_row(&mut flags, tag);
            let has = |key: &str| row.is_some_and(|flags| flags.contains(key));
            let passes = |gate: Option<&TriggerExpr>| {
                gate.is_none_or(|expr| expr.eval_policy_flags(has) == Some(true))
            };
            let mut last = None;
            for &(node, policy) in postings {
                let (name, review) = &mut nodes[node];
                if *review {
                    continue;
                }
                if !playable || country.is_none_or(|c| !c.merchants.contains_key(&**name)) {
                    *review = true;
                    continue;
                }
                let Some(id) = policy else {
                    *review = true;
                    continue;
                };
                if last == Some(id) {
                    continue;
                }
                if definitions[id].is_some_and(|def| {
                    passes(def.potential.as_ref()) && passes(def.can_maintain.as_ref())
                }) {
                    last = Some(id);
                } else {
                    *review = true;
                }
            }
        }
        nodes
    }

    pub fn reconcile_trading_policies(&mut self, date: GameDate) {
        self.review_trading_policies(date, None);
    }

    pub(in crate::world) fn review_trading_policies(
        &mut self,
        date: GameDate,
        batch: Option<(&mut super::TradeLedger, u64)>,
    ) {
        if self.shadow_target.is_some() || self.trading_policy_rules.policies.is_empty() {
            return;
        }
        if self.trading_policy_date.is_none() {
            for (actor, country) in self.countries.iter() {
                for node in country.merchants.keys() {
                    self.trading_policies
                        .slots
                        .entry(node.clone())
                        .or_default()
                        .entry(actor.clone())
                        .or_default();
                }
            }
        }
        // 同日每笔事务都要重查维护条件。只读复核不要拆分与原世界共享的政策和外交加成表。
        if self.trading_policy_date != Some(date) {
            self.trading_policy_date = Some(date);
        }
        let affected = batch
            .as_ref()
            .and_then(|(ledger, previous)| ledger.review.as_ref()?.affected(self, date, *previous));
        let incremental = affected.is_some();
        // 节点名借自独立的只读图；复核写订单时不持有订单表，也不为每个节点复制字符串。
        let graph;
        let nodes: Vec<_> = match affected {
            Some(nodes) => nodes
                .into_iter()
                .map(|node| (Cow::Owned(node), true))
                .collect(),
            None => {
                graph = self.trade_graph.clone();
                self.policy_review_nodes(date, &graph)
            }
        };
        let mut changed = false;
        for (node, needs_review) in nodes {
            if !changed && !needs_review {
                continue;
            }
            changed |= self.review_node(&node, date, batch.as_ref().map(|(ledger, _)| &**ledger));
        }
        if changed {
            self.refresh_policy_consumers();
        }
        if let Some((ledger, _)) = batch {
            if changed {
                ledger.review = None;
            } else if incremental {
                ledger.review.as_mut().unwrap().revision = self.change_log.revision;
            } else {
                ledger.review = Some(PolicyReview::new(self, date));
            }
        }
    }

    fn refresh_policy_consumers(&mut self) {
        self.refresh_postings(None);
    }

    fn refresh_postings(&mut self, affected: Option<&BTreeSet<String>>) {
        use std::cmp::Ordering;
        let selected = |actor: &String| affected.is_none_or(|actors| actors.contains(actor));
        let mut siege = BTreeMap::<String, BTreeMap<_, _>>::new();
        let mut pairs = crate::trading_policies::PostingRows::new();
        for (node, slots) in self.trading_policies.slots.iter() {
            if affected.is_some() && !slots.keys().any(selected) {
                continue;
            }
            let posted: Vec<_> = slots
                .keys()
                .filter(|tag| self.countries[*tag].merchants.contains_key(node))
                .collect();
            for (actor, slot) in slots {
                if !selected(actor) {
                    continue;
                }
                let Some(def) = slot
                    .policy
                    .as_ref()
                    .and_then(|id| self.trading_policy_rules.policies.get(id))
                else {
                    continue;
                };
                if def.siege != Default::default() {
                    siege
                        .entry(actor.clone())
                        .or_default()
                        .insert(node.clone(), def.siege);
                }
                if def.spy_permille == 0 && def.relations_permille == 0 {
                    continue;
                }
                let mut targets = posted.iter().filter(|&&tag| tag != actor).peekable();
                if targets.peek().is_none() {
                    continue;
                }
                let row = std::sync::Arc::make_mut(pairs.entry(actor.clone()).or_default());
                for &target in targets {
                    // A pair receives the strongest matching posting of each kind.
                    let bonus = row.entry(NetworkKey::new(actor, target)).or_default();
                    bonus.0 = bonus.0.max(def.spy_permille);
                    bonus.1 = bonus.1.max(def.relations_permille);
                }
            }
        }
        let actors: BTreeSet<_> = self
            .node_siege
            .keys()
            .filter(|actor| selected(actor))
            .chain(siege.keys())
            .cloned()
            .collect();
        for actor in actors {
            if self.node_siege.get(&actor) != siege.get(&actor) {
                self.set_node_siege_modifiers(&actor, siege.remove(&actor).unwrap_or_default());
            }
        }
        let mut changes = Vec::new();
        let mut compare = |key: &NetworkKey, previous, (spy, relations)| {
            let mut modifiers = self
                .espionage
                .modifiers
                .get(key)
                .copied()
                .unwrap_or_default();
            if previous != (spy, relations) || modifiers.targeted_offence_permille != spy {
                modifiers.targeted_offence_permille = spy;
                changes.push((key.clone(), modifiers, relations));
            }
        };
        // 两表均按行动国、目标国排序。先处理已消失的旧键，相同键仍核对实际间谍加成。
        let current = &self.trading_policies.pairs;
        let selected_rows = affected
            .into_iter()
            .flatten()
            .filter_map(|actor| current.get(actor));
        let all_rows = affected
            .is_none()
            .then(|| current.values())
            .into_iter()
            .flatten();
        let mut old = selected_rows
            .chain(all_rows)
            .flat_map(|row| row.iter())
            .peekable();
        for (key, &bonus) in pairs.values().flat_map(|row| row.iter()) {
            let mut previous = (0, 0);
            while let Some(&(old_key, &value)) = old.peek() {
                match old_key.cmp(key) {
                    Ordering::Less => {
                        old.next();
                        compare(old_key, value, (0, 0));
                    }
                    Ordering::Equal => {
                        old.next();
                        previous = value;
                        break;
                    }
                    Ordering::Greater => break,
                }
            }
            compare(key, previous, bonus);
        }
        for (removed, &value) in old {
            compare(removed, value, (0, 0));
        }
        for (key, modifiers, relations) in changes {
            self.set_improve_relation_bonus(&key.actor, &key.host, relations);
            self.change_log.country(D::DIPLOMACY, &key.actor);
            self.set_spy_modifiers(key, modifiers);
        }
        if let Some(actors) = affected {
            let current = &mut self.trading_policies.pairs;
            for actor in actors {
                current.remove(actor);
            }
            current.extend(pairs);
        } else {
            self.trading_policies.pairs = pairs;
        }
    }

    pub fn capture_trading_policies(&self) -> TradingPolicySnapshot {
        if self.shadow_target.is_some() {
            return BTreeMap::new();
        }
        (*self.trading_policies.slots).clone()
    }

    /// Restore after the merchant roster and the independent propagation
    /// continuation. Never re-roll a target or apply selection-only locks.
    pub fn restore_trading_policies(
        &mut self,
        saved: TradingPolicySnapshot,
        date: GameDate,
    ) -> Result<(), Error> {
        if self.shadow_target.is_some() {
            return Err(Error::InvalidState);
        }
        if self.trading_policy_rules.policies.is_empty() {
            return if saved.is_empty() {
                Ok(())
            } else {
                Err(Error::InvalidState)
            };
        }
        let mut candidate = self.clone();
        *candidate.trading_policies.slots = saved;
        candidate.trading_policy_date = Some(date);
        for (node, slots) in candidate.trading_policies.slots.iter() {
            if !self.trade_graph.nodes().contains_key(node) || slots.is_empty() {
                return Err(Error::InvalidState);
            }
            let mut occupied = BTreeSet::new();
            for (actor, slot) in slots {
                let country = self.country(actor).ok_or(Error::InvalidState)?;
                if slot.cooldown_until.is_some_and(|until| {
                    until <= date
                        || Some(until)
                            > date.checked_add_months(self.trading_policy_rules.cooldown_months)
                }) || (!country.merchants.contains_key(node) && slot.cooldown_until.is_none())
                {
                    return Err(Error::InvalidState);
                }
                if let Some(id) = &slot.policy {
                    let def = self
                        .trading_policy_rules
                        .policies
                        .get(id)
                        .ok_or(Error::InvalidState)?;
                    if (def.unique && !occupied.insert(id))
                        || !country.merchants.contains_key(node)
                        || !candidate.maintains_policy(actor, node, date, def, None)
                    {
                        return Err(Error::InvalidState);
                    }
                }
                candidate.change_log.country(D::TRADE, actor);
            }
        }
        for (actor, country) in self.countries.iter() {
            for node in country.merchants.keys() {
                if candidate.trading_policy_slot(actor, node).is_none()
                    || candidate
                        .policy_def(actor, node)
                        .is_some_and(|p| p.propagation)
                        != self.trade_propagation(actor, node).is_some()
                {
                    return Err(Error::InvalidState);
                }
            }
        }
        candidate.refresh_policy_consumers();
        *self = candidate;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/trade/policies.rs"]
mod tests;
