// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    AgeError, ModifierKey, ModifierValue,
    revolution_types::{EffectiveAuthority, MilliPoints},
    script::{CompareOp, Evaluator, Metric, ScopeContext, ScopeRef, ScopeTarget, TriggerExpr},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgesOverview {
    pub current_age: String,
    pub transition_started_on: Option<GameDate>,
    pub remaining_months: Option<u16>,
    pub absolutism_active: bool,
    pub absolutism_milli: u32,
    pub max_absolutism: u32,
    /// 仅控制席位可见的革命热情（当前值，上限），两项均为千分点。
    pub revolutionary_zeal: Option<(MilliPoints, MilliPoints)>,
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
    pub progress_current: i64,
    pub progress_required: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeAbilityRow {
    pub id: String,
    pub unlocked: bool,
    pub can_unlock: bool,
    pub error: Option<String>,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
}

fn threshold(op: CompareOp, required: i64) -> Option<i64> {
    match op {
        CompareOp::Ge if required > 0 => Some(required),
        CompareOp::Gt if required >= 0 => required.checked_add(1),
        _ => None,
    }
}

fn count(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn objective_progress(
    eval: &Evaluator<'_>,
    scope: &ScopeContext,
    condition: &TriggerExpr,
) -> Option<(i64, i64)> {
    use TriggerExpr::*;
    let world = eval.world;
    let ScopeTarget::Country(tag) = &scope.current else {
        return None;
    };
    let province_scope = |id| scope.enter(ScopeTarget::Province(id));
    let subject_scopes = || {
        world
            .diplomacy()
            .subjects
            .iter()
            .filter(|(_, subject)| subject.overlord == *tag)
            .filter_map(|(tag, _)| scope.enter(ScopeTarget::Country(tag.clone())))
    };
    let owned_scopes = || world.owned_land_provinces(tag).filter_map(province_scope);
    match condition {
        ScriptDescription(_, body) | HiddenTrigger(body) => objective_progress(eval, scope, body),
        And(terms) => {
            let mut progress = terms
                .iter()
                .filter_map(|term| objective_progress(eval, scope, term));
            let single = progress.next()?;
            progress.next().is_none().then_some(single)
        }
        CalcTrueIf { amount, terms } => {
            let matched = match terms.as_slice() {
                [AllOwnedProvince(body)] => owned_scopes()
                    .filter(|province| eval.eval_bool(province, body))
                    .count(),
                [AllSubjectCountry(body)] => subject_scopes()
                    .filter(|subject| eval.eval_bool(subject, body))
                    .count(),
                _ => terms
                    .iter()
                    .filter(|term| eval.eval_bool(scope, term))
                    .count(),
            };
            Some((count(matched), threshold(CompareOp::Ge, count(*amount))?))
        }
        NumOfOwnedProvincesWith { value, body } => Some((
            count(owned_scopes().filter(|p| eval.eval_bool(p, body)).count()),
            threshold(CompareOp::Ge, count(*value))?,
        )),
        AllStateProvince(body) => {
            let mut matching = 0;
            let mut total = 0;
            for id in world.owned_land_provinces(tag).filter(|id| {
                world
                    .province(*id)
                    .is_some_and(|province| province.cores.contains(tag))
            }) {
                total += 1;
                if province_scope(id).is_some_and(|p| eval.eval_bool(&p, body)) {
                    matching += 1;
                }
            }
            (total > 0).then_some((matching, total))
        }
        AnyOwnedProvince(body) => {
            let terms = match body.as_ref() {
                And(terms) => terms.as_slice(),
                term => std::slice::from_ref(term),
            };
            let (slot, required) =
                terms
                    .iter()
                    .enumerate()
                    .find_map(|(slot, term)| match term {
                        Compare(Metric::Development, op, value) => {
                            Some((slot, threshold(*op, *value)?))
                        }
                        _ => None,
                    })?;
            let best = owned_scopes()
                .filter(|p| {
                    terms
                        .iter()
                        .enumerate()
                        .all(|(i, term)| i == slot || eval.eval_bool(p, term))
                })
                .filter_map(|p| eval.metric_value(&p, &Metric::Development))
                .max();
            Some((best.unwrap_or(0), required))
        }
        AnySubjectCountry(body) => {
            let Compare(Metric::TotalDevelopment, op, required) = body.as_ref() else {
                return None;
            };
            let best = subject_scopes()
                .filter_map(|subject| eval.metric_value(&subject, &Metric::TotalDevelopment))
                .max();
            Some((best.unwrap_or(0), threshold(*op, *required)?))
        }
        Scope(ScopeRef::Capital, body) => {
            let Compare(Metric::Development, op, required) = body.as_ref() else {
                return None;
            };
            let capital = scope.enter(scope.resolve(world, &ScopeRef::Capital)?)?;
            Some((
                eval.metric_value(&capital, &Metric::Development)?,
                threshold(*op, *required)?,
            ))
        }
        Compare(metric, op, required) => {
            let units = match metric {
                Metric::Absolutism | Metric::ImperialMandate => 1000,
                Metric::TotalDevelopment
                | Metric::NumOfContinents
                | Metric::NumOfVassals
                | Metric::NumOfSubjects
                | Metric::NumOfCities
                | Metric::NumAcceptedCultures
                | Metric::LandForcelimit
                | Metric::CurrentInstitution => 1,
                _ => return None,
            };
            let required = threshold(*op, *required)?;
            let current = eval.metric_value(scope, metric).unwrap_or(0);
            Some((current / units, 1 + (required - 1) / units))
        }
        CheckVariable(name, op, rhs) => {
            let script = world.script_state();
            let required = threshold(*op, script.operand(&scope.current, rhs))?;
            Some((
                script.variable(&scope.current, name) / 1000,
                1 + (required - 1) / 1000,
            ))
        }
        _ => None,
    }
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
            .map(|o| {
                let allowed = eval.eval_bool(&scope, &o.allow);
                let completed = state.completed_objectives.contains(&o.id);
                let (progress_current, progress_required) = allowed
                    .then(|| objective_progress(&eval, &scope, &o.condition))
                    .flatten()
                    .unwrap_or((i64::from(completed), 1));
                AgeObjectiveRow {
                    id: o.id.clone(),
                    allowed,
                    completed,
                    progress_current,
                    progress_required,
                }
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
            .and_then(|m| i32::try_from(m.flat_total.floor()).ok())
            .unwrap_or_default();
        let (authority, points) = w.effective_authority(tag);
        let absolutism_active = authority == EffectiveAuthority::Absolutism;
        let revolutionary_zeal = if authority == EffectiveAuthority::Zeal
            && self.controller().is_ok()
            && w.shadow_target.is_none()
        {
            w.max_revolutionary_zeal(tag).map(|cap| (points, cap))
        } else {
            None
        };
        AgesOverview {
            current_age: ages.current_age.clone(),
            transition_started_on: ages.transition_started_on,
            remaining_months,
            absolutism_active,
            absolutism_milli: if absolutism_active {
                points.0 as u32
            } else {
                0
            },
            max_absolutism: if absolutism_active {
                w.max_absolutism(tag)
            } else {
                0
            },
            revolutionary_zeal,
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
