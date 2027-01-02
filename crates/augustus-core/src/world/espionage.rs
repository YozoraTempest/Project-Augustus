// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DiplomatTask, DirtyDomains, GameDate, ModifierKey, REBEL_TAG, SpyAssignment, SpyMission, World,
    espionage::{
        AssignmentRow, EspionageSnapshot, NetworkKey, NetworkRow, SpyError, SpyModifiers,
        SpyNetwork, SpyRateBreakdown, SpyRules,
    },
};
use std::collections::BTreeMap;

impl World {
    pub(crate) fn covert_revision(&self, actor: &str) -> u64 {
        self.espionage
            .revisions
            .get(actor)
            .copied()
            .unwrap_or_default()
    }

    pub(in crate::world) fn invalidate_covert_quotes(&mut self, actor: &str) {
        let value = self.espionage.revisions.entry(actor.into()).or_default();
        *value = value.wrapping_add(1);
        self.change_log.country(
            DirtyDomains::DIPLOMACY | DirtyDomains::MILITARY | DirtyDomains::MONARCH_PWR,
            actor,
        );
    }

    pub fn with_spy_rules(mut self, rules: SpyRules) -> Self {
        self.espionage.rules = rules;
        self
    }

    /// Replace the effective contributions for one pair, e.g. on merchant reassignment.
    pub fn set_spy_modifiers(&mut self, key: NetworkKey, modifiers: SpyModifiers) {
        if modifiers == SpyModifiers::default() {
            self.espionage.modifiers.remove(&key);
        } else {
            self.espionage.modifiers.insert(key, modifiers);
        }
    }

    pub fn spy_network(&self, key: &NetworkKey) -> SpyNetwork {
        self.espionage
            .networks
            .get(key)
            .copied()
            .unwrap_or_default()
    }

    fn spy_slot(&self, actor: &str, target: &str, mission: SpyMission) -> Option<usize> {
        self.diplomacy
            .diplomats
            .get(actor)?
            .spy_slot(target, mission)
    }

    /// 按 `&NetworkKey` 的方向合并行动国进攻、驻在国防御与双边加成，返回 `SpyRateBreakdown`。
    /// 双边已有非零宿敌加成时只计该值。反间谍派驻仅供服务端结算。
    pub fn spy_rate_breakdown(&self, key: &NetworkKey) -> SpyRateBreakdown {
        let counter = self
            .spy_slot(&key.host, &key.actor, SpyMission::Counterespionage)
            .is_some();
        let mut modifiers = self
            .espionage
            .modifiers
            .get(key)
            .copied()
            .unwrap_or_default();
        let combine = |pair: i32, rate: i64| {
            rate.saturating_add(i64::from(pair))
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        };
        modifiers.offence_permille = combine(
            modifiers.offence_permille,
            self.country_rate(&key.actor, ModifierKey::SpyOffence),
        );
        modifiers.defence_permille = combine(
            modifiers.defence_permille,
            self.country_rate(&key.host, ModifierKey::GlobalSpyDefence),
        );
        if modifiers.rival_permille == 0 && self.diplomacy.rival(&key.actor, &key.host) {
            modifiers.rival_permille = self.espionage.rules.rival_offence_permille;
        }
        let effect = self.espionage.rules.distance_effect_permille;
        if effect != 0
            && modifiers.distance_penalty_permille == 0
            && let Some(from) = self.country(&key.actor).and_then(|c| c.capital)
            && let Some(to) = self.country(&key.host).and_then(|c| c.capital)
            && let Some(distance) = self.envoy_distance_milli(from, to)
        {
            let penalty = (distance / 1000) * u128::from(effect) / 1000;
            modifiers.distance_penalty_permille = i32::try_from(penalty).unwrap_or(i32::MAX);
        }
        self.espionage.rules.rates(modifiers, counter)
    }

    fn spy_pair_exists(&self, actor: &str, host: &str) -> bool {
        actor != host
            && [actor, host]
                .into_iter()
                .all(|tag| tag != REBEL_TAG && self.owned_land.contains_key(tag))
    }

    /// Script changes use the same bounds as growth and discovery, without a posting.
    pub fn adjust_spy_network(
        &mut self,
        key: &NetworkKey,
        delta_milli: i32,
    ) -> Result<(), SpyError> {
        if !self.spy_pair_exists(&key.actor, &key.host) {
            return Err(SpyError::InvalidTarget);
        }
        let mut network = self.spy_network(key);
        network.change(i64::from(delta_milli) * 1000);
        if network != self.spy_network(key) {
            self.espionage.networks.insert(key.clone(), network);
            self.invalidate_covert_quotes(&key.actor);
        }
        Ok(())
    }

    pub fn spend_spy_network(&mut self, key: &NetworkKey, cost_milli: u32) -> Result<(), SpyError> {
        if self.spy_network(key).balance_milli < cost_milli {
            return Err(SpyError::InsufficientBalance);
        }
        self.adjust_spy_network(key, -(cost_milli as i32))
    }

    pub fn start_spy_mission(
        &mut self,
        actor: &str,
        target: &str,
        mission: SpyMission,
        date: GameDate,
    ) -> Result<usize, SpyError> {
        let sight = self.visibility_for(Some(actor));
        let slot = self.check_spy_assignment(actor, target, mission, date, &sight)?;
        self.diplomacy
            .diplomats
            .entry(actor.into())
            .or_default()
            .assign_spy(
                slot,
                SpyAssignment {
                    mission,
                    target: target.into(),
                    started_on: date,
                },
            );
        if mission == SpyMission::BuildSpyNetwork {
            self.espionage
                .networks
                .entry(NetworkKey::new(actor, target))
                .or_default();
        }
        self.invalidate_covert_quotes(actor);
        Ok(slot)
    }

    fn check_spy_assignment(
        &self,
        actor: &str,
        target: &str,
        mission: SpyMission,
        date: GameDate,
        sight: &[u8],
    ) -> Result<usize, SpyError> {
        if !self.spy_pair_exists(actor, target) {
            return Err(SpyError::InvalidTarget);
        }
        if !self
            .owned_land_provinces(target)
            .any(|id| sight.get(id as usize).is_some_and(|v| *v > 0))
        {
            return Err(SpyError::InvalidTarget);
        }
        if self.spy_slot(actor, target, mission).is_some() {
            return Err(SpyError::Duplicate);
        }
        let key = NetworkKey::new(actor, target);
        if mission == SpyMission::BuildSpyNetwork
            && let Some(until) = self
                .spy_network(&key)
                .blocked_until
                .filter(|&until| date < until)
        {
            return Err(SpyError::Blocked(until));
        }
        self.diplomacy
            .diplomat_pool(actor)
            .available_slot(date, self.diplomat_capacity(actor))
            .ok_or(SpyError::NoDiplomat)
    }

    pub fn recall_spy_mission(
        &mut self,
        actor: &str,
        target: &str,
        mission: SpyMission,
        date: GameDate,
    ) -> Result<GameDate, SpyError> {
        let slot = self
            .spy_slot(actor, target, mission)
            .ok_or(SpyError::NotAssigned)?;
        let arrives_on = self
            .diplomat_return_date(actor, target, date)
            .ok_or(SpyError::Calendar)?;
        self.return_spy(actor, slot, arrives_on);
        Ok(arrives_on)
    }

    fn return_spy(&mut self, actor: &str, slot: usize, arrives_on: GameDate) {
        self.diplomacy
            .diplomats
            .get_mut(actor)
            .expect("assigned diplomat")
            .assign(slot, DiplomatTask::Returning { arrives_on });
        self.invalidate_covert_quotes(actor);
    }

    fn recall_invalid_spies(&mut self, date: GameDate) {
        let mut ended = Vec::new();
        for (actor, pool) in &self.diplomacy.diplomats {
            for (&slot, task) in pool.spy_tasks() {
                if !self.spy_pair_exists(actor, &task.target) {
                    let arrival = self
                        .diplomat_return_date(actor, &task.target, date)
                        .unwrap_or(date);
                    ended.push((actor.clone(), slot, arrival));
                }
            }
        }
        for (actor, slot, arrival) in ended {
            self.return_spy(&actor, slot, arrival);
        }
    }

    fn remove_spy_network(&mut self, key: &NetworkKey) {
        self.espionage.networks.remove(key);
        self.invalidate_covert_quotes(&key.actor);
    }

    pub(crate) fn reconcile_spy_targets(&mut self, date: GameDate) {
        if !std::mem::take(&mut self.spy_targets_need_review) {
            return;
        }
        self.recall_invalid_spies(date);
        let invalid: Vec<_> = self
            .espionage
            .networks
            .keys()
            .filter(|key| !self.spy_pair_exists(&key.actor, &key.host))
            .cloned()
            .collect();
        for key in invalid {
            self.remove_spy_network(&key);
        }
        let revoked: Vec<_> = self
            .espionage
            .privileges
            .keys()
            .filter(|tag| !self.owned_land.contains_key(*tag))
            .cloned()
            .collect();
        for tag in revoked {
            self.espionage.privileges.remove(&tag);
            self.invalidate_covert_quotes(&tag);
        }
        self.end_invalidated_operations(date);
        if !self.diplomacy.transferred_subjects.is_empty() {
            self.diplomacy.transferred_subjects.clear();
        }
    }

    pub(super) fn settle_monthly_espionage(&mut self, date: GameDate) {
        self.recall_invalid_spies(date);
        let keys: Vec<_> = self.espionage.networks.keys().cloned().collect();
        for key in keys {
            if !self.spy_pair_exists(&key.actor, &key.host) {
                self.remove_spy_network(&key);
                continue;
            }
            let slot = self.spy_slot(&key.actor, &key.host, SpyMission::BuildSpyNetwork);
            let active = slot.map(|_| self.spy_rate_breakdown(&key));
            if self.espionage.settle(&key, date, active) {
                self.add_named_opinion(&key.host, &key.actor, "caught_spy", date, date, None);
                let until = date.checked_add_months(self.diplomacy_rules.covert.spy_months);
                self.espionage
                    .networks
                    .get_mut(&key)
                    .unwrap()
                    .discovered_until = until;
                self.invalidate_covert_quotes(&key.host);
                let arrival = self
                    .diplomat_return_date(&key.actor, &key.host, date)
                    .unwrap_or(date);
                self.return_spy(
                    &key.actor,
                    slot.expect("only active networks are discovered"),
                    arrival,
                );
            }
            self.invalidate_covert_quotes(&key.actor);
        }
    }

    fn founded(&self, tag: &str) -> Option<GameDate> {
        self.country(tag)?
            .dynamic_meta
            .as_ref()
            .map(|meta| meta.founded_on)
    }

    /// Private save domain. Public postings (including returns) stay in diplomacy.
    pub fn capture_espionage(&self) -> EspionageSnapshot {
        let networks = self
            .espionage
            .networks
            .iter()
            .map(|(key, &network)| NetworkRow {
                key: key.clone(),
                actor_founded: self.founded(&key.actor),
                host_founded: self.founded(&key.host),
                network,
            })
            .collect();
        let mut assignments = Vec::new();
        for (actor, pool) in &self.diplomacy.diplomats {
            for (&slot, task) in pool.spy_tasks() {
                assignments.push(AssignmentRow {
                    actor: actor.clone(),
                    actor_founded: self.founded(actor),
                    target_founded: self.founded(&task.target),
                    slot,
                    assignment: task.clone(),
                });
            }
        }
        EspionageSnapshot {
            serial: self.espionage.serial,
            revisions: self.espionage.revisions.clone(),
            operations: self.espionage.operations.values().cloned().collect(),
            privileges: self.espionage.privileges.clone(),
            networks,
            assignments,
            streams: self.espionage.streams.clone(),
        }
    }

    /// Restore after country and public diplomat restoration. Reject inconsistent rows atomically.
    pub fn restore_espionage(
        &mut self,
        snapshot: EspionageSnapshot,
        date: GameDate,
    ) -> Result<(), SpyError> {
        let mut networks = BTreeMap::new();
        for row in snapshot.networks {
            let key = row.key;
            if !self.spy_pair_exists(&key.actor, &key.host)
                || self.founded(&key.actor) != row.actor_founded
                || self.founded(&key.host) != row.host_founded
                || !row.network.valid(date)
                || row.network.discovered_until.is_some_and(|until| {
                    row.network.last_settled.is_none_or(|last| {
                        until <= last
                            || last
                                .checked_add_months(self.diplomacy_rules.covert.spy_months)
                                .is_none_or(|max| until > max)
                    })
                })
                || networks.insert(key, row.network).is_some()
            {
                return Err(SpyError::InvalidState);
            }
        }
        let mut pools = self.diplomacy.diplomats.clone();
        for pool in pools.values_mut() {
            pool.spy_tasks.clear();
        }
        for row in snapshot.assignments {
            let task = row.assignment;
            let pool = pools.entry(row.actor.clone()).or_default();
            if !self.spy_pair_exists(&row.actor, &task.target)
                || task.started_on > date
                || self.founded(&row.actor) != row.actor_founded
                || self.founded(&task.target) != row.target_founded
                || !matches!(pool.tasks().get(row.slot), Some(DiplomatTask::Idle))
                || pool.spy_tasks().contains_key(&row.slot)
                || pool.spy_slot(&task.target, task.mission).is_some()
                || (task.mission == SpyMission::BuildSpyNetwork
                    && networks
                        .get(&NetworkKey::new(&row.actor, &task.target))
                        .is_none_or(|n| n.blocked(date)))
            {
                return Err(SpyError::InvalidState);
            }
            pool.assign_spy(row.slot, task);
        }
        let mut operations = BTreeMap::new();
        let mut modifiers = std::collections::BTreeSet::new();
        for op in snapshot.operations {
            if let crate::espionage::CovertEffect::Modifier(id) = &op.effect
                && !modifiers.insert((op.target.clone(), id.clone()))
            {
                return Err(SpyError::InvalidState);
            }
            if op.id == 0
                || op.id > snapshot.serial
                || op.started_on > date
                || op.expires_on <= date
                || !self.valid_covert_operation(&op)
                || operations.insert(op.id, op).is_some()
            {
                return Err(SpyError::InvalidState);
            }
        }
        if snapshot
            .privileges
            .keys()
            .any(|tag| !self.owned_land.contains_key(tag))
        {
            return Err(SpyError::InvalidState);
        }
        if snapshot
            .revisions
            .keys()
            .any(|tag| self.country(tag).is_none())
        {
            return Err(SpyError::InvalidState);
        }
        self.espionage.revisions = snapshot.revisions;
        self.espionage.operations = operations;
        self.espionage.privileges = snapshot.privileges;
        self.espionage.serial = snapshot.serial;
        self.diplomacy.diplomats = pools;
        self.espionage.networks = networks;
        self.espionage.streams = snapshot.streams;
        Ok(())
    }
}

mod actions;
mod ai;
mod passives;
mod scripted;
#[cfg(test)]
#[path = "../../tests/unit/world/espionage.rs"]
mod tests;
mod vision;
