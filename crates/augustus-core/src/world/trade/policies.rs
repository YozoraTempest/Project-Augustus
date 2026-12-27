// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    DirtyDomains as D, GameDate, TradingPolicyDef, TradingPolicyError as Error, TradingPolicyRules,
    TradingPolicySlot, TradingPolicySnapshot,
    espionage::NetworkKey,
    script::{Evaluator, TriBool, TriggerExpr},
};
use std::collections::{BTreeMap, BTreeSet};

impl World {
    pub fn with_trading_policy_rules(mut self, rules: TradingPolicyRules, date: GameDate) -> Self {
        self.trading_policy_rules = rules.into();
        self.reconcile_trading_policies(date);
        self
    }

    pub fn trading_policy_rules(&self) -> &TradingPolicyRules {
        &self.trading_policy_rules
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

    pub(crate) fn active_in_trade_node(&self, actor: &str, node: &str) -> bool {
        self.country(actor)
            .is_some_and(|c| c.merchants.contains_key(node))
            || self.owns_trade_node_member(actor, &self.trade_graph.nodes()[node])
            || self
                .protecting_fleets(node)
                .any(|(_, fleet)| fleet.country == actor)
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
        self.trading_policies.date = Some(date);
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
        self.review_node(node, date);
        self.refresh_policy_consumers();
        Ok(())
    }

    fn maintains_policy(
        &self,
        actor: &str,
        node: &str,
        date: GameDate,
        def: &TradingPolicyDef,
    ) -> bool {
        self.is_playable_country(actor)
            && (!def.propagation || self.trade_propagation(actor, node).is_some())
            && self.policy_gate(actor, node, date, &def.potential)
            && self.policy_gate(actor, node, date, &def.can_maintain)
    }

    /// Settle in stable order. Each posting can fall back only once, even if
    /// another country's fallback changes the denominator again.
    fn review_node(&mut self, node: &str, date: GameDate) -> bool {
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
                            .is_some_and(|def| self.maintains_policy(tag, node, date, def));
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
        let Some(date) = self.modifier_date.max(self.trading_policies.date) else {
            return;
        };
        if self.trading_policy_rules.policies.is_empty() {
            return;
        }
        for &node in nodes {
            if self.countries[actor].merchants.contains_key(node) {
                self.trading_policies
                    .slots
                    .entry(node.into())
                    .or_default()
                    .entry(actor.into())
                    .or_default();
            }
            self.review_node(node, date);
        }
        self.refresh_policy_consumers();
    }

    pub fn reconcile_trading_policies(&mut self, date: GameDate) {
        if self.shadow_target.is_some() || self.trading_policy_rules.policies.is_empty() {
            return;
        }
        if self.trading_policies.date.is_none() {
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
        if self.trading_policies.date != Some(date) {
            self.trading_policies.date = Some(date);
        }
        let nodes: Vec<_> = self.trading_policies.slots.keys().cloned().collect();
        let mut changed = false;
        for node in nodes {
            changed |= self.review_node(&node, date);
        }
        if changed {
            self.refresh_policy_consumers();
        }
    }

    fn refresh_policy_consumers(&mut self) {
        let mut siege = BTreeMap::<String, BTreeMap<_, _>>::new();
        let mut pairs = BTreeMap::<NetworkKey, (i32, i32)>::new();
        for (node, slots) in &self.trading_policies.slots {
            let posted: Vec<_> = slots
                .keys()
                .filter(|tag| self.countries[*tag].merchants.contains_key(node))
                .collect();
            for (actor, slot) in slots {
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
                for &target in posted.iter().filter(|&&tag| tag != actor) {
                    // A pair receives the strongest matching posting of each kind.
                    let bonus = pairs.entry(NetworkKey::new(actor, target)).or_default();
                    bonus.0 = bonus.0.max(def.spy_permille);
                    bonus.1 = bonus.1.max(def.relations_permille);
                }
            }
        }
        let actors: BTreeSet<_> = self
            .node_siege
            .keys()
            .chain(siege.keys())
            .cloned()
            .collect();
        for actor in actors {
            if self.node_siege.get(&actor) != siege.get(&actor) {
                self.set_node_siege_modifiers(&actor, siege.remove(&actor).unwrap_or_default());
            }
        }
        let keys: BTreeSet<_> = self
            .trading_policies
            .pairs
            .keys()
            .chain(pairs.keys())
            .collect();
        let mut changes = Vec::new();
        for key in keys {
            let (spy, relations) = pairs.get(key).copied().unwrap_or_default();
            let mut modifiers = self
                .espionage
                .modifiers
                .get(key)
                .copied()
                .unwrap_or_default();
            let previous = self
                .trading_policies
                .pairs
                .get(key)
                .copied()
                .unwrap_or_default();
            if previous != (spy, relations) || modifiers.targeted_offence_permille != spy {
                modifiers.targeted_offence_permille = spy;
                changes.push((key.clone(), modifiers, relations));
            }
        }
        for (key, modifiers, relations) in changes {
            self.set_improve_relation_bonus(&key.actor, &key.host, relations);
            self.change_log.country(D::DIPLOMACY, &key.actor);
            self.set_spy_modifiers(key, modifiers);
        }
        self.trading_policies.pairs = pairs;
    }

    pub fn capture_trading_policies(&self) -> TradingPolicySnapshot {
        if self.shadow_target.is_some() {
            return BTreeMap::new();
        }
        self.trading_policies.slots.clone()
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
        candidate.trading_policies.slots = saved;
        candidate.trading_policies.date = Some(date);
        for (node, slots) in &candidate.trading_policies.slots {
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
                        || !candidate.maintains_policy(actor, node, date, def)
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
