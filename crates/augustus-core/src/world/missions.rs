// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    GameDate,
    mission::*,
    script::{Evaluator, ScopeContext, ScopeTarget, TriBool, TriggerSupport},
};
use std::collections::BTreeMap;

impl World {
    /// Both the full tree and single-slot query evaluate current potential on
    /// demand. Leave completed IDs intact, including displaced prerequisites.
    pub fn swap_non_generic_missions(&mut self, tag: &str) {
        if self.is_playable_country(tag) {
            self.change_log.country(crate::DirtyDomains::MISSIONS, tag);
        }
    }
    pub fn with_mission_catalog(mut self, catalog: MissionCatalog) -> Self {
        self.mission_catalog = crate::script::IndexedMissions::new(catalog).into();
        self
    }
    pub fn mission_catalog(&self) -> &MissionCatalog {
        &self.mission_catalog
    }
    pub fn missions(&self) -> &MissionState {
        &self.missions
    }
    pub fn country_mission_tree(&self, tag: &str, date: GameDate) -> Vec<MissionNode<'_>> {
        Evaluator::new(self, date, None).mission_tree(tag)
    }
    pub fn mission_highlight_provinces(
        &self,
        tag: &str,
        mission_id: &str,
        date: GameDate,
    ) -> Vec<u32> {
        let mut eval = Evaluator::new(self, date, None);
        let discovery = std::cell::OnceCell::new();
        eval.discovery = Some(&discovery);
        let Some(expr) = self
            .mission_catalog
            .missions
            .get(mission_id)
            .and_then(|m| m.provinces_to_highlight.as_ref())
        else {
            return vec![];
        };
        if eval.has_mission(tag, mission_id, 0) != TriBool::True {
            return vec![];
        }
        let root = ScopeContext::country(tag);
        self.active_land()
            .filter(|&p| {
                root.enter(ScopeTarget::Province(p))
                    .is_some_and(|c| eval.eval_bool(&c, expr))
            })
            .collect()
    }
}

impl<'a> Evaluator<'a> {
    // Only evaluate series gates here. A node trigger may itself query tree membership.
    pub(crate) fn assembled(
        &self,
        tag: &str,
        depth: u8,
    ) -> BTreeMap<(u8, u16), (&'a MissionSeriesDef, &'a MissionDef)> {
        let mut slots = BTreeMap::new();
        if !self.world.is_playable_country(tag) {
            return slots;
        }
        let catalog = self.world.mission_catalog();
        let root = ScopeContext::country(tag);
        for series in &catalog.series {
            if !self
                .world
                .revolution_mission_series(tag, &series.id)
                .unwrap_or_else(|| self.evaluate(&root, &series.potential, depth) == TriBool::True)
            {
                continue;
            }
            for id in &series.mission_ids {
                let def = &catalog.missions[id];
                let key = (def.slot, def.position);
                if !series.generic || !slots.contains_key(&key) {
                    slots.insert(key, (series, def));
                }
            }
        }
        slots
    }

    /// Chooses the winning (series index, mission index) for one slot in catalog order.
    pub(crate) fn mission_slot_winner(
        &self,
        tag: &str,
        depth: u8,
        candidates: &[(usize, usize)],
    ) -> Option<(usize, usize)> {
        let catalog = self.world.mission_catalog();
        let root = ScopeContext::country(tag);
        let mut winner = None;
        for group in candidates.chunk_by(|a, b| a.0 == b.0) {
            let series = &catalog.series[group[0].0];
            if (winner.is_none() || !series.generic)
                && self
                    .world
                    .revolution_mission_series(tag, &series.id)
                    .unwrap_or_else(|| {
                        self.evaluate(&root, &series.potential, depth) == TriBool::True
                    })
            {
                winner = Some(if series.generic {
                    group[0]
                } else {
                    group[group.len() - 1]
                });
            }
        }
        winner
    }

    fn mission_conditions(&self, tag: &str, root: &ScopeContext, m: &MissionDef) -> MissionStatus {
        let state = self.world.missions();
        use MissionStatus::*;
        if state.contains(tag, &m.id) {
            Completed
        } else if !m.required_missions.iter().all(|id| state.contains(tag, id)) {
            Locked(MissionLock::Prerequisite)
        } else if m.trigger.support_status() == TriggerSupport::Blocked {
            Locked(MissionLock::Blocked)
        } else {
            match self.eval_tri(root, &m.trigger) {
                TriBool::True => Available,
                TriBool::False => Locked(MissionLock::Condition),
                TriBool::Unknown => Locked(MissionLock::Unknown),
            }
        }
    }
    pub(crate) fn mission_eligible(&self, tag: &str, id: &str) -> bool {
        let Some(m) = self.world.mission_catalog().missions.get(id) else {
            return false;
        };
        self.assembled(tag, 0)
            .get(&(m.slot, m.position))
            .is_some_and(|(_, node)| node.id == id)
            && self.mission_conditions(tag, &ScopeContext::country(tag), m)
                == MissionStatus::Available
    }

    /// Only filter conditions here. AI executes each reward once against the live world.
    pub(super) fn ai_mission_candidates(&self, tag: &str) -> Vec<String> {
        let root = ScopeContext::country(tag);
        self.assembled(tag, 0)
            .into_values()
            .filter(|(series, m)| {
                series.ai && self.mission_conditions(tag, &root, m) == MissionStatus::Available
            })
            .map(|(_, m)| m.id.clone())
            .collect()
    }

    pub fn mission_tree(&self, tag: &str) -> Vec<MissionNode<'a>> {
        let root = ScopeContext::country(tag);
        self.assembled(tag, 0)
            .into_values()
            .map(|(series, m)| {
                let mut status = self.mission_conditions(tag, &root, m);
                if status == MissionStatus::Available && !self.mission_reward_available(tag, m) {
                    status = MissionStatus::Locked(MissionLock::Blocked);
                }
                MissionNode {
                    mission_id: &m.id,
                    slot: m.slot,
                    position: m.position,
                    ai: series.ai,
                    status,
                    required_missions: &m.required_missions,
                }
            })
            .collect()
    }
}
