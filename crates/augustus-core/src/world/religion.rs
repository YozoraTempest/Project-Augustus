// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Conversion, ConversionError as E, DirtyDomains as D, Faith, GameDate, Money, ReligionRules,
    TimedTask,
};

use crate::script::{Evaluator, ScopeContext, ScopeTarget, ScriptError, TriBool, TriggerExpr};
use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradePropagationState {
    #[serde(deserialize_with = "RandomStream::deserialize_complete")]
    rng: RandomStream,
    pub tasks: BTreeMap<String, TradePropagation>,
}

impl PartialEq for TradePropagationState {
    fn eq(&self, other: &Self) -> bool {
        self.tasks == other.tasks
            && self.rng.state() == other.rng.state()
            && self.rng.count() == other.rng.count()
    }
}
impl Eq for TradePropagationState {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradePropagation {
    pub religion: String,
    pub minimum_share_permille: u16,
    // Policy supplies calibrated duration at unit speed. No implicit monthly percentage.
    pub unit_speed_days: u32,
    pub target: Option<PropagationTarget>,
    pub human: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropagationTarget {
    pub province: u32,
    pub owner: String,
    pub religion: String,
    pub task: TimedTask,
}

fn bind_from(expr: &mut TriggerExpr, faith: &str, group: &str) {
    use TriggerExpr::*;
    match expr {
        Religion(id) if id == "FROM" => *id = faith.into(),
        ReligionGroup(id) if id == "FROM" => *id = group.into(),
        And(items) | Or(items) => {
            for item in items {
                bind_from(item, faith, group);
            }
        }
        Not(item) | Scope(_, item) | AnyNeighborProvince(item) => bind_from(item, faith, group),
        _ => {}
    }
}

impl super::World {
    pub fn with_religion_rules(mut self, rules: ReligionRules) -> Self {
        self.religion_rules = rules.into();
        self
    }

    pub(super) fn initialize_religions(&mut self, date: GameDate) {
        // Unlanded registry entries may carry a future country's historical faith.
        self.enabled_religions = self
            .religion_rules
            .faiths
            .iter()
            .filter(|(_, f)| f.enable_date.is_none_or(|d| d <= date))
            .map(|(id, _)| id.clone())
            .chain(
                self.country_entries()
                    .filter(|(tag, _)| self.owned_land_provinces(tag).next().is_some())
                    .filter_map(|(_, c)| c.religion.clone()),
            )
            .chain(
                self.province_entries()
                    .filter(|(id, _)| self.active_provinces.contains(id))
                    .filter_map(|(_, p)| p.religion.clone()),
            )
            .collect();
    }

    fn faith_pair(&self, tag: &str, id: u32) -> Option<(&Faith, &Faith, usize)> {
        let state = self.country(tag)?.religion.as_ref()?;
        let local = self.province(id)?.religion.as_ref()?;
        let faiths = &self.religion_rules.faiths;
        let (a, b) = (faiths.get(state)?, faiths.get(local)?);
        let kind = if state == local {
            0
        } else if a.group == b.group {
            1
        } else {
            2
        };
        Some((a, b, kind))
    }

    pub(super) fn collect_faith_modifiers(
        &self,
        tag: &str,
        key: crate::ModifierKey,
        into: &mut crate::ModifierAccumulator,
    ) {
        use crate::{ModifierEntry, ModifierKey::*, ModifierScope, ModifierSource, ModifierValue};
        let index = match key {
            ToleranceOwn => 0,
            ToleranceHeretic => 1,
            ToleranceHeathen => 2,
            GlobalMissionaryStrength => 3,
            _ => return,
        };
        let value = |tolerance: [i32; 3], strength: i32| {
            if index == 3 {
                ModifierValue::Permille(i64::from(strength))
            } else {
                ModifierValue::Flat(Money::from(tolerance[index]))
            }
        };
        let rules = &self.religion_rules;
        into.push(ModifierEntry {
            scope: ModifierScope::Global,
            source: ModifierSource::BaseRule,
            value: value(rules.base_tolerance, rules.base_strength_permille),
        });
        if let Some(id) = &self.countries[tag].religion
            && let Some(faith) = rules.faiths.get(id)
        {
            let bonus = value(faith.tolerance, faith.strength_permille);
            if bonus != ModifierValue::Flat(Money::ZERO) && bonus != ModifierValue::Permille(0) {
                into.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Religion { id: id.clone() },
                    value: bonus,
                });
            }
        }
    }
    pub fn province_tolerance(&self, id: u32) -> Option<Money> {
        self.tolerance_with(id, |key| {
            Some(self.province_modifier_breakdown(id, key)?.flat_total)
        })
    }

    pub(super) fn tolerance_with(
        &self,
        id: u32,
        local: impl FnOnce(crate::ModifierKey) -> Option<Money>,
    ) -> Option<Money> {
        let owner = self.province(id)?.owner.as_deref()?;
        let (_, _, kind) = self.faith_pair(owner, id)?;
        use crate::ModifierKey::*;
        let key = [ToleranceOwn, ToleranceHeretic, ToleranceHeathen][kind];
        let penalty = self.rebels.tolerance_penalty_until.contains_key(owner);
        let tolerance = local(key)? - Money::from(i32::from(penalty));
        Some(if kind == 0 {
            tolerance
        } else {
            let cap = if kind == 1 {
                self.country_flat(owner, ToleranceOfHereticsCapacity)
            } else {
                Money::ZERO
            };
            tolerance.min(Money::from(3) + cap)
        })
    }

    pub(super) fn intolerance_tax(&self, id: u32) -> i64 {
        self.tax_from_tolerance(self.province_tolerance(id))
    }

    pub(super) fn tax_from_tolerance(&self, tolerance: Option<Money>) -> i64 {
        let tolerance = tolerance.unwrap_or_default().min(Money::ZERO);
        i64::try_from(
            (tolerance * Money::from(self.religion_rules.intolerance_tax_permille)).round(),
        )
        .unwrap_or_default()
    }

    fn unity_weight(&self, id: u32, tag: &str) -> u32 {
        match self.faith_pair(tag, id) {
            None | Some((_, _, 0)) => 1_000,
            Some(_) => {
                let weight = (Money::ONE + self.province_tolerance(id).unwrap_or_default())
                    * Money::from(250);
                u32::try_from(weight.max(Money::ZERO).min(Money::from(1000)).round()).unwrap()
            }
        }
    }

    pub fn religious_unity_permille(&self, tag: &str) -> Option<u32> {
        let state = self.country(tag)?.religion.as_ref()?;
        let faith = self.religion_rules.faiths.get(state)?;
        let (weighted, total) = self.owned_land_provinces(tag).fold((0, 0), |(w, t), id| {
            let dev = self.provinces[&id].development.total().unwrap();
            (w + dev * u64::from(self.unity_weight(id, tag)), t + dev)
        });
        let base = weighted.checked_div(total).unwrap_or(1_000);
        Some(
            (base as i64
                + i64::from(faith.unity_permille)
                + self.country_rate(tag, crate::ModifierKey::ReligiousUnity))
            .clamp(0, 1_000) as u32,
        )
    }

    pub fn missionaries(&self, tag: &str) -> Option<(u32, u32)> {
        let state = self.country(tag)?.religion.as_ref()?;
        let faith = self.religion_rules.faiths.get(state)?;
        let used = self
            .conversions
            .iter()
            .filter(|id| self.provinces[id].conversion.as_ref().unwrap().country == tag)
            .count() as u32;
        Some((
            (self.religion_rules.base_missionaries
                + faith.missionaries
                + i32::try_from(self.country_flat(tag, crate::ModifierKey::Missionaries))
                    .unwrap_or_default())
            .max(0) as u32,
            used,
        ))
    }

    pub fn quote_conversion(&self, tag: &str, id: u32, date: GameDate) -> Result<Conversion, E> {
        let province = self
            .province(id)
            .filter(|p| self.is_active_land(id) && p.owner.as_deref() == Some(tag))
            .ok_or(E::Ownership)?;
        if province.controller.as_deref() != Some(tag) {
            return Err(E::Occupied);
        }
        if province.conversion.is_some()
            || self.propagation_reserved(id)
            || self.center_reserved(id)
        {
            return Err(E::AlreadyAssigned);
        }
        let (faith, local, kind) = self.faith_pair(tag, id).ok_or(E::UnknownFaith)?;
        if kind == 0 {
            return Err(E::SameFaith);
        }
        let (capacity, used) = self.missionaries(tag).ok_or(E::UnknownFaith)?;
        if used >= capacity {
            return Err(E::Capacity);
        }
        let dev = province.development.total().unwrap();
        // Thousandths of monthly progress. The signed strength also includes
        // the province faith's resistance and the development penalty.
        let strength = self
            .province_modifier_breakdown(id, crate::ModifierKey::GlobalMissionaryStrength)
            .unwrap()
            .permille_total
            + if kind == 1 {
                self.country_rate(tag, crate::ModifierKey::GlobalHereticMissionaryStrength)
            } else {
                0
            }
            + i64::from(faith.other_strength_permille[kind - 1])
            - i64::from(local.resistance_permille)
            - dev as i64 * i64::from(self.religion_rules.strength_penalty_per_dev);
        if strength <= 0 {
            return Err(E::Strength);
        }
        let days = 30_000_u32.div_ceil(strength.min(30_000) as u32);
        let task = TimedTask::append(date, None, days).ok_or(E::Date)?;
        // Deterministic linear maintenance approximation, prepaid at the quoted
        // rate. Paused days do not cost anything, and unused days are refundable.
        let autonomy = self
            .province_effective_autonomy_milli(id)
            .ok_or(E::Ownership)?;
        let monthly = Money::new(dev.min(30) as i64 * 5, 2)
            * (Money::ONE + Money::new(i64::from(autonomy) * 75, 5))
            * (Money::ONE + Money::new(i64::from(faith.maintenance_permille), 3)).max(Money::ZERO);
        let paid = (monthly * Money::from(days) / Money::from(30)).trunc_with_scale(3);
        let country = &self.countries[tag];
        if country.finances.treasury() < paid {
            return Err(E::Funds);
        }
        Ok(Conversion {
            country: tag.into(),
            target: country.religion.clone().unwrap(),
            task,
            paid,
        })
    }

    pub(crate) fn start_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Money, E> {
        let project = self.quote_conversion(tag, id, date)?;
        let paid = project.paid;
        self.countries.get_mut(tag).unwrap().finances.spend(paid);
        self.provinces.get_mut(&id).unwrap().conversion = Some(project);
        self.conversions.insert(id);
        self.mark_conversion(id, tag);
        Ok(paid)
    }

    pub(crate) fn cancel_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Money, E> {
        let project = self
            .province(id)
            .and_then(|p| p.conversion.as_ref())
            .filter(|p| p.country == tag)
            .ok_or(E::NotAssigned)?;
        let progress = project.task.progress(date);
        let refund = (project.paid * Money::from(progress.remaining_days)
            / Money::from(progress.total_days))
        .trunc_with_scale(3);
        self.countries.get_mut(tag).unwrap().finances.refund(refund);
        self.clear_conversion(id, tag);
        Ok(refund)
    }

    pub(super) fn clear_conversion(&mut self, id: u32, tag: &str) {
        self.provinces.get_mut(&id).unwrap().conversion = None;
        self.conversions.remove(&id);
        self.mark_conversion(id, tag);
    }

    fn mark_conversion(&mut self, id: u32, tag: &str) {
        self.change_log
            .province(D::PROVINCE_ECO | D::TREASURY | D::MODIFIERS, id, Some(tag));
    }

    pub(crate) fn advance_conversions(&mut self, date: GameDate) {
        for id in self.conversions.iter().copied().collect::<Vec<_>>() {
            let province = &self.provinces[&id];
            let project = province.conversion.as_ref().unwrap();
            if province.controller.as_deref() != Some(&project.country) {
                let project = self
                    .provinces
                    .get_mut(&id)
                    .unwrap()
                    .conversion
                    .as_mut()
                    .unwrap();
                project.task.defer_one_day();
            } else if project.task.is_complete(date) {
                let Conversion {
                    country, target, ..
                } = project.clone();
                self.finish_conversion(id, Some(&country), &target, date);
                self.clear_conversion(id, &country);
            }
        }
        self.advance_trade_propagation(date);
    }

    pub(super) fn finish_conversion(
        &mut self,
        id: u32,
        actor: Option<&str>,
        target: &str,
        date: GameDate,
    ) {
        let province = self.provinces.get_mut(&id).unwrap();
        let owner = province.owner.clone();
        let changed = province.religion.as_deref() != Some(target);
        let development = province.development.total().unwrap_or(0);
        province.religion = Some(target.into());
        if changed
            && let Some(actor) = actor
            && owner.as_deref() == Some(actor)
            && self.countries[actor].religion.as_deref() == Some(target)
        {
            self.charge_harmony_conversion_loss(actor, development, date);
        }
        self.maintain_cardinals(false);
        if let Some(owner) = owner {
            self.reconcile_faith_eligibility(&owner, date, None);
            self.reconcile_faith_focus_gates(&owner, date, None, None);
            self.change_log.province(
                D::PROVINCE_ECO | D::MODIFIERS | D::MANPOWER,
                id,
                Some(&owner),
            );
        }
    }

    pub(super) fn best_conversion(&self, tag: &str, date: GameDate, reserve: Money) -> Option<u32> {
        let (capacity, used) = self.missionaries(tag)?;
        if used >= capacity {
            return None;
        }
        let funds = self.countries[tag].finances.treasury() - reserve;
        self.owned_land_provinces(tag)
            .filter_map(|id| {
                let weight = 1_000 - self.unity_weight(id, tag);
                if weight == 0 && self.intolerance_tax(id) == 0 {
                    return None;
                }
                let quote = self.quote_conversion(tag, id, date).ok()?;
                let dev = self.provinces[&id].development.total().unwrap();
                (quote.paid <= funds).then_some((
                    std::cmp::Reverse(dev * u64::from(weight)),
                    quote.paid,
                    id,
                ))
            })
            .min()
            .map(|(_, _, id)| id)
    }
}

impl super::World {
    fn propagation_states(&self) -> impl Iterator<Item = (&String, &TradePropagationState)> {
        self.country_entries()
            .filter_map(|(tag, c)| Some((tag, c.faith_resources.propagation.as_deref()?)))
    }

    /// The policy owner can inspect progress without reading continuation data.
    pub fn trade_propagation(&self, tag: &str, node: &str) -> Option<&TradePropagation> {
        if self.shadow_target.is_some() {
            return None;
        }
        self.country(tag)?
            .faith_resources
            .propagation
            .as_ref()?
            .tasks
            .get(node)
    }

    pub(super) fn propagation_reserved(&self, id: u32) -> bool {
        self.script_catalog.faith_rules.propagate_religion.is_some()
            && self.trade_graph.province_node(id).is_some_and(|node| {
                self.propagation_states().any(|(_, state)| {
                    state
                        .tasks
                        .get(node)
                        .and_then(|task| task.target.as_ref())
                        .is_some_and(|t| t.province == id)
                })
            })
    }

    fn propagation_eligible(&self, tag: &str, node: &str, task: &TradePropagation) -> bool {
        self.shadow_target.is_none()
            && self.is_playable_country(tag)
            && self.script_catalog.faith_rules.propagate_religion.is_some()
            && self.trade_graph.nodes().contains_key(node)
            && self.countries[tag].merchants.contains_key(node)
            && self.countries[tag].religion.as_deref() == Some(&task.religion)
            && self.religion_rules.faiths.contains_key(&task.religion)
            && (task.minimum_share_permille == 0
                || self
                    .trade_node_power(node)
                    .for_country(tag)
                    .is_some_and(|(share, _)| share >= i64::from(task.minimum_share_permille)))
    }

    /// Stable ID order, exact weights, no random draw. Policy selection belongs to the caller.
    pub fn quote_trade_propagation(
        &self,
        tag: &str,
        node: &str,
        date: GameDate,
    ) -> Vec<(u32, Money)> {
        if self.shadow_target.is_some()
            || !self.is_playable_country(tag)
            || !self.countries[tag].merchants.contains_key(node)
        {
            return vec![];
        }
        if self
            .propagation_states()
            .any(|(other, state)| other != tag && state.tasks.contains_key(node))
        {
            return vec![];
        }
        let Some(def) = self.trade_graph.nodes().get(node) else {
            return vec![];
        };
        self.propagation_weights(tag, def.members.iter().copied(), date)
    }

    fn propagation_weights(
        &self,
        tag: &str,
        ids: impl Iterator<Item = u32>,
        date: GameDate,
    ) -> Vec<(u32, Money)> {
        let Some(rule) = self.script_catalog.faith_rules.propagate_religion.as_ref() else {
            return vec![];
        };
        let Some(faith) = self.countries[tag].religion.as_deref() else {
            return vec![];
        };
        let Some(group) = self.script_faith_group(faith) else {
            return vec![];
        };
        let mut modifiers = rule.modifiers.clone();
        for modifier in &mut modifiers {
            bind_from(&mut modifier.condition, faith, group);
        }
        let eval = Evaluator::new(self, date, None);
        ids.filter_map(|id| {
            let p = self.province(id)?;
            let owner = p.owner.as_deref()?;
            let local = p.religion.as_deref()?;
            if !self.is_active_land(id)
                || p.controller.as_deref() != Some(owner)
                || local == faith
                || !self.religion_rules.faiths.contains_key(local)
                || p.conversion.is_some()
                || self.center_reserved(id)
            {
                return None;
            }
            let owner_faith = self.country(owner)?.religion.as_deref()?;
            let mut scope = ScopeContext::new(ScopeTarget::Province(id));
            scope.from = ScopeTarget::Country(tag.into());
            let mut weight = rule.factor;
            for m in &modifiers {
                if m.owner_religion
                    .is_some_and(|yes| yes != (owner_faith == local))
                    || m.missionary
                        .is_some_and(|yes| yes != p.conversion.is_some())
                {
                    continue;
                }
                match eval.eval_tri(&scope, &m.condition) {
                    TriBool::Unknown => return None,
                    TriBool::False => continue,
                    TriBool::True if m.factor.is_zero() => return None,
                    TriBool::True => weight = weight.checked_mul(m.factor)?,
                }
            }
            (weight > Money::ZERO).then_some((id, weight))
        })
        .collect()
    }

    fn propagation_duration(&self, unit_speed_days: u32) -> Option<u32> {
        let speed = self
            .script_catalog
            .faith_rules
            .propagate_religion
            .as_ref()?
            .base_conversion_speed;
        u32::try_from(Money::from(unit_speed_days).checked_div(speed)?.ceil())
            .ok()
            .filter(|d| *d > 0)
    }

    fn target_still_valid(
        &self,
        tag: &str,
        node: &str,
        target: &PropagationTarget,
        date: GameDate,
    ) -> bool {
        let id = target.province;
        self.trade_graph.province_node(id) == Some(node)
            && self.province(id).is_some_and(|p| {
                p.owner.as_ref() == Some(&target.owner)
                    && p.religion.as_ref() == Some(&target.religion)
            })
            && !self
                .propagation_weights(tag, std::iter::once(id), date)
                .is_empty()
    }

    /// Called on policy activation and when its share threshold or seat changes.
    /// An unchanged order keeps its start date and does not draw again.
    pub fn activate_trade_propagation(
        &mut self,
        tag: &str,
        node: &str,
        date: GameDate,
        minimum_share_permille: u16,
        unit_speed_days: u32,
        human: bool,
    ) -> Result<(), ScriptError> {
        let religion = self
            .country(tag)
            .and_then(|c| c.religion.clone())
            .ok_or(ScriptError::InvalidScope)?;
        let mut task = TradePropagation {
            religion,
            minimum_share_permille,
            unit_speed_days,
            human,
            target: None,
        };
        if !self.propagation_eligible(tag, node, &task)
            || self
                .propagation_states()
                .any(|(other, s)| other != tag && s.tasks.contains_key(node))
        {
            return Err(ScriptError::Unavailable);
        }
        let days = self
            .propagation_duration(unit_speed_days)
            .ok_or(ScriptError::InvalidDate)?;
        let prior = self.countries[tag].faith_resources.propagation.as_deref();
        if let Some(old) = prior.and_then(|s| s.tasks.get(node))
            && old.religion == task.religion
            && old.unit_speed_days == unit_speed_days
        {
            task.target = old
                .target
                .clone()
                .filter(|t| self.target_still_valid(tag, node, t, date));
        }
        let mut rng = prior.map_or_else(
            || {
                // Country tags are short ASCII identifiers. Separate the first
                // draws of actors that start a policy on the same day.
                let actor = tag.bytes().fold(0u64, |key, b| (key << 8) | u64::from(b));
                RandomStream::seeded(0x5452_4144_4546_4149 ^ actor)
            },
            |s| s.rng.clone(),
        );
        if task.target.is_none() {
            let choices = self.quote_trade_propagation(tag, node, date);
            let weights: Vec<u64> = choices
                .iter()
                .map(|(_, weight)| {
                    let scaled = weight
                        .checked_mul(Money::from(crate::FAITH_MICRO_PER_UNIT))
                        .ok_or(ScriptError::Unavailable)?;
                    u64::try_from(scaled.round()).map_err(|_| ScriptError::Unavailable)
                })
                .collect::<Result<_, _>>()?;
            if let Some(index) = crate::script::exec::weighted(&mut rng, &weights) {
                let id = choices[index].0;
                let province = &self.provinces[&id];
                task.target = Some(PropagationTarget {
                    province: id,
                    owner: province.owner.clone().unwrap(),
                    religion: province.religion.clone().unwrap(),
                    task: TimedTask::append(date, None, days).ok_or(ScriptError::InvalidDate)?,
                });
            }
        }
        let state = self
            .country_mut(tag)
            .unwrap()
            .faith_resources
            .propagation
            .get_or_insert_with(|| {
                Box::new(TradePropagationState {
                    rng: rng.clone(),
                    tasks: BTreeMap::new(),
                })
            });
        state.rng = rng;
        state.tasks.insert(node.into(), task);
        Ok(())
    }

    pub fn withdraw_trade_propagation(&mut self, tag: &str, node: &str) -> bool {
        self.country_mut(tag)
            .and_then(|c| c.faith_resources.propagation.as_mut())
            .is_some_and(|s| s.tasks.remove(node).is_some())
    }

    /// Release reservations immediately when a peace transfer or script changes
    /// the province, even if another transfer takes place before the next tick.
    pub(super) fn release_changed_propagation_targets(&mut self) {
        if self.script_catalog.faith_rules.propagate_religion.is_none() {
            return;
        }
        let changed = self
            .propagation_states()
            .flat_map(|(tag, state)| {
                state
                    .tasks
                    .iter()
                    .filter_map(move |(node, task)| Some((tag, node, task.target.as_ref()?)))
            })
            .filter(|(_, _, t)| {
                self.province(t.province).is_none_or(|p| {
                    p.owner.as_ref() != Some(&t.owner) || p.religion.as_ref() != Some(&t.religion)
                })
            })
            .map(|(tag, node, _)| (tag.clone(), node.clone()))
            .collect::<Vec<_>>();
        for (tag, node) in changed {
            self.release_propagation_target(&tag, &node);
        }
    }

    fn release_propagation_target(&mut self, tag: &str, node: &str) {
        if let Some(order) = self
            .country_mut(tag)
            .and_then(|c| c.faith_resources.propagation.as_mut())
            .and_then(|state| state.tasks.get_mut(node))
        {
            order.target = None;
        }
    }

    pub(super) fn clear_trade_propagation(&mut self, tag: &str) {
        if let Some(state) = self
            .country_mut(tag)
            .and_then(|c| c.faith_resources.propagation.as_mut())
        {
            state.tasks.clear();
        }
    }

    fn advance_trade_propagation(&mut self, date: GameDate) {
        if self.shadow_target.is_some()
            || self.script_catalog.faith_rules.propagate_religion.is_none()
        {
            return;
        }
        let mut keys: Vec<_> = self
            .propagation_states()
            .flat_map(|(tag, s)| s.tasks.keys().map(move |n| (n.clone(), tag.clone())))
            .collect();
        keys.sort();
        for (node, tag) in keys {
            let Some(order) = self.countries[&tag]
                .faith_resources
                .propagation
                .as_ref()
                .and_then(|s| s.tasks.get(&node))
            else {
                continue;
            };
            if !self.propagation_eligible(&tag, &node, order) {
                self.withdraw_trade_propagation(&tag, &node);
                continue;
            }
            let Some(target) = order
                .target
                .as_ref()
                .filter(|t| self.target_still_valid(&tag, &node, t, date))
            else {
                if self
                    .activate_trade_propagation(
                        &tag,
                        &node,
                        date,
                        order.minimum_share_permille,
                        order.unit_speed_days,
                        order.human,
                    )
                    .is_err()
                {
                    self.withdraw_trade_propagation(&tag, &node);
                }
                continue;
            };
            if !target.task.is_complete(date) {
                continue;
            }
            let id = target.province;
            let mut next = self.clone();
            let seats = [tag.as_str()];
            let humans = if order.human { &seats[..] } else { &[] };
            if next
                .run_trade_conversion_hook(id, &tag, date, humans)
                .is_err()
            {
                continue;
            }
            next.release_propagation_target(&tag, &node);
            next.finish_conversion(id, Some(&tag), &order.religion, date);
            *self = next;
        }
    }
}

impl super::World {
    /// Authoritative continuation only. Do not include the streams in seat projections.
    pub fn capture_trade_propagation(&self) -> BTreeMap<String, TradePropagationState> {
        if self.shadow_target.is_some() {
            return BTreeMap::new();
        }
        self.propagation_states()
            .map(|(tag, state)| (tag.clone(), state.clone()))
            .collect()
    }

    /// Restore after the trade graph, merchants, provinces and faith resources.
    pub fn restore_trade_propagation(
        &mut self,
        saved: BTreeMap<String, TradePropagationState>,
        date: GameDate,
    ) -> Result<(), String> {
        if self.shadow_target.is_some() {
            return Err("game.trade_propagation: shadow world".into());
        }
        let mut nodes = std::collections::BTreeSet::new();
        for (tag, state) in &saved {
            if self.country(tag).is_none() {
                return Err(format!("game.trade_propagation.{tag}: unknown country"));
            }
            for (node, order) in &state.tasks {
                let days = self.propagation_duration(order.unit_speed_days);
                if !nodes.insert(node)
                    || !self.propagation_eligible(tag, node, order)
                    || days.is_none()
                    || order.target.as_ref().is_some_and(|t| {
                        t.task.started_on > date
                            || days.and_then(|d| t.task.started_on.checked_add_days(d))
                                != Some(t.task.completes_on)
                            || !self.target_still_valid(tag, node, t, date)
                    })
                {
                    return Err(format!(
                        "game.trade_propagation.{tag}.{node}: invalid order"
                    ));
                }
            }
        }
        let previous = self
            .propagation_states()
            .map(|(tag, _)| tag.clone())
            .collect::<Vec<_>>();
        for tag in previous {
            self.country_mut(&tag).unwrap().faith_resources.propagation = None;
        }
        for (tag, state) in saved {
            self.country_mut(&tag).unwrap().faith_resources.propagation = Some(Box::new(state));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Country, MerchantAssignment, Province, ProvinceKind, TradeGraph, TradeNode, World,
        script::ScriptCatalog, world::trade::test_fixtures::military_rules,
    };

    fn market() -> World {
        let mut actor = Country::new("AAA");
        actor.religion = Some("sky".into());
        actor.capital = Some(1);
        actor.finances.refund(Money::from(1000));
        actor
            .merchants
            .insert("bay".into(), MerchantAssignment::Collect);
        let mut owner = Country::new("BBB");
        owner.capital = Some(4);
        owner.religion = Some("leaf".into());
        let provinces = (1..=5)
            .map(|id| {
                let mut p = Province::new(ProvinceKind::Land);
                p.owner = Some(if id == 4 { "BBB" } else { "AAA" }.into());
                p.controller = p.owner.clone();
                p.religion = Some(if id == 1 { "sky" } else { "leaf" }.into());
                p.development.tax = Some(3);
                p.development.production = Some(1);
                p.development.manpower = Some(1);
                (id, p)
            })
            .collect();
        let mut catalog = ScriptCatalog::default();
        let rule = catalog
            .faith_rules
            .propagate_religion
            .get_or_insert_default();
        rule.base_conversion_speed = Money::TWO;
        rule.factor = Money::from(5);
        rule.add_weight(Money::ZERO, TriggerExpr::ProvinceId(4), None, None);
        rule.add_weight(Money::from(10), TriggerExpr::ProvinceId(3), None, None);
        World::new([actor, owner], provinces, 1..=5, [], military_rules(), [])
            .unwrap()
            .with_trade_graph(
                TradeGraph::new(BTreeMap::from([(
                    "bay".into(),
                    TradeNode {
                        members: [4, 3, 2, 1].into(),
                        ..Default::default()
                    },
                )]))
                .unwrap(),
            )
            .with_religion_rules(ReligionRules {
                faiths: ["sky", "leaf"]
                    .map(|id| {
                        (
                            id.into(),
                            Faith {
                                group: id.into(),
                                ..Default::default()
                            },
                        )
                    })
                    .into(),
                ..Default::default()
            })
            .with_script_catalog(catalog)
    }

    #[test]
    fn church_center_and_trade_policy_reserve_independent_targets() {
        let date = GameDate::new(1500, 1, 6).unwrap();
        let mut w = market()
            .with_state_maintenance(
                Default::default(),
                500,
                (1..=5).map(|id| (id, [id, 1])).collect(),
            )
            .unwrap();
        let mut catalog = w.script_catalog().clone();
        catalog.faith_rules.centers.insert(
            "sky".into(),
            crate::CenterRule {
                distance: 2,
                speed_micro: 50_000_000,
                base: 2_000_000,
                weights: vec![],
            },
        );
        w = w.with_script_catalog(catalog);
        w.papacy.reformation_centers.insert(1, "sky".into());
        w.activate_trade_propagation("AAA", "bay", date, 0, 8, true)
            .unwrap();
        let saved = w.capture_trade_propagation();
        let funds = w.country("AAA").unwrap().finances.treasury();
        let trade = saved["AAA"].tasks["bay"].target.as_ref().unwrap().province;
        w.spread_reformation(date);
        let target = w.church.centers[&1].target.unwrap();
        assert_ne!(target, trade);
        assert!(
            !w.quote_trade_propagation("AAA", "bay", date)
                .iter()
                .any(|(p, _)| *p == target)
        );
        w.spread_reformation(date.checked_add_months(1).unwrap());
        assert_eq!(w.provinces[&target].religion.as_deref(), Some("sky"));
        assert_eq!(w.capture_trade_propagation(), saved);
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), funds);
    }

    #[test]
    fn propagation_restarts_after_transfer_and_ends_on_state_religion_change() {
        let mut w = market();
        let date = GameDate::new(1500, 1, 6).unwrap();
        w.activate_trade_propagation("AAA", "bay", date, 0, 8, true)
            .unwrap();
        let target = |world: &World| {
            world
                .trade_propagation("AAA", "bay")
                .unwrap()
                .target
                .clone()
        };
        let original = target(&w).unwrap();
        let later = date.checked_add_days(2).unwrap();
        w.transfer_debug_province(original.province, "BBB", false, later, None);
        w.transfer_debug_province(original.province, "AAA", false, later, None);
        assert!(target(&w).is_none());
        w.advance_conversions(later);
        assert_eq!(target(&w).unwrap().task.started_on, later);
        w.change_state_religion("AAA", "leaf", later, crate::FaithChangeOrigin::Manual, None)
            .unwrap();
        assert!(w.trade_propagation("AAA", "bay").is_none());
    }

    #[test]
    fn propagation_reserves_only_the_target_and_replays_across_withdrawal() {
        let date = GameDate::new(1500, 1, 6).unwrap();
        let later = date.checked_add_days(2).unwrap();
        let mut w = market();
        let start = |w: &mut World, date| {
            w.activate_trade_propagation("AAA", "bay", date, 0, 8, true)
                .unwrap()
        };
        let target = |w: &World| {
            w.capture_trade_propagation()["AAA"].tasks["bay"]
                .target
                .clone()
                .unwrap()
        };
        let mut direct = w.clone();
        start(&mut direct, date);
        for _ in 0..3 {
            assert_eq!(
                w.quote_trade_propagation("AAA", "bay", date),
                [(2, Money::from(5)), (3, Money::from(50))]
            );
        }
        let funds = w.country("AAA").unwrap().finances.treasury();
        start(&mut w, date);
        start(&mut w, later);
        assert_eq!(
            direct.capture_trade_propagation(),
            w.capture_trade_propagation()
        );
        let first = target(&w);
        assert_eq!(first.task.progress(later).progress_permille, 500);
        assert_eq!(w.missionaries("AAA"), Some((1, 0)));
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), funds);
        assert_eq!(
            w.quote_conversion("AAA", first.province, date),
            Err(E::AlreadyAssigned)
        );

        let state = w.capture_trade_propagation();
        let mut restored = market();
        restored
            .restore_trade_propagation(state.clone(), later)
            .unwrap();
        let mut bad = state.clone();
        bad.get_mut("AAA")
            .unwrap()
            .tasks
            .get_mut("bay")
            .unwrap()
            .target
            .as_mut()
            .unwrap()
            .province = 5;
        assert!(restored.restore_trade_propagation(bad, later).is_err());
        assert_eq!(restored.capture_trade_propagation(), state);
        for game in [&mut w, &mut restored] {
            game.advance_conversions(first.task.completes_on);
            assert_eq!(
                game.province(first.province).unwrap().religion.as_deref(),
                Some("sky")
            );
            game.advance_conversions(date.checked_add_days(5).unwrap());
            assert_ne!(target(game).province, first.province);
        }
        assert_eq!(
            restored.capture_trade_propagation(),
            w.capture_trade_propagation()
        );

        assert!(direct.withdraw_trade_propagation("AAA", "bay"));
        direct
            .start_conversion("AAA", first.province, date)
            .unwrap();
        start(&mut direct, date);
        assert_ne!(target(&direct).province, first.province);
        assert_eq!(direct.missionaries("AAA"), Some((1, 1)));
        direct.set_merchant("AAA", "bay".into(), None).unwrap();
        direct.advance_conversions(later);
        assert!(direct.capture_trade_propagation()["AAA"].tasks.is_empty());
    }
}
