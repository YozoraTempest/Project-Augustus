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
mod tests {
    use super::*;
    use crate::{
        script::{CompareOp, Metric, ScopeRef, ScriptCatalog, TriggerExpr as T},
        world::trade::test_fixtures::military_rules,
        *,
    };

    fn day() -> GameDate {
        GameDate::new(1500, 1, 1).unwrap()
    }
    fn share(value: i64) -> T {
        T::Scope(
            ScopeRef::From,
            Box::new(T::Compare(
                Metric::TradeShare(ScopeRef::Root),
                CompareOp::Ge,
                value,
            )),
        )
    }
    fn rules() -> TradingPolicyRules {
        let mut rules = TradingPolicyRules {
            cooldown_months: 12,
            propagation_unit_days: 8,
            scores: TradingPolicyScores {
                profit: 9000,
                relations: 5000,
                spy: 5000,
                ..Default::default()
            },
            ..Default::default()
        };
        let unlocked = Some(T::Not(Box::new(T::HasCountryFlag("locked".into()))));
        let threshold = |n| {
            Some(T::Or(vec![
                T::HasGovernmentAttribute("free_improve_inland_routes".into()),
                share(n),
            ]))
        };
        for (id, bonus) in [("maximize_profit", 50), ("maximize_profit_upgraded", 100)] {
            rules.policies.insert(
                id.into(),
                TradingPolicyDef {
                    no_cooldown: true,
                    power_permille: bonus,
                    ..Default::default()
                },
            );
        }
        rules
            .upgrades
            .insert("maximize_profit".into(), "maximize_profit_upgraded".into());
        for (id, bonus) in [("hostile_trading", 250), ("hostile_trading_upgraded", 330)] {
            rules.policies.insert(
                id.into(),
                TradingPolicyDef {
                    can_select: unlocked.clone(),
                    spy_permille: bonus,
                    ..Default::default()
                },
            );
        }
        for (id, bonus) in [
            ("establish_communities", 150),
            ("establish_communities_upgraded", 200),
        ] {
            rules.policies.insert(
                id.into(),
                TradingPolicyDef {
                    relations_permille: bonus,
                    ..Default::default()
                },
            );
        }
        for (id, bonus) in [
            ("improve_inland_routes", 100),
            ("improve_inland_routes_upgraded", 150),
        ] {
            rules.policies.insert(
                id.into(),
                TradingPolicyDef {
                    can_select: threshold(500),
                    can_maintain: threshold(400),
                    siege: NodeSiegeModifiers {
                        artillery_levels: 1,
                        siege_ability_permille: bonus,
                    },
                    ..Default::default()
                },
            );
        }
        rules.policies.insert(
            "propagate_religion".into(),
            TradingPolicyDef {
                unique: true,
                propagation: true,
                can_select: unlocked,
                can_maintain: Some(share(350)),
                ..Default::default()
            },
        );
        rules
    }

    fn market(owned: u32, rules: TradingPolicyRules) -> World {
        let mut catalog = ScriptCatalog::default();
        let rule = catalog
            .faith_rules
            .propagate_religion
            .get_or_insert_default();
        rule.factor = Money::ONE;
        rule.base_conversion_speed = Money::TWO;
        let countries = [
            ("AAA", 1, "sky", "bay"),
            ("BBB", 100, "leaf", "bay"),
            ("CCC", 101, "sky", "hill"),
        ]
        .map(|(tag, id, faith, node)| {
            let mut c = Country::new(tag);
            c.capital = Some(id);
            c.mercantilism_milli = 0;
            c.religion = Some(faith.into());
            c.merchants.insert(node.into(), MerchantAssignment::Collect);
            c
        });
        let provinces = (1..=101)
            .map(|id| {
                let mut p = Province::new(ProvinceKind::Land);
                p.owner = Some(
                    if id == 101 {
                        "CCC"
                    } else if id <= owned {
                        "AAA"
                    } else {
                        "BBB"
                    }
                    .into(),
                );
                p.controller = p.owner.clone();
                p.religion = Some(if id <= owned { "sky" } else { "leaf" }.into());
                p.development = Development {
                    tax: Some(1),
                    production: Some(1),
                    manpower: Some(1),
                };
                (id, p)
            })
            .collect();
        World::new(countries, provinces, 1..=101, [], military_rules(), [])
            .unwrap()
            .with_trade_graph(
                TradeGraph::new(
                    [
                        (
                            "bay".into(),
                            TradeNode {
                                members: (1..=100).collect(),
                                ..Default::default()
                            },
                        ),
                        (
                            "hill".into(),
                            TradeNode {
                                members: [101].into(),
                                ..Default::default()
                            },
                        ),
                    ]
                    .into(),
                )
                .unwrap(),
            )
            .with_economy_rules(EconomyRules {
                base_merchants: 1,
                merchant_power: Money::ZERO,
                ..Default::default()
            })
            .with_visibility_map([(1, 100), (1, 101), (100, 101)], BTreeMap::new())
            .with_religion_rules(ReligionRules {
                faiths: ["sky", "leaf"]
                    .map(|id| {
                        (
                            id.into(),
                            Faith {
                                group: id.into(),
                                ..Default::default()
                            },
                        )
                    })
                    .into(),
                ..Default::default()
            })
            .with_trade_company_rules(TradeCompanyRules {
                ordinary: AutonomyCurve::default(),
                regions: [("shore".into(), [1, 100].into())].into(),
                ..Default::default()
            })
            .with_script_catalog(catalog)
            .with_trading_policy_rules(rules, day())
    }

    #[test]
    fn trade_policy_same_day_rechecks_flags_without_detaching_unchanged_orders() {
        let mut rules = rules();
        rules.default_policy = Some("maximize_profit".into());
        rules.policies.get_mut("hostile_trading").unwrap().potential =
            Some(T::Not(Box::new(T::HasCountryFlag("disabled".into()))));
        let mut w = market(50, rules);
        w.set_trading_policy("AAA", "bay", "hostile_trading", day(), true)
            .unwrap();
        let published = w.clone();
        w.reconcile_trading_policies(day());
        assert!(std::ptr::eq(
            &*w.trading_policies,
            &*published.trading_policies
        ));

        w = w.with_initial_country_flags([("AAA".into(), ["disabled".into()].into())].into());
        w.reconcile_trading_policies(day());
        let pair = NetworkKey::new("AAA", "BBB");
        assert_eq!(w.trading_policy("AAA", "bay"), Some("maximize_profit"));
        assert_eq!(
            w.spy_rate_breakdown(&pair)
                .modifiers
                .targeted_offence_permille,
            0
        );
        assert_eq!(
            published.trading_policy("AAA", "bay"),
            Some("hostile_trading")
        );
        assert_eq!(
            published
                .spy_rate_breakdown(&pair)
                .modifiers
                .targeted_offence_permille,
            250
        );
    }

    #[test]
    fn trade_policy_ai_keeps_human_orders_and_the_best_existing_policy() {
        let mut rules = rules();
        rules.default_policy = Some("maximize_profit".into());
        let mut w = market(50, rules);
        let actors = ["AAA".to_owned(), "BBB".to_owned()];
        let run = |world: &mut World| {
            world.direct_domestic_batch(
                &actors,
                &["AAA"],
                day(),
                day(),
                super::super::TradeLedger::default(),
                None,
            )
        };
        run(&mut w);
        assert_eq!(w.trading_policy("AAA", "bay"), Some("maximize_profit"));
        assert_eq!(
            w.trading_policy("BBB", "bay"),
            Some("maximize_profit_upgraded")
        );
        let state = w.capture_trading_policies();
        run(&mut w);
        assert_eq!(state, w.capture_trading_policies());
    }

    #[test]
    fn trade_profit_replaces_node_power_without_self_qualification_or_cooldown_reset() {
        let mut rules = rules();
        rules
            .policies
            .get_mut("maximize_profit_upgraded")
            .unwrap()
            .can_select = Some(share(500));
        let mut short = market(49, rules.clone());
        assert_eq!(
            short.set_trading_policy("AAA", "bay", "maximize_profit_upgraded", day(), true),
            Err(Error::CannotSelect)
        );
        let mut w = market(50, rules);
        let power = |w: &World| w.trade_projection().nodes["bay"].powers["AAA"];
        assert_eq!(power(&w), Money::from(50));
        w.set_trading_policy("AAA", "bay", "maximize_profit", day(), true)
            .unwrap();
        assert_eq!(power(&w), Money::new(525, 1));
        w.set_trading_policy("AAA", "bay", "maximize_profit_upgraded", day(), true)
            .unwrap();
        assert_eq!(power(&w), Money::from(55));
        assert!(w.has_trading_policy("AAA", "bay", "maximize_profit", true));
        assert!(!w.has_trading_policy("AAA", "bay", "maximize_profit", false));
        w.set_trading_policy("AAA", "bay", "hostile_trading", day(), true)
            .unwrap();
        w.set_trading_policy("AAA", "bay", "maximize_profit", day(), true)
            .unwrap();
        let end = day().checked_add_months(12).unwrap();
        assert_eq!(
            w.quote_trading_policy(
                "AAA",
                "bay",
                "establish_communities",
                end.previous_day().unwrap()
            ),
            Err(Error::Cooldown(end))
        );
        w.set_trading_policy("AAA", "bay", "establish_communities", end, true)
            .unwrap();
        assert_eq!(power(&w), Money::from(50));
    }

    #[test]
    fn trade_postings_target_only_shared_merchants_and_restore_diplomacy() {
        let base = market(50, rules());
        let ab = NetworkKey::new("AAA", "BBB");
        let ac = NetworkKey::new("AAA", "CCC");
        for (id, bonus) in [("hostile_trading", 250), ("hostile_trading_upgraded", 330)] {
            let mut w = base.clone();
            w.set_trading_policy("AAA", "bay", id, day(), true).unwrap();
            w = w.with_initial_country_flags([("AAA".into(), ["locked".into()].into())].into());
            w.reconcile_trading_policies(day());
            assert_eq!(
                w.spy_rate_breakdown(&ab)
                    .modifiers
                    .targeted_offence_permille,
                bonus
            );
            assert_eq!(
                w.spy_rate_breakdown(&ac)
                    .modifiers
                    .targeted_offence_permille,
                0
            );
            w.set_merchant("BBB", "bay".into(), None).unwrap();
            assert_eq!(
                w.spy_rate_breakdown(&ab)
                    .modifiers
                    .targeted_offence_permille,
                0
            );
        }
        for (id, amount) in [
            ("establish_communities", 3450),
            ("establish_communities_upgraded", 3600),
        ] {
            let mut w = base.clone();
            w.set_trading_policy("AAA", "bay", id, day(), true).unwrap();
            let saved = w.capture_trading_policies();
            let mut w = base.clone();
            w.restore_trading_policies(saved, day()).unwrap();
            for target in ["BBB", "CCC"] {
                w.execute(
                    Command::SendImproveRelations {
                        actor: "AAA".into(),
                        target: target.into(),
                    },
                    day(),
                )
                .unwrap();
            }
            let tick = |w: &mut World, month| {
                Simulation::new(
                    day()
                        .checked_add_months(month)
                        .unwrap()
                        .previous_day()
                        .unwrap(),
                )
                .advance_days(w, 1, None)
            };
            let before = w.opinion_milli("BBB", "AAA").unwrap();
            let third = w.opinion_milli("CCC", "AAA").unwrap();
            tick(&mut w, 1);
            assert_eq!(w.opinion_milli("BBB", "AAA"), Some(before + amount));
            assert_eq!(w.opinion_milli("CCC", "AAA"), Some(third + 3000));
            w.set_merchant("AAA", "bay".into(), None).unwrap();
            tick(&mut w, 2);
            assert_eq!(w.opinion_milli("BBB", "AAA"), Some(before + amount + 3000));
        }
    }

    #[test]
    fn trade_routes_distinguish_selection_from_maintenance_and_release_siege_on_recall() {
        for (id, ability) in [
            ("improve_inland_routes", 100),
            ("improve_inland_routes_upgraded", 150),
        ] {
            let mut w = market(50, rules());
            w.set_trading_policy("AAA", "bay", id, day(), true).unwrap();
            for province in 41..=50 {
                w.transfer_debug_province(province, "BBB", false, day(), None);
            }
            w.reconcile_trading_policies(day());
            let siege = w.siege_context(Some("AAA"), 100, 10000);
            assert_eq!(
                (siege.artillery_cap, siege.siege_ability_permille),
                (6, ability)
            );
            assert_eq!(w.siege_context(Some("AAA"), 101, 10000).artillery_cap, 5);
            w.transfer_debug_province(40, "BBB", false, day(), None);
            w.reconcile_trading_policies(day());
            assert_eq!(w.siege_context(Some("AAA"), 100, 10000).artillery_cap, 5);
            let mut w = market(49, rules());
            assert_eq!(
                w.quote_trading_policy("AAA", "bay", id, day()),
                Err(Error::CannotSelect)
            );
            w = w.with_estate_access(
                [("AAA".into(), ["free_improve_inland_routes".into()].into())].into(),
                BTreeMap::new(),
            );
            w.set_trading_policy("AAA", "bay", id, day(), true).unwrap();
            assert_eq!(w.siege_context(Some("AAA"), 100, 10000).artillery_cap, 6);
            w.set_merchant("AAA", "bay".into(), None).unwrap();
            assert_eq!(w.siege_context(Some("AAA"), 100, 10000).artillery_cap, 5);
        }
    }

    #[test]
    fn trade_propagation_reserves_one_node_and_converts_only_for_the_new_holder() {
        let mut w = market(50, rules());
        let id = "propagate_religion";
        let opening = w.clone();
        let expected = w.trading_policy_quote("AAA", "bay", id, day()).unwrap();
        w.execute(
            Command::SetTradingPolicy {
                country: "AAA".into(),
                expected,
            },
            day(),
        )
        .unwrap();
        let restored = SavedGame::capture(&w, &Simulation::new(day()), "AAA")
            .restore(&opening)
            .unwrap()
            .world;
        assert_eq!(
            restored.capture_trading_policies(),
            w.capture_trading_policies()
        );
        assert_eq!(
            restored.capture_trade_propagation(),
            w.capture_trade_propagation()
        );
        assert_eq!(
            w.set_trading_policy("BBB", "bay", id, day(), true),
            Err(Error::Occupied)
        );
        let mut forced = w.clone().with_economy_rules(EconomyRules {
            base_merchants: 0,
            ..Default::default()
        });
        forced.recall_excess_merchants(["AAA".into()].into());
        assert!(forced.trade_propagation("AAA", "bay").is_none());
        forced
            .set_trading_policy("BBB", "bay", id, day(), true)
            .unwrap();
        let mut converted = w.clone();
        converted
            .change_state_religion("AAA", "leaf", day(), FaithChangeOrigin::Manual, None)
            .unwrap();
        assert!(converted.trading_policy("AAA", "bay").is_none());
        converted
            .set_trading_policy("BBB", "bay", id, day(), true)
            .unwrap();
        w.set_merchant("AAA", "bay".into(), None).unwrap();
        assert!(w.trade_propagation("AAA", "bay").is_none());
        w.set_trading_policy("BBB", "bay", id, day(), true).unwrap();
        let target = w
            .trade_propagation("BBB", "bay")
            .unwrap()
            .target
            .clone()
            .unwrap();
        assert_eq!(
            w.province(target.province).unwrap().religion.as_deref(),
            Some("sky")
        );
        w.advance_conversions(target.task.completes_on);
        assert_eq!(
            w.province(target.province).unwrap().religion.as_deref(),
            Some("leaf")
        );
    }
}
