// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    GameDate,
    mission::*,
    script::{
        Evaluator, MAX_SCOPE_DEPTH, ScopeContext, ScopeRef, ScopeTarget, TriBool, TriggerExpr,
        TriggerSupport,
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// Borrow only root tags for one immutable planning batch. None means unrestricted.
/// An AND needs every term, but an OR is bounded only if every arm is bounded.
fn mission_tags<'a>(
    expr: &'a TriggerExpr,
    dlcs: &BTreeSet<String>,
    depth: u8,
) -> Option<Vec<&'a str>> {
    use TriggerExpr::*;
    if depth > MAX_SCOPE_DEPTH {
        return Some(Vec::new());
    }
    let child = |term: &'a TriggerExpr| mission_tags(term, dlcs, depth + 1);
    match expr {
        Tag(tag) => Some(vec![tag]),
        Always(false) | Unsupported => Some(Vec::new()),
        HasDlc(name) if !dlcs.contains(name) => Some(Vec::new()),
        Not(term) if matches!(term.as_ref(), HasDlc(name) if dlcs.contains(name)) => {
            Some(Vec::new())
        }
        And(terms) => terms.iter().filter_map(child).min_by_key(Vec::len),
        Or(terms) => {
            let mut tags = Vec::new();
            for term in terms {
                tags.extend(child(term)?);
            }
            Some(tags)
        }
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct MissionSeriesPlan<'a> {
    common: BTreeSet<usize>,
    tagged: BTreeMap<&'a str, BTreeSet<usize>>,
}

impl<'a> MissionSeriesPlan<'a> {
    pub(super) fn new(world: &'a World) -> Self {
        let mut plan = Self::default();
        let dlcs = &world.script_catalog().enabled_dlcs;
        for (index, series) in world.mission_catalog().series.iter().enumerate() {
            // Overrides bypass potential. Non-AI series can displace an AI node.
            if !World::is_revolution_mission_series(&series.id)
                && let Some(tags) = mission_tags(&series.potential, dlcs, 0)
            {
                for tag in tags {
                    plan.tagged.entry(tag).or_default().insert(index);
                }
            } else {
                plan.common.insert(index);
            }
        }
        plan
    }

    fn indices(&self, tag: &str) -> impl Iterator<Item = usize> {
        static EMPTY: BTreeSet<usize> = BTreeSet::new();
        self.common
            .union(self.tagged.get(tag).unwrap_or(&EMPTY))
            .copied()
    }
}

// Only precompute a ranking if a winning, unlocked mission will read it
// before any short circuit. All other expressions keep lazy evaluation.
pub(super) fn starts_with_trade_rank(world: &World, tag: &str, m: &MissionDef) -> bool {
    use TriggerExpr::*;
    let mut expr = &m.trigger;
    if let Scope(ScopeRef::HomeTradeNode, body) = expr {
        if world.main_trade_node(tag).is_none() {
            return false;
        }
        expr = body;
    }
    if let And(terms) | Or(terms) = expr {
        return matches!(
            terms.first(),
            Some(HighestValueTradeNode | StrongestInHighestNode)
        );
    }
    matches!(expr, HighestValueTradeNode | StrongestInHighestNode)
}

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
        let catalog = self.world.mission_catalog();
        self.assemble_series(tag, depth, 0..catalog.series.len(), catalog)
    }

    fn assemble_series<'c>(
        &self,
        tag: &str,
        depth: u8,
        indices: impl Iterator<Item = usize>,
        catalog: &'c MissionCatalog,
    ) -> BTreeMap<(u8, u16), (&'c MissionSeriesDef, &'c MissionDef)> {
        let mut slots = BTreeMap::new();
        if !self.world.is_playable_country(tag) {
            return slots;
        }
        let root = ScopeContext::country(tag);
        for index in indices {
            let series = &catalog.series[index];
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

    fn mission_lock(&self, tag: &str, m: &MissionDef) -> Option<MissionStatus> {
        let state = self.world.missions();
        use MissionStatus::*;
        if state.contains(tag, &m.id) {
            Some(Completed)
        } else if !m.required_missions.iter().all(|id| state.contains(tag, id)) {
            Some(Locked(MissionLock::Prerequisite))
        } else if m.trigger.support_status() == TriggerSupport::Blocked {
            Some(Locked(MissionLock::Blocked))
        } else {
            None
        }
    }

    fn mission_conditions(&self, tag: &str, root: &ScopeContext, m: &MissionDef) -> MissionStatus {
        self.mission_lock(tag, m)
            .unwrap_or_else(|| match self.eval_tri(root, &m.trigger) {
                TriBool::True => MissionStatus::Available,
                TriBool::False => MissionStatus::Locked(MissionLock::Condition),
                TriBool::Unknown => MissionStatus::Locked(MissionLock::Unknown),
            })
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

    pub(super) fn ai_mission_nodes(
        &self,
        tag: &str,
        plan: &MissionSeriesPlan<'_>,
    ) -> Vec<&'a MissionDef> {
        let discovery = std::cell::OnceCell::new();
        let mut gates = *self;
        gates.discovery = Some(&discovery);
        gates
            .assemble_series(tag, 0, plan.indices(tag), self.world.mission_catalog())
            .into_values()
            .filter(|(series, m)| series.ai && self.mission_lock(tag, m).is_none())
            .map(|(_, m)| m)
            .collect()
    }

    /// Only filter conditions here. AI executes each reward once against the live world.
    pub(super) fn ai_mission_candidates(&self, tag: &str, nodes: &[&MissionDef]) -> Vec<String> {
        let root = ScopeContext::country(tag);
        nodes
            .iter()
            .filter(|m| self.eval_bool(&root, &m.trigger))
            .map(|m| m.id.clone())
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

#[cfg(test)]
#[path = "../../tests/unit/world/missions.rs"]
mod tests;
