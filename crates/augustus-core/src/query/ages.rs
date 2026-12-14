// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    AgeError, ModifierKey, ModifierValue,
    script::{Evaluator, ScopeContext},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgesOverview {
    pub current_age: String,
    pub transition_started_on: Option<GameDate>,
    pub remaining_months: Option<u16>,
    pub absolutism_active: bool,
    pub absolutism_milli: u32,
    pub max_absolutism: u32,
    pub splendor: u32,
    pub monthly_splendor: MonthlySplendor,
    pub golden_age_until: Option<GameDate>,
    pub has_had_golden_age: bool,
    pub can_start_golden_age: bool,
    pub golden_age_error: Option<String>,
    pub objectives: Vec<AgeObjectiveRow>,
    pub ability_cost: u32,
    pub abilities: Vec<AgeAbilityRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthlySplendor {
    pub base: i32,
    pub objectives: i32,
    pub modifiers: i32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeObjectiveRow {
    pub id: String,
    pub allowed: bool,
    pub completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeAbilityRow {
    pub id: String,
    pub unlocked: bool,
    pub can_unlock: bool,
    pub error: Option<String>,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
}

impl View<'_> {
    pub(super) fn ages_overview(&self, tag: &str) -> AgesOverview {
        let w = self.world;
        let ages = w.ages();
        let rules = w.age_rules();
        let current = rules.definitions.iter().find(|a| a.id == ages.current_age);
        let empty = Default::default();
        let state = ages.countries.get(tag).unwrap_or(&empty);
        let eval = Evaluator::new(w, self.date, None);
        let scope = ScopeContext::country(tag);
        let remaining_months = ages.transition_started_on.map(|start| {
            let months = (i32::from(self.date.year()) - i32::from(start.year())) * 12
                + i32::from(self.date.month())
                - i32::from(start.month());
            i32::from(rules.usher_in_months)
                .saturating_sub(months.max(0))
                .max(0) as u16
        });
        let objectives = current
            .into_iter()
            .flat_map(|a| &a.objectives)
            .map(|o| AgeObjectiveRow {
                id: o.id.clone(),
                allowed: eval.eval_bool(&scope, &o.allow),
                completed: state.completed_objectives.contains(&o.id),
            })
            .collect();
        let abilities = current
            .into_iter()
            .flat_map(|a| &a.abilities)
            .map(|a| {
                let unlocked = state.abilities.contains(&a.id);
                let error = if unlocked {
                    Some(AgeError::AlreadyUnlocked)
                } else if state.splendor < rules.ability_cost {
                    Some(AgeError::InsufficientSplendor)
                } else if !eval.eval_bool(&scope, &a.allow) {
                    Some(AgeError::NotAllowed)
                } else {
                    None
                };
                AgeAbilityRow {
                    id: a.id.clone(),
                    unlocked,
                    can_unlock: error.is_none(),
                    error: error.map(|e| e.error_code().to_owned()),
                    modifiers: a.modifiers.clone(),
                }
            })
            .collect();
        let completed = state.completed_objectives.len();
        let golden_error = if state.has_had_golden_age {
            Some(AgeError::GoldenAgeUsed)
        } else if completed < 3 {
            Some(AgeError::InsufficientObjectives)
        } else {
            None
        };
        let base = rules.base_monthly_splendor;
        let contribution = rules
            .objective_monthly_splendor
            .saturating_mul(completed as i32);
        let modifiers = w
            .country_modifier_breakdown(tag, ModifierKey::MonthlySplendor)
            .and_then(|m| i32::try_from(m.flat_total.trunc()).ok())
            .unwrap_or_default();
        AgesOverview {
            current_age: ages.current_age.clone(),
            transition_started_on: ages.transition_started_on,
            remaining_months,
            absolutism_active: w.is_absolutism_active(),
            absolutism_milli: w.country(tag).unwrap().absolutism_milli,
            max_absolutism: w.max_absolutism(tag),
            splendor: state.splendor,
            monthly_splendor: MonthlySplendor {
                base,
                objectives: contribution,
                modifiers,
                total: base
                    .saturating_add(contribution)
                    .saturating_add(modifiers)
                    .max(0) as u32,
            },
            golden_age_until: state.golden_age_until,
            has_had_golden_age: state.has_had_golden_age,
            can_start_golden_age: golden_error.is_none(),
            golden_age_error: golden_error.map(|e| e.error_code().to_owned()),
            objectives,
            ability_cost: rules.ability_cost,
            abilities,
        }
    }
}
