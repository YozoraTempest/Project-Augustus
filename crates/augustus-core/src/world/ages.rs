// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    AbsolutismAction, AgeDef, AgeError as E, AgeModifierHook, DirtyDomains as D, EventKind,
    EventSink, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, Money, World,
    events::emit,
    revolution_types::EffectiveAuthority,
    script::{Evaluator, ScopeContext, TriggerExpr},
};

fn reads_discovery(expr: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    match expr {
        HasDiscovered(_) => true,
        And(terms) | Or(terms) | CalcTrueIf { terms, .. } => terms.iter().any(reads_discovery),
        TriggerIf { limit, body } => reads_discovery(limit) || reads_discovery(body),
        Not(body)
        | ScriptDescription(_, body)
        | HiddenTrigger(body)
        | Scope(_, body)
        | GeoScope { body, .. }
        | CountOwned { body, .. }
        | NumOfOwnedProvincesWith { body, .. }
        | InstitutionOrigin(_, body)
        | AnyElector(body)
        | AllStateProvince(body)
        | AllSubjectCountry(body)
        | AnyOwnedProvince(body)
        | AllOwnedProvince(body)
        | AnyCountry(body)
        | AllCountry(body)
        | AnyNeighborCountry(body)
        | AllNeighborCountry(body)
        | AnyNeighborProvince(body)
        | AnySubjectCountry(body)
        | AnyFriendlyCoastBorderProvince(body) => reads_discovery(body),
        _ => false,
    }
}

impl World {
    pub(super) fn starting_age_index(&self, date: GameDate) -> Option<usize> {
        let eval = Evaluator::new(self, date, None);
        let global = ScopeContext::country("");
        self.age_rules.definitions.iter().rposition(|a| {
            i32::from(a.start_year) <= i32::from(date.year())
                && eval.eval_bool(&global, &a.can_start)
        })
    }

    pub(super) fn current_age_def(&self) -> Option<&AgeDef> {
        self.age_rules
            .definitions
            .iter()
            .find(|a| a.id == self.ages.current_age)
    }

    pub(super) fn apply_age_modifiers(
        &mut self,
        hooks: &[AgeModifierHook],
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        if hooks.is_empty() {
            return;
        }
        let land = self.owned_land.clone();
        for tag in land.keys() {
            let scope = ScopeContext::country(tag);
            for hook in hooks {
                if Evaluator::new(self, date, humans).eval_bool(&scope, &hook.limit) {
                    for effect in &hook.effects {
                        self.script_change(&scope, effect, date, sink.as_deref_mut())
                            .expect("age hooks only add permanent or remove country modifiers");
                    }
                }
            }
        }
    }

    // Apply exact dates before any daily or monthly consumer reads modifiers.
    pub(crate) fn advance_age_dates(&mut self, date: GameDate) {
        self.expire_papal_actions(date);
        for (id, faith) in &self.religion_rules.faiths {
            if !self.papacy_rules.papal_tag.is_empty()
                && (id == self.reformation_faith() || id == "reformed")
            {
                continue;
            }
            if faith
                .enable_date
                .is_some_and(|d| d == date || (date.day() == 1 && d < date))
                && !self.enabled_religions.contains(id)
            {
                self.enabled_religions.insert(id.clone());
                self.change_log.mark(D::AGES);
            }
        }
        let mut expired = Vec::new();
        for (tag, state) in &mut self.ages.countries {
            if state.golden_age_until.is_some_and(|until| date >= until) {
                state.golden_age_until = None;
                expired.push(tag.clone());
            }
        }
        for tag in expired {
            self.golden_age_changed(&tag);
        }
    }

    fn golden_age_changed(&mut self, tag: &str) {
        self.change_log.country(D::AGES | D::MODIFIERS, tag);
        if self.uses_revolutionary_zeal(tag) {
            self.refresh_revolution_authority(tag);
            self.change_log.country(D::REVOLUTION, tag);
        }
    }

    pub(crate) fn settle_ages(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        let rules = self.age_rules.clone();
        let current = rules
            .definitions
            .iter()
            .position(|a| a.id == self.ages.current_age);
        let starts = |age: &AgeDef| {
            Evaluator::new(self, date, humans).eval_bool(&ScopeContext::country(""), &age.can_start)
        };
        let (age, changed) = if self.ages.current_age.is_empty() {
            let Some(first) = rules.definitions.first() else {
                return;
            };
            if i32::from(date.year()) < i32::from(first.start_year) || !starts(first) {
                return;
            }
            (first, true)
        } else if let Some(index) = current {
            let age = &rules.definitions[index];
            match (
                rules.definitions.get(index + 1),
                self.ages.transition_started_on,
            ) {
                (Some(next), Some(start))
                    if start
                        .checked_add_months(rules.usher_in_months.into())
                        .is_some_and(|d| date >= d) =>
                {
                    for (tag, state) in &mut self.ages.countries {
                        state.splendor = 0;
                        state.abilities.clear();
                        state.completed_objectives.clear();
                        self.change_log.country(D::AGES | D::MODIFIERS, tag);
                    }
                    (next, true)
                }
                (Some(next), None) if starts(next) => {
                    self.ages.transition_started_on = Some(date);
                    self.change_log.mark(D::AGES);
                    emit(sink.as_deref_mut(), date, || {
                        EventKind::AgeTransitionStarted {
                            age_id: next.id.clone(),
                        }
                    });
                    (age, false)
                }
                _ => (age, false),
            }
        } else {
            return;
        };
        if changed {
            self.ages.current_age.clone_from(&age.id);
            self.ages.transition_started_on = None;
            self.apply_age_modifiers(&rules.new_age_modifiers, date, humans, sink.as_deref_mut());
            self.change_log.mark(D::AGES | D::MODIFIERS);
            emit(sink, date, || EventKind::AgeChanged {
                age_id: age.id.clone(),
            });
        }
        let land = self.owned_land.clone();
        let tags: Vec<_> = land.keys().collect();
        let sources = age
            .objectives
            .iter()
            .any(|o| reads_discovery(&o.allow) || reads_discovery(&o.condition))
            .then(|| self.sight_sources_by_country());

        // 目标和修正可读取前一个国家刚更新的辉煌值；只有视野投影独立于这些写入。
        // Limit temporary level maps to 8 MiB per pass on large modded maps.
        let width = self.active_provinces.last().copied().unwrap_or(0) as usize + 1;
        for batch in tags.chunks((8 * 1024 * 1024 / width).max(1)) {
            let mut visibility = sources
                .as_ref()
                .map(|index| self.batch_visibility(batch, index))
                .into_iter()
                .flatten();
            for &tag in batch {
                let discovery = visibility
                    .next()
                    .map(|levels| std::cell::OnceCell::from((tag.clone(), levels)));
                let mut eval = Evaluator::new(self, date, humans);
                eval.discovery = discovery.as_ref();
                let scope = ScopeContext::country(tag);
                let objectives: std::collections::BTreeSet<_> = age
                    .objectives
                    .iter()
                    .filter(|o| {
                        eval.eval_bool(&scope, &o.allow) && eval.eval_bool(&scope, &o.condition)
                    })
                    .map(|o| o.id.clone())
                    .collect();
                // The first income belongs to the first full month in the new age.
                let gain = if changed {
                    0
                } else {
                    let amount = Money::from(rules.base_monthly_splendor)
                        + Money::from(rules.objective_monthly_splendor)
                            * Money::from(objectives.len() as u64)
                        + self.country_flat(tag, ModifierKey::MonthlySplendor);
                    u32::try_from(amount.floor().max(Money::ZERO)).unwrap_or(u32::MAX)
                };
                if gain == 0 && objectives.is_empty() && !self.ages.countries.contains_key(tag) {
                    continue;
                }
                let state = self.ages.countries.entry(tag.clone()).or_default();
                let splendor = state.splendor.saturating_add(gain);
                if state.completed_objectives != objectives || state.splendor != splendor {
                    state.completed_objectives = objectives;
                    state.splendor = splendor;
                    self.change_log.country(D::AGES, tag);
                }
            }
        }
    }

    pub(crate) fn unlock_age_ability(
        &mut self,
        tag: &str,
        id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        self.country(tag).ok_or(E::UnknownCountry)?;
        let rules = self.age_rules.clone();
        let ability = rules
            .definitions
            .iter()
            .find(|a| a.id == self.ages.current_age)
            .and_then(|a| a.abilities.iter().find(|b| b.id == id))
            .ok_or_else(|| {
                if rules
                    .definitions
                    .iter()
                    .any(|a| a.abilities.iter().any(|b| b.id == id))
                {
                    E::WrongAge
                } else {
                    E::UnknownAbility
                }
            })?;
        let state = self.ages.countries.get(tag);
        if state.is_some_and(|s| s.abilities.contains(id)) {
            return Err(E::AlreadyUnlocked);
        }
        if state.map_or(0, |s| s.splendor) < rules.ability_cost {
            return Err(E::InsufficientSplendor);
        }
        if !Evaluator::new(self, date, humans)
            .eval_bool(&ScopeContext::country(tag), &ability.allow)
        {
            return Err(E::NotAllowed);
        }
        self.country_effects(
            tag,
            &ability.effects,
            date,
            humans,
            sink.as_deref_mut(),
            |world| {
                let state = world.ages.countries.entry(tag.into()).or_default();
                state.splendor -= rules.ability_cost;
                state.abilities.insert(id.into());
            },
        )
        .map_err(|_| E::NotAllowed)?;
        self.change_log.country(D::AGES | D::MODIFIERS, tag);
        emit(sink, date, || EventKind::AgeAbilityUnlocked {
            country: tag.into(),
            ability_id: id.into(),
        });
        Ok(())
    }

    pub(crate) fn start_golden_age(
        &mut self,
        tag: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        self.country(tag).ok_or(E::UnknownCountry)?;
        let state = self
            .ages
            .countries
            .get_mut(tag)
            .ok_or(E::InsufficientObjectives)?;
        if state.has_had_golden_age {
            return Err(E::GoldenAgeUsed);
        }
        if state.completed_objectives.len() < 3 {
            return Err(E::InsufficientObjectives);
        }
        state.has_had_golden_age = true;
        state.golden_age_until = date
            .checked_add_months(u32::from(self.age_rules.golden_era_years) * 12)
            .or_else(|| GameDate::new(i16::MAX, 12, 31))
            .filter(|end| *end > date);
        self.golden_age_changed(tag);
        emit(sink, date, || EventKind::GoldenAgeStarted {
            country: tag.into(),
        });
        Ok(())
    }

    /// 预览当前时代一次行动后的专制余额（千分点）。未声明的行动保持原值。
    pub fn absolutism_after_action(&self, tag: &str, action: AbsolutismAction) -> Option<u32> {
        let current = self.country(tag)?.absolutism_milli;
        if self.uses_revolutionary_zeal(tag) {
            return Some(self.dormant_absolutism(tag).unwrap_or(current));
        }
        let delta = self
            .current_age_def()
            .and_then(|age| age.absolutism_actions.get(&action));
        Some(delta.map_or(current, |delta| {
            self.adjusted_absolutism(tag, delta.saturating_mul(1000))
        }))
    }

    pub(super) fn absolutism_action(&mut self, tag: &str, action: AbsolutismAction) {
        if let Some(next) = self.absolutism_after_action(tag, action) {
            self.set_absolutism(tag, next);
        }
    }

    pub(super) fn adjust_absolutism(&mut self, tag: &str, delta: i32) {
        self.set_absolutism(tag, self.adjusted_absolutism(tag, delta));
    }

    fn adjusted_absolutism(&self, tag: &str, delta: i32) -> u32 {
        self.countries[tag]
            .absolutism_milli
            .saturating_add_signed(delta)
            .min(self.max_absolutism(tag) * 1000)
    }

    fn set_absolutism(&mut self, tag: &str, next: u32) {
        if !self.uses_revolutionary_zeal(tag) && next != self.countries[tag].absolutism_milli {
            self.countries.get_mut(tag).unwrap().absolutism_milli = next;
            self.change_log.country(D::AGES | D::MODIFIERS, tag);
        }
    }

    pub(super) fn collect_age_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        sources: u8,
        out: &mut ModifierAccumulator,
    ) {
        use super::sources::age;

        let mut add = |values: &[(ModifierKey, ModifierValue)],
                       scale: u32,
                       source: &dyn Fn() -> ModifierSource| {
            for &(k, value) in values {
                if k != key {
                    continue;
                }
                let value = if scale == 100_000 {
                    value
                } else {
                    match value {
                        ModifierValue::Flat(v) => {
                            ModifierValue::Flat(v * Money::from(scale) / Money::from(100_000))
                        }
                        ModifierValue::Permille(v) => ModifierValue::Permille(
                            (i128::from(v) * i128::from(scale) / 100_000) as i64,
                        ),
                    }
                };
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: source(),
                    value,
                });
            }
        };
        if sources & (age::GOLDEN | age::ABILITY) != 0
            && let Some(state) = self.ages.countries.get(tag)
        {
            if sources & age::GOLDEN != 0 && state.golden_age_until.is_some() {
                add(&self.age_rules.golden_era_modifiers, 100_000, &|| {
                    ModifierSource::GoldenEra
                });
            }
            if sources & age::ABILITY != 0
                && !state.abilities.is_empty()
                && let Some(age) = self.current_age_def()
            {
                for a in &age.abilities {
                    if state.abilities.contains(&a.id) {
                        add(&a.modifiers, 100_000, &|| ModifierSource::AgeAbility {
                            id: a.id.clone(),
                        });
                    }
                }
            }
        }
        // with_revolution 可重设热忱定义。仍以当前两表判断，热忱能压制专制度。
        let zeal = &self.revolution.zeal_modifiers;
        let absolutism = &self.age_rules.absolutism_modifiers;
        if zeal.iter().chain(absolutism).any(|(k, _)| *k == key) {
            let (mode, points) = self.effective_authority(tag);
            let scale = points.0 as u32;
            match mode {
                EffectiveAuthority::Zeal => add(zeal, scale, &|| ModifierSource::TimedModifier {
                    id: "revolutionary_zeal".into(),
                }),
                EffectiveAuthority::Absolutism if scale > 0 => {
                    add(absolutism, scale, &|| ModifierSource::Absolutism {
                        permille: scale / 100,
                    });
                }
                _ => {}
            }
        }
        if sources & age::TARGET != 0 && self.revolution_enabled() && self.is_revolution_target(tag)
        {
            add(&self.revolution.target_modifiers, 100000, &|| {
                ModifierSource::TimedModifier {
                    id: "revolution_target".into(),
                }
            });
        }
        if sources & age::DISASTER != 0
            && let Some(def) = self.active_disaster_def(tag)
        {
            add(&def.modifiers, 100_000, &|| ModifierSource::Disaster {
                id: def.id.clone(),
            });
        }
    }
}
