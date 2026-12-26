// SPDX-License-Identifier: GPL-3.0-only

use crate::revolution_types::Progress;
use crate::script::TriggerExpr;
use crate::{
    GameDate, World,
    script::{Evaluator, ScopeContext, ScopeTarget},
};
use std::collections::BTreeMap;

pub type ProvinceCondition = fn(&World, u32, u32, GameDate) -> bool;

impl World {
    // Bind only the conditions which require a province FROM, a revolution
    // identity or a completed neighbour. Weight ordering is still the script's.
    pub fn with_revolution_weight_facts(
        mut self,
        conditions: BTreeMap<usize, ProvinceCondition>,
    ) -> Self {
        self.revolution.weight_facts = conditions;
        self
    }
    pub fn revolution_neighbor(&self, id: u32) -> bool {
        self.land_neighbors(id).is_some_and(|neighbors| {
            neighbors
                .keys()
                .any(|&p| self.revolution_progress(p) == Progress::COMPLETE)
        })
    }
    pub fn revolution_over_sea(&self, id: u32) -> bool {
        !self.revolution_neighbor(id)
            && self.port_sea(id).is_some_and(|sea| {
                self.map_contacts(sea)
                    .iter()
                    .any(|&p| self.revolution_progress(p) == Progress::COMPLETE)
            })
    }
    pub fn revolution_ally(&self, tag: &str) -> bool {
        self.revolution_target()
            .is_some_and(|t| self.diplomacy().allied(&t.tag, tag))
    }
    pub fn revolution_culture_group(&self, id: u32) -> Option<&str> {
        self.script_culture_group(self.province(id)?.culture.as_deref()?)
    }
    pub fn revolution_religion_group(&self, id: u32) -> Option<&str> {
        self.script_faith_group(self.province(id)?.religion.as_deref()?)
    }
    pub fn revolution_continent(&self, id: u32) -> Option<&str> {
        self.script_geography.get(&id)?.continent.as_deref()
    }
}

impl World {
    pub fn revolution_weights(&self, source: u32, date: GameDate) -> BTreeMap<u32, u64> {
        let eval = Evaluator::new(self, date, None);
        let mut weights = self.revolution.weights.clone();
        self.active_land()
            .filter_map(|id| {
                if id == source {
                    return None;
                }
                let owner = self.province_owner(id)?.tag();
                let controller = self.provinces[&id].controller.as_deref().unwrap_or(owner);
                if self.is_revolutionary(controller) != Some(true)
                    && (self
                        .script_state
                        .country_modifiers
                        .get(owner)
                        .is_some_and(|ms| {
                            ms.iter()
                                .any(|m| m.id == "no_revolution_here_country_dummy")
                        })
                        || self
                            .script_state
                            .province_modifiers
                            .get(&id)
                            .is_some_and(|ms| {
                                ms.iter().any(|m| m.id == "no_revolution_here_dummy")
                            }))
                {
                    return None;
                }
                let mut scope = ScopeContext::new(ScopeTarget::Province(id));
                scope.from = ScopeTarget::Province(source);
                for (&index, condition) in &self.revolution.weight_facts {
                    weights.modifiers[index].trigger =
                        TriggerExpr::Always(condition(self, id, source, date));
                }
                let weight = eval.eval_weight_milli(&scope, &weights);
                (weight > 0).then_some((id, weight))
            })
            .collect()
    }
}
