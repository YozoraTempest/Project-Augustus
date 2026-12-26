// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    ModifierKey, ModifierValue,
    script::{Evaluator, ScopeContext},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisastersOverview {
    pub active: Option<ActiveDisasterRow>,
    pub candidates: Vec<DisasterCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveDisasterRow {
    pub id: String,
    pub started_on: GameDate,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub can_end: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisasterCandidate {
    pub id: String,
    pub progress_milli: u32,
    pub can_start: bool,
    pub can_stop: bool,
    pub monthly_milli: i32,
    pub contributions: Vec<DisasterContribution>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisasterContribution {
    /// Index in progress or down_progress, absent for default decay.
    pub rule_index: Option<usize>,
    pub monthly_milli: i32,
}

impl View<'_> {
    pub(super) fn disasters_overview(&self, tag: &str) -> DisastersOverview {
        let w = self.world;
        let state = w.disasters();
        let rules = &w.disaster_rules().definitions;
        let eval = Evaluator::new(w, self.date, None);
        let scope = ScopeContext::country(tag);
        let active = state.active.get(tag).map(|a| {
            let def = rules.iter().find(|d| d.id == a.id);
            ActiveDisasterRow {
                id: a.id.clone(),
                started_on: a.started_on,
                modifiers: def.map(|d| d.modifiers.clone()).unwrap_or_default(),
                can_end: def.is_some_and(|d| {
                    w.revolution_disaster(tag, d, self.date)
                        .map_or_else(|| eval.eval_bool(&scope, &d.can_end), |r| r.can_end)
                }),
            }
        });
        let progress = state.progress.get(tag);
        let candidates = rules
            .iter()
            .map(|d| (d, w.revolution_disaster(tag, d, self.date)))
            .filter(|(d, route)| {
                route
                    .as_ref()
                    .map_or_else(|| eval.eval_bool(&scope, &d.potential), |r| r.potential)
            })
            .map(|(d, route)| {
                let progress_milli = progress
                    .and_then(|p| p.get(&d.id))
                    .copied()
                    .unwrap_or_default()
                    .min(100_000);
                let can_start = route
                    .as_ref()
                    .map_or_else(|| eval.eval_bool(&scope, &d.can_start), |r| r.can_start);
                let can_stop = route
                    .as_ref()
                    .map_or_else(|| eval.eval_bool(&scope, &d.can_stop), |r| r.can_stop);
                let mut contributions = Vec::new();
                let monthly_milli =
                    if active.is_some() || can_stop || (!can_start && progress_milli == 0) {
                        0
                    } else if can_start && let Some(r) = route {
                        let delta = r.monthly();
                        contributions.extend(r.contributions.into_iter().map(
                            |(index, monthly_milli)| DisasterContribution {
                                rule_index: Some(index),
                                monthly_milli,
                            },
                        ));
                        delta
                    } else if !can_start && d.down_progress.is_empty() {
                        contributions.push(DisasterContribution {
                            rule_index: None,
                            monthly_milli: -1000,
                        });
                        -1000
                    } else {
                        let rules = if can_start {
                            &d.progress
                        } else {
                            &d.down_progress
                        };
                        let signed = |value: i32| {
                            if can_start {
                                value
                            } else {
                                value.saturating_neg()
                            }
                        };
                        for (index, rule) in rules.iter().enumerate() {
                            if eval.eval_bool(&scope, &rule.trigger) {
                                contributions.push(DisasterContribution {
                                    rule_index: Some(index),
                                    monthly_milli: signed(rule.monthly_milli),
                                });
                            }
                        }
                        signed(eval.eval_disaster_progress_milli(&scope, rules).max(0))
                    };
                DisasterCandidate {
                    id: d.id.clone(),
                    progress_milli,
                    can_start,
                    can_stop,
                    monthly_milli,
                    contributions,
                }
            })
            .collect();
        DisastersOverview { active, candidates }
    }
}
