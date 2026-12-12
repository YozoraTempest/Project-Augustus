// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    GameDate,
    mission::*,
    script::{Evaluator, MAX_SCOPE_DEPTH, ScopeContext, ScopeTarget, TriBool, TriggerSupport},
};
use std::collections::BTreeMap;

impl World {
    pub fn with_mission_catalog(mut self, catalog: MissionCatalog) -> Self {
        self.mission_catalog = catalog.into();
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
    fn assembled(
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
            if self.evaluate(&root, &series.potential, depth) != TriBool::True {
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
    pub(crate) fn has_mission(&self, tag: &str, id: &str, depth: u8) -> TriBool {
        if depth > MAX_SCOPE_DEPTH {
            return TriBool::Unknown;
        }
        self.assembled(tag, depth)
            .values()
            .any(|(_, m)| m.id == id)
            .into()
    }
    fn mission_status(&self, tag: &str, root: &ScopeContext, m: &MissionDef) -> MissionStatus {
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
    pub(crate) fn mission_available(&self, tag: &str, id: &str) -> bool {
        let Some(m) = self.world.mission_catalog().missions.get(id) else {
            return false;
        };
        self.assembled(tag, 0)
            .get(&(m.slot, m.position))
            .is_some_and(|(_, node)| node.id == id)
            && self.mission_status(tag, &ScopeContext::country(tag), m) == MissionStatus::Available
    }
    pub fn mission_tree(&self, tag: &str) -> Vec<MissionNode<'a>> {
        let root = ScopeContext::country(tag);
        self.assembled(tag, 0)
            .into_values()
            .map(|(series, m)| {
                let status = self.mission_status(tag, &root, m);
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
