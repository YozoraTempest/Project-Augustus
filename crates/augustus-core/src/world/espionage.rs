// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DiplomatTask, DirtyDomains, GameDate, REBEL_TAG, SpyAssignment, SpyMission, World,
    espionage::{
        AssignmentRow, EspionageSnapshot, NetworkKey, NetworkRow, SpyError, SpyModifiers,
        SpyNetwork, SpyRateBreakdown, SpyRules,
    },
};
use std::collections::BTreeMap;

impl World {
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

    /// Server-side calculation. Do not project counterintelligence assignments to other seats.
    pub fn spy_rate_breakdown(&self, key: &NetworkKey) -> SpyRateBreakdown {
        let counter = self
            .spy_slot(&key.host, &key.actor, SpyMission::Counterespionage)
            .is_some();
        self.espionage.rules.rates(
            self.espionage
                .modifiers
                .get(key)
                .copied()
                .unwrap_or_default(),
            counter,
        )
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
            self.change_log.country(DirtyDomains::DIPLOMACY, &key.actor);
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
        if !self.spy_pair_exists(actor, target) {
            return Err(SpyError::InvalidTarget);
        }
        let sight = self.visibility_for(Some(actor));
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
        let slot = self
            .diplomacy
            .diplomat_pool(actor)
            .available_slot(date, self.diplomat_capacity(actor))
            .ok_or(SpyError::NoDiplomat)?;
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
            self.espionage.networks.entry(key).or_default();
        }
        self.change_log.country(DirtyDomains::DIPLOMACY, actor);
        Ok(slot)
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
        self.change_log.country(DirtyDomains::DIPLOMACY, actor);
    }

    pub(super) fn settle_monthly_espionage(&mut self, date: GameDate) {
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
        let keys: Vec<_> = self.espionage.networks.keys().cloned().collect();
        for key in keys {
            if !self.spy_pair_exists(&key.actor, &key.host) {
                self.espionage.networks.remove(&key);
                self.change_log.country(DirtyDomains::DIPLOMACY, &key.actor);
                continue;
            }
            let slot = self.spy_slot(&key.actor, &key.host, SpyMission::BuildSpyNetwork);
            let active = slot.map(|_| self.spy_rate_breakdown(&key));
            if self.espionage.settle(&key, date, active) {
                let arrival = self
                    .diplomat_return_date(&key.actor, &key.host, date)
                    .unwrap_or(date);
                self.return_spy(
                    &key.actor,
                    slot.expect("only active networks are discovered"),
                    arrival,
                );
            }
            self.change_log.country(DirtyDomains::DIPLOMACY, &key.actor);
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
        self.diplomacy.diplomats = pools;
        self.espionage.networks = networks;
        self.espionage.streams = snapshot.streams;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::trade::test_fixtures::military_rules;
    use crate::{Command, Country, Province, ProvinceKind, Simulation, SpyMission::*};

    fn day(month: u8) -> GameDate {
        GameDate::new(1500, month, 1).unwrap()
    }

    fn month_start(world: &mut World, month: u8) {
        Simulation::new(day(month).previous_day().unwrap()).advance_days(world, 1, None);
    }

    fn world() -> World {
        let tags = ["AAA", "BBB", "CCC"];
        let provinces = (1..)
            .zip(tags)
            .map(|(id, tag)| {
                let mut p = Province::new(ProvinceKind::Land);
                p.owner = Some(tag.into());
                p.controller = p.owner.clone();
                p.development.tax = Some(1);
                p.development.production = Some(1);
                p.development.manpower = Some(1);
                (id, p)
            })
            .collect();
        World::new(
            tags.map(Country::new),
            provinces,
            [1, 2, 3],
            [],
            military_rules(),
            [],
        )
        .unwrap()
        .with_visibility_map([(1, 2), (1, 3), (2, 3)], BTreeMap::new())
    }

    #[test]
    fn postings_share_slots_and_only_modify_the_directed_network() {
        let mut w = world();
        let ab = NetworkKey::new("AAA", "BBB");
        let ac = NetworkKey::new("AAA", "CCC");
        let ba = NetworkKey::new("BBB", "AAA");
        let cb = NetworkKey::new("CCC", "BBB");
        w.start_spy_mission("BBB", "AAA", Counterespionage, day(1))
            .unwrap();
        for key in [&ac, &cb, &ba, &ab] {
            w.start_spy_mission(&key.actor, &key.host, BuildSpyNetwork, day(1))
                .unwrap();
        }
        assert_eq!(
            w.start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(1)),
            Err(SpyError::Duplicate)
        );
        assert!(
            !w.quote_diplomatic_action(
                "AAA",
                "BBB",
                crate::DiplomaticAction::SendImproveRelations,
                day(1)
            )
            .allowed
        );
        w.set_spy_modifiers(
            ab.clone(),
            SpyModifiers {
                targeted_offence_permille: 250,
                ..Default::default()
            },
        );
        let base = w.spy_rate_breakdown(&ac);
        assert!(w.spy_rate_breakdown(&ab).monthly_discovery_ppm > base.monthly_discovery_ppm);
        month_start(&mut w, 2);
        assert_eq!(w.spy_network(&ab).balance_milli, 1125);
        for key in [&ba, &cb, &ac] {
            assert_eq!(w.spy_rate_breakdown(key), base);
            assert_eq!(w.spy_network(key).balance_milli, 1500);
        }
        w.recall_spy_mission("BBB", "AAA", Counterespionage, day(2))
            .unwrap();
        assert_eq!(w.spy_rate_breakdown(&ab).growth_micro, 1_875_000);
        w.set_spy_modifiers(
            ab.clone(),
            SpyModifiers {
                targeted_offence_permille: 330,
                ..Default::default()
            },
        );
        month_start(&mut w, 3);
        assert_eq!(w.spy_network(&ab).balance_milli, 3120);
        let arrival = w
            .recall_spy_mission("AAA", "BBB", BuildSpyNetwork, day(3))
            .unwrap();
        assert_eq!(w.spy_network(&ab).balance_milli, 3120);
        assert_eq!(
            w.start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(3)),
            Err(SpyError::NoDiplomat)
        );
        month_start(&mut w, 4);
        assert_eq!(w.spy_network(&ab).balance_milli, 2120);
        assert!(arrival < day(4));
        w.start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(4))
            .unwrap();
        w.set_spy_modifiers(
            ab.clone(),
            SpyModifiers {
                targeted_offence_permille: 1,
                ..Default::default()
            },
        );
        month_start(&mut w, 5);
        assert_eq!(w.spy_network(&ab).remainder_micro, 500);
        month_start(&mut w, 6);
        assert_eq!(w.spy_network(&ab).balance_milli, 5123);
        w.adjust_spy_network(&ab, -10_000).unwrap();
        assert_eq!(w.spy_network(&ab).balance_milli, 0);
    }

    #[test]
    fn discovery_replays_after_spending_and_failed_detection_does_not_shift_loss() {
        let rules = SpyRules {
            monthly_discovery_ppm: 1_000_000,
            ..Default::default()
        };
        let mut w = world().with_spy_rules(rules);
        // Advance both streams before saving, so resetting either on load changes the replay.
        w.start_spy_mission("BBB", "CCC", BuildSpyNetwork, day(1))
            .unwrap();
        w.adjust_spy_network(&NetworkKey::new("BBB", "CCC"), 50_000)
            .unwrap();
        let ab = NetworkKey::new("AAA", "BBB");
        let ac = NetworkKey::new("AAA", "CCC");
        w.start_spy_mission("AAA", "CCC", BuildSpyNetwork, day(1))
            .unwrap();
        w.adjust_spy_network(&ac, 23_500).unwrap();
        month_start(&mut w, 2);
        assert_eq!(w.spy_network(&ac).balance_milli, 25_000);
        w.adjust_spy_network(&ac, 100_000).unwrap();
        assert_eq!(
            w.spend_spy_network(&ac, 100_001),
            Err(SpyError::InsufficientBalance)
        );
        w.spend_spy_network(&ac, 20_000).unwrap();
        assert_eq!(w.spy_network(&ac).balance_milli, 80_000);
        let cb = NetworkKey::new("CCC", "BBB");
        w.start_spy_mission("CCC", "BBB", BuildSpyNetwork, day(2))
            .unwrap();
        w.adjust_spy_network(&cb, 60_000).unwrap();
        let snapshot = serde_json::to_vec(&w.capture_espionage()).unwrap();
        let diplomacy = serde_json::to_vec(w.diplomacy()).unwrap();
        let mut restored = world()
            .with_spy_rules(rules)
            .with_diplomacy(serde_json::from_slice(&diplomacy).unwrap());
        restored
            .restore_espionage(serde_json::from_slice(&snapshot).unwrap(), day(2))
            .unwrap();
        for _ in 0..10 {
            let _ = w.spy_rate_breakdown(&ac);
        }
        assert_eq!(
            serde_json::to_vec(&w.capture_espionage()).unwrap(),
            snapshot
        );
        let mut extra = w.clone();
        extra
            .start_spy_mission("AAA", "BBB", BuildSpyNetwork, day(2))
            .unwrap();
        extra.adjust_spy_network(&ab, 30_000).unwrap();
        extra.set_spy_modifiers(
            ab.clone(),
            SpyModifiers {
                defence_permille: -999,
                ..Default::default()
            },
        );
        for run in [&mut w, &mut restored, &mut extra] {
            month_start(run, 3);
        }
        assert_eq!(extra.spy_network(&ab).balance_milli, 31_500);
        assert_eq!(extra.spy_network(&ac), w.spy_network(&ac));
        assert_eq!(extra.spy_network(&cb), w.spy_network(&cb));
        assert_eq!(
            serde_json::to_vec(&restored.capture_espionage()).unwrap(),
            serde_json::to_vec(&w.capture_espionage()).unwrap()
        );
        let after = w.spy_network(&ac).balance_milli;
        assert!((51_500..=71_500).contains(&after));
        let until = GameDate::new(1501, 3, 1).unwrap();
        assert_eq!(
            w.start_spy_mission("AAA", "CCC", BuildSpyNetwork, until.previous_day().unwrap()),
            Err(SpyError::Blocked(until))
        );
        assert!(
            matches!(w.diplomacy().diplomat_pool("AAA").tasks()[0], DiplomatTask::Returning { arrives_on } if arrives_on > day(3))
        );
        w.spend_spy_network(&ac, 1000).unwrap();
        month_start(&mut w, 4);
        assert_eq!(w.spy_network(&ac).balance_milli, after - 2000);
        w.start_spy_mission("AAA", "CCC", BuildSpyNetwork, until)
            .unwrap();
        let mut invalid = w.capture_espionage();
        invalid.networks.push(invalid.networks[0].clone());
        assert_eq!(
            w.restore_espionage(invalid, until),
            Err(SpyError::InvalidState)
        );
        assert_eq!(w.spy_network(&ac).balance_milli, after - 2000);
    }

    #[test]
    fn diplomacy_improvement_follows_the_posting_and_updates_only_the_observer() {
        let mut w = world();
        for (actor, target) in [("AAA", "BBB"), ("AAA", "CCC"), ("BBB", "AAA")] {
            w.execute(
                Command::SendImproveRelations {
                    actor: actor.into(),
                    target: target.into(),
                },
                day(1),
            )
            .unwrap();
        }
        w.set_improve_relation_bonus("AAA", "BBB", 200);
        month_start(&mut w, 2);
        assert_eq!(w.opinion_milli("BBB", "AAA"), Some(3600));
        assert_eq!(w.opinion_milli("AAA", "BBB"), Some(3000));
        assert_eq!(w.opinion_milli("CCC", "AAA"), Some(3000));
        assert_eq!(w.opinion_milli("AAA", "CCC"), Some(0));
        w.set_improve_relation_bonus("AAA", "BBB", 0);
        month_start(&mut w, 3);
        assert_eq!(w.opinion_milli("BBB", "AAA"), Some(6600));
    }
}
