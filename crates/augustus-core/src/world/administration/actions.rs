// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Command, CommandError, DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry,
    ModifierKey as K, ModifierScope, ModifierSource, ModifierValue, MonarchPowerKind, Money, World,
};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BTreeMap};

#[derive(Debug, Clone, Serialize)]
pub struct CentralizationRules {
    pub adm: u32,
    pub reform_milli: i64,
    pub months: u32,
    pub minimum_usage: Money,
    pub effects: BTreeMap<K, ModifierValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Centralization {
    #[default]
    None,
    Building {
        #[serde(default, skip_serializing_if = "first_project")]
        previous: u32,
        province: u32,
        started: GameDate,
        finishes: GameDate,
    },
    Complete {
        #[serde(default, skip_serializing_if = "first_project")]
        previous: u32,
        province: u32,
        started: GameDate,
        finishes: GameDate,
    },
}

fn first_project(previous: &u32) -> bool {
    *previous == 0
}

impl Centralization {
    /// A new project keeps all completed reductions until the whole state is lost.
    pub fn completed(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Building { previous, .. } => previous,
            Self::Complete { previous, .. } => previous.saturating_add(1),
        }
    }

    fn building(self) -> bool {
        matches!(self, Self::Building { .. })
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(into = "SavedState", try_from = "SavedState")]
pub(in crate::world) struct State {
    pub prosperity: Money,
    pub centralization: Centralization,
    pub pasha: bool,
}

// Ordinary states keep their scalar representation. A legacy reader must reject
// a state with an action instead of discarding its paid project or assignment.
#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum SavedState {
    Active {
        prosperity: Money,
        centralization: Centralization,
        pasha: bool,
    },
    Ordinary(Money),
}

impl From<State> for SavedState {
    fn from(s: State) -> Self {
        if s.centralization == Centralization::None && !s.pasha {
            Self::Ordinary(s.prosperity)
        } else {
            Self::Active {
                prosperity: s.prosperity,
                centralization: s.centralization,
                pasha: s.pasha,
            }
        }
    }
}
impl TryFrom<SavedState> for State {
    type Error = &'static str;
    fn try_from(s: SavedState) -> Result<Self, Self::Error> {
        match s {
            SavedState::Ordinary(prosperity) => Ok(Self {
                prosperity,
                ..Default::default()
            }),
            SavedState::Active {
                centralization: Centralization::None,
                pasha: false,
                ..
            } => Err("empty state action"),
            SavedState::Active {
                prosperity,
                centralization,
                pasha,
            } => Ok(Self {
                prosperity,
                centralization,
                pasha,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StateAction {
    Centralize,
    AssignPasha,
    RemovePasha,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateActionQuote {
    pub area: String,
    pub date: GameDate,
    pub action: StateAction,
    pub provinces: Vec<(u32, u64)>,
    pub project: Centralization,
    pub adm_cost: u32,
    pub reform_cost_milli: i64,
}

impl World {
    fn action_state(&self, tag: &str, area: &str) -> Option<&State> {
        self.land_conditions.states.get(tag)?.get(area)
    }

    pub fn state_actions(&self, tag: &str, area: &str) -> Option<(Centralization, bool)> {
        let s = self.action_state(tag, area)?;
        Some((s.centralization, s.pasha))
    }

    fn owns_area(&self, tag: &str, area: &str) -> bool {
        self.script_regions.get(area).is_some_and(|(_, ids)| {
            ids.iter()
                .filter(|&&id| self.is_active_land(id))
                .all(|id| self.provinces[id].owner.as_deref() == Some(tag))
        })
    }

    pub(in crate::world) fn valid_state_action(
        &self,
        tag: &str,
        area: &str,
        s: &State,
        opening: GameDate,
    ) -> bool {
        if s.pasha && (self.economy_rules.pasha.is_empty() || self.government(tag).is_none()) {
            return false;
        }
        let (previous, province, started, finishes, done) = match s.centralization {
            Centralization::None => return true,
            Centralization::Building {
                previous,
                province,
                started,
                finishes,
            } => (previous, province, started, finishes, false),
            Centralization::Complete {
                previous,
                province,
                started,
                finishes,
            } => (previous, province, started, finishes, true),
        };
        self.economy_rules.centralization.as_ref().is_some_and(|r| {
            r.months > 0
                && started.checked_add_months(r.months) == Some(finishes)
                && r.months
                    .checked_mul(previous)
                    .and_then(|months| opening.checked_add_months(months))
                    .is_some_and(|earliest| earliest <= started)
        }) && self.modifier_date.is_some_and(|today| {
            opening <= started && started <= today && (finishes <= today) == done
        }) && self.area_of(province) == Some(area)
            && self.is_active_land(province)
            && self.owns_area(tag, area)
    }

    pub fn quote_state_action(
        &self,
        tag: &str,
        area: &str,
        action: StateAction,
        date: GameDate,
    ) -> Result<StateActionQuote, CommandError> {
        use CommandError::StateAction as Block;
        let s = self
            .action_state(tag, area)
            .ok_or(Block("state.not_state"))?;
        let country = &self.countries[tag];
        let provinces: Vec<_> = self
            .owned_land_provinces(tag)
            .filter(|&id| self.area_of(id) == Some(area))
            .map(|id| (id, self.provinces[&id].administration_revision))
            .collect();
        let mut q = StateActionQuote {
            area: area.into(),
            date,
            action,
            provinces,
            project: s.centralization,
            adm_cost: 0,
            reform_cost_milli: 0,
        };
        match action {
            StateAction::Centralize => {
                let r = self
                    .economy_rules
                    .centralization
                    .as_ref()
                    .ok_or(Block("state.disabled"))?;
                if s.centralization.building() {
                    return Err(Block("state.already_centralizing"));
                }
                if country.capital.and_then(|id| self.area_of(id)) == Some(area) {
                    return Err(Block("state.capital"));
                }
                if !self.owns_area(tag, area) {
                    return Err(Block("state.split"));
                }
                let usage = self
                    .administration_assessment(tag)
                    .filter(|a| !a.cyclic_dependency)
                    .and_then(|a| a.areas.get(area).copied())
                    .ok_or(Block("state.usage"))?;
                if usage < r.minimum_usage {
                    return Err(Block("state.minimum_usage"));
                }
                if country.monarch_power.adm < r.adm
                    || country.reform_progress_milli < r.reform_milli
                {
                    return Err(Block("state.payment"));
                }
                let &(province, _) = q
                    .provinces
                    .iter()
                    .max_by_key(|(id, _)| (self.provinces[id].development.total(), Reverse(*id)))
                    .ok_or(Block("state.empty"))?;
                let finishes = date
                    .checked_add_months(r.months)
                    .ok_or(Block("state.duration"))?;
                q.project = Centralization::Building {
                    previous: s.centralization.completed(),
                    province,
                    started: date,
                    finishes,
                };
                q.adm_cost = r.adm;
                q.reform_cost_milli = r.reform_milli;
            }
            StateAction::AssignPasha => {
                if s.pasha
                    || self.economy_rules.pasha.is_empty()
                    || self.government_flag_at(tag, "has_pashas", date) != Some(true)
                {
                    return Err(Block("state.pasha_unavailable"));
                }
            }
            StateAction::RemovePasha => {
                if !s.pasha {
                    return Err(Block("state.no_pasha"));
                }
            }
        }
        Ok(q)
    }

    pub(crate) fn perform_state_action(
        &mut self,
        tag: &str,
        q: StateActionQuote,
        date: GameDate,
    ) -> Result<(), CommandError> {
        if self.quote_state_action(tag, &q.area, q.action, date)? != q {
            return Err(CommandError::StateAction("state.stale"));
        }
        if q.action == StateAction::Centralize {
            let mut pool = self.countries[tag].monarch_power.clone();
            pool.spend(MonarchPowerKind::Adm, q.adm_cost)?;
            self.deduct_reform_progress(tag, q.reform_cost_milli)
                .map_err(|_| CommandError::StateAction("state.payment"))?;
            self.countries.get_mut(tag).unwrap().monarch_power = pool;
        }
        if q.action == StateAction::RemovePasha && self.script_catalog.pasha_removal.is_some() {
            let mut staged = self.clone();
            staged.pasha_removal_effect(&q, date)?;
            *self = staged;
        }
        self.change_sailor_capacity(tag, |w| {
            let s = w
                .land_conditions
                .states
                .get_mut(tag)
                .unwrap()
                .get_mut(&q.area)
                .unwrap();
            match q.action {
                StateAction::Centralize => s.centralization = q.project,
                StateAction::AssignPasha => s.pasha = true,
                StateAction::RemovePasha => s.pasha = false,
            }
        });
        if q.action == StateAction::Centralize
            && let Centralization::Building { finishes, .. } = q.project
        {
            let next = &mut self.land_conditions.next_completion;
            *next = Some(next.map_or(finishes, |d| d.min(finishes)));
        }
        self.mark_state_changes(tag, &q.area);
        Ok(())
    }

    fn pasha_removal_effect(
        &mut self,
        q: &StateActionQuote,
        date: GameDate,
    ) -> Result<(), CommandError> {
        use crate::script::{EffectStmt, ScopeContext, ScopeTarget, ScriptError};
        let Some((name, days)) = self.script_catalog.pasha_removal.clone() else {
            return Ok(());
        };
        if self.script_catalog.ambiguous_modifiers.contains(&name) {
            return Err(ScriptError::Unavailable.into());
        }
        for &(id, _) in &q.provinces {
            let old = self
                .script_state
                .province_modifiers
                .get(&id)
                .and_then(|rows| rows.iter().find(|m| m.id == name));
            let (start, hidden) = match old {
                Some(m) => match m.expires_on {
                    Some(end) => (end.max(date), m.hidden),
                    None => continue,
                },
                None => (date, false),
            };
            let end = start
                .checked_add_days(days)
                .ok_or(ScriptError::InvalidDate)?;
            let effect = EffectStmt::AddModifier {
                id: name.clone(),
                duration: Some(date.days_until(end) as u32),
                hidden,
            };
            self.script_change(
                &ScopeContext::new(ScopeTarget::Province(id)),
                &effect,
                date,
                None,
            )?;
        }
        Ok(())
    }

    // A change of government is not a manual removal. Never dispatch its
    // unrest clause merely because a reform stopped providing the ability.
    pub(crate) fn reconcile_pashas(&mut self, tag: &str, date: GameDate) {
        let Some(states) = self.land_conditions.states.get(tag) else {
            return;
        };
        if !states.values().any(|s| s.pasha)
            || self.government_flag_at(tag, "has_pashas", date) != Some(false)
        {
            return;
        }
        let areas: Vec<_> = states
            .iter()
            .filter(|(_, s)| s.pasha)
            .map(|(area, _)| area.clone())
            .collect();
        self.change_sailor_capacity(tag, |w| {
            let states = w.land_conditions.states.get_mut(tag).unwrap();
            for area in &areas {
                states.get_mut(area).unwrap().pasha = false;
            }
        });
        for area in areas {
            self.mark_state_changes(tag, &area);
        }
    }

    pub(in crate::world) fn invalid_pasha_assignments(&self, date: GameDate) -> bool {
        self.land_conditions.states.iter().any(|(tag, states)| {
            states.values().any(|s| s.pasha)
                && self.government_flag_at(tag, "has_pashas", date) == Some(false)
        })
    }

    fn mark_state_changes(&mut self, tag: &str, area: &str) {
        for &id in &self.script_regions[area].1 {
            if self.is_active_land(id) && self.provinces[&id].owner.as_deref() == Some(tag) {
                self.provinces.get_mut(&id).unwrap().administration_revision += 1;
                self.change_log.province(
                    D::CONSTRUCTION
                        | D::PROVINCE_ECO
                        | D::MONARCH_PWR
                        | D::GOVERNMENT
                        | D::MODIFIERS
                        | D::MANPOWER
                        | D::TRADE
                        | D::TREASURY
                        | D::MILITARY
                        | D::SCRIPT
                        | D::CELESTIAL,
                    id,
                    Some(tag),
                );
            }
        }
    }

    pub(in crate::world) fn cancel_split_projects(&mut self) {
        let mut lost = Vec::new();
        for (tag, areas) in &self.land_conditions.states {
            for (area, s) in areas {
                if s.centralization != Centralization::None && !self.owns_area(tag, area) {
                    lost.push((tag.clone(), area.clone()));
                }
            }
        }
        for (tag, area) in lost {
            self.land_conditions
                .states
                .get_mut(&tag)
                .unwrap()
                .get_mut(&area)
                .unwrap()
                .centralization = Centralization::None;
            self.mark_state_changes(&tag, &area);
        }
    }

    pub(crate) fn finish_centralizations(&mut self, date: GameDate) {
        if self
            .land_conditions
            .next_completion
            .is_none_or(|d| d > date)
        {
            return;
        }
        let mut changed = Vec::new();
        for (tag, areas) in &mut self.land_conditions.states {
            for (area, s) in areas {
                if let Centralization::Building {
                    previous,
                    province,
                    started,
                    finishes,
                } = s.centralization
                    && finishes <= date
                {
                    s.centralization = Centralization::Complete {
                        previous,
                        province,
                        started,
                        finishes,
                    };
                    changed.push((tag.clone(), area.clone()));
                }
            }
        }
        self.land_conditions.schedule_completion();
        for (tag, area) in changed {
            self.mark_state_changes(&tag, &area);
        }
    }
}

impl super::super::LandConditions {
    pub(in crate::world) fn schedule_completion(&mut self) {
        self.next_completion = self
            .states
            .values()
            .flat_map(|areas| areas.values())
            .filter_map(|s| match s.centralization {
                Centralization::Building { finishes, .. } => Some(finishes),
                _ => None,
            })
            .min();
    }
}

impl World {
    pub(in crate::world) fn centralized_effect(
        &self,
        tag: &str,
        area: &str,
        key: K,
    ) -> Option<ModifierValue> {
        let rules = self.economy_rules.centralization.as_ref()?;
        let levels = self.action_state(tag, area)?.centralization.completed();
        if levels == 0 {
            return None;
        }
        // Repeated cost reductions are additive. Maintenance and growth are
        // state bonuses, with no independent evidence for a per-level multiplier.
        let value = *rules.effects.get(&key)?;
        match (key, value) {
            (K::StateGoverningCost, ModifierValue::Permille(rate)) => Some(
                ModifierValue::Permille(rate.checked_mul(i64::from(levels))?),
            ),
            _ => Some(value),
        }
    }

    pub(in crate::world) fn collect_state_actions(
        &self,
        id: u32,
        owner: Option<&str>,
        key: K,
        known_pasha: Option<bool>,
        out: &mut ModifierAccumulator,
    ) {
        if !matches!(
            key,
            K::LocalGoverningCost
                | K::MinLocalAutonomy
                | K::MonthlyAutonomyChange
                | K::ToleranceHeathen
                | K::LocalStateMaintenanceModifier
        ) {
            return;
        }
        let pasha =
            if let Some(pasha) = known_pasha.filter(|_| key != K::LocalStateMaintenanceModifier) {
                pasha
            } else {
                let (Some(tag), Some(area)) = (owner, self.area_of(id)) else {
                    return;
                };
                let Some(s) = self.action_state(tag, area) else {
                    return;
                };
                if key == K::LocalStateMaintenanceModifier
                    && let Some(value) = self.centralized_effect(tag, area, key)
                {
                    out.push(ModifierEntry {
                        scope: ModifierScope::Province,
                        source: ModifierSource::CentralizedState,
                        value,
                    });
                }
                s.pasha
            };
        if pasha && let Some(&value) = self.economy_rules.pasha.get(&key) {
            out.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: ModifierSource::Pasha,
                value,
            });
        }
    }

    /// At the annual assessment, spend surplus ADM on the most costly eligible
    /// state only when over capacity. Use the same payment and quote as a seat.
    pub fn ai_centralize_state(
        &self,
        tag: &str,
        date: GameDate,
        humans: &[&str],
    ) -> Option<Command> {
        let r = self.economy_rules.centralization.as_ref()?;
        let c = self.country(tag)?;
        if humans.contains(&tag)
            || !self.is_playable_country(tag)
            || c.stability < 0
            || self.wars_of(tag).next().is_some()
            || c.finances.bankrupt_until().is_some()
            || c.monarch_power.adm.saturating_sub(r.adm) < c.monarch_power.cap / 2
            || c.reform_progress_milli < r.reform_milli
            || !matches!(r.effects.get(&K::StateGoverningCost), Some(ModifierValue::Permille(n)) if *n < 0)
        {
            return None;
        }
        let a = self.administration_assessment(tag)?;
        if a.cyclic_dependency || !a.missing_areas.is_empty() || a.used <= a.limit {
            return None;
        }
        let area = a
            .areas
            .iter()
            .filter(|(area, cost)| {
                **cost >= r.minimum_usage
                    && self
                        .state_actions(tag, area)
                        .is_some_and(|(central, _)| !central.building())
                    && self.script_regions[*area].1.iter().any(|id| {
                        a.provinces
                            .get(id)
                            .is_some_and(|p| p.used > p.flat.max(p.development * Money::new(1, 2)))
                    })
                    && c.capital.and_then(|id| self.area_of(id)) != Some(area.as_str())
                    && self.owns_area(tag, area)
            })
            .max_by_key(|(_, cost)| *cost)?
            .0;
        Some(Command::StateAction {
            country: tag.into(),
            expected: self
                .quote_state_action(tag, area, StateAction::Centralize, date)
                .ok()?,
        })
    }
}
