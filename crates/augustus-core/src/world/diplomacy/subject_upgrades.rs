// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, Money, SubjectUpgradeError, SubjectUpgradeRules, World,
    events::EventSink,
    script::{Evaluator, ScopeContext, ScopeTarget, ScriptError},
};
use std::collections::BTreeMap;

fn context(overlord: &str, subject: &str) -> ScopeContext {
    let mut context = ScopeContext::country(subject);
    context.from = ScopeTarget::Country(overlord.into());
    context
}

impl World {
    pub(crate) fn subject_upgrade_price(&self, tie: &crate::SubjectRelation, base: Money) -> Money {
        if tie.kind != crate::SubjectKind::Colony {
            return base;
        }
        let factor = self.country_factor(
            &tie.overlord,
            ModifierKey::ColonialSubjectTypeUpgradeCostModifier,
        );
        (base * Money::new(factor, 3)).trunc_with_scale(3)
    }

    /// Quotes the treasury cost after checking the direct relationship and the script at `date`.
    pub fn quote_subject_upgrade(
        &self,
        overlord: &str,
        subject: &str,
        id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<Money, SubjectUpgradeError> {
        let country = self
            .country(overlord)
            .ok_or(SubjectUpgradeError::NotOverlord)?;
        let relation = self
            .diplomacy
            .subject(subject)
            .filter(|tie| tie.overlord == overlord && self.country(subject).is_some())
            .ok_or(SubjectUpgradeError::NotOverlord)?;
        let rules = self
            .diplomacy_rules
            .subject_upgrades
            .get(id)
            .ok_or(SubjectUpgradeError::UnknownUpgrade)?;
        if relation.upgrades.contains(id) {
            return Err(SubjectUpgradeError::AlreadyApplied);
        }
        if rules.cost < Money::ZERO
            || rules.can_upgrade_trigger.as_ref().is_some_and(|condition| {
                !Evaluator::new(self, date, humans)
                    .eval_bool(&context(overlord, subject), condition)
            })
        {
            return Err(SubjectUpgradeError::Requirements);
        }
        let mut unsupported = Vec::new();
        for effect in rules.effect.iter().chain(&rules.removed_effect) {
            if !effect.has_scoped_body() {
                effect.unsupported_writes(&mut unsupported);
            }
        }
        if !unsupported.is_empty() {
            return Err(SubjectUpgradeError::Requirements);
        }
        let cost = self.subject_upgrade_price(relation, rules.cost);
        if cost > Money::ZERO && country.finances.treasury() < cost {
            return Err(SubjectUpgradeError::InsufficientTreasury);
        }
        Ok(cost)
    }

    /// Purchases an upgrade once; treasury, scripted effects and relation state commit together.
    pub fn apply_subject_upgrade(
        &mut self,
        overlord: &str,
        subject: &str,
        id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), SubjectUpgradeError> {
        let cost = self.quote_subject_upgrade(overlord, subject, id, date, humans)?;
        let rules = &self.diplomacy_rules.subject_upgrades[id];
        let mut candidate = self.clone();
        let mut events = EventSink::for_commit();
        if cost != Money::ZERO {
            candidate
                .country_mut(overlord)
                .expect("quoted country")
                .finances
                .spend(cost);
            candidate.change_log.country(D::TREASURY, overlord);
        }
        if !rules.effect.is_empty() {
            candidate.diplomatic_script_effects(
                &mut context(overlord, subject),
                &rules.effect,
                date,
                humans,
                Some(&mut events),
            )?;
        }
        let tie = candidate
            .diplomacy
            .subjects
            .get_mut(subject)
            .filter(|tie| tie.overlord == overlord)
            .ok_or(SubjectUpgradeError::NotOverlord)?;
        if tie.upgrades.is_empty() {
            candidate
                .subject_upgrade_ties
                .entry(overlord.to_owned())
                .or_default()
                .insert(subject.to_owned());
        }
        tie.upgrades.insert(id.into());
        candidate.mark_subject_upgrade_changed(overlord, subject);
        *self = candidate;
        if let Some(sink) = sink {
            for event in events.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(())
    }

    /// Checks that `overlord` can revoke the active upgrade `id` from its direct `subject`.
    pub fn quote_revoke_subject_upgrade(
        &self,
        overlord: &str,
        subject: &str,
        id: &str,
    ) -> Result<(), SubjectUpgradeError> {
        let tie = self
            .diplomacy
            .subject(subject)
            .filter(|tie| {
                tie.overlord == overlord
                    && self.country(overlord).is_some()
                    && self.country(subject).is_some()
            })
            .ok_or(SubjectUpgradeError::NotOverlord)?;
        if !self.diplomacy_rules.subject_upgrades.contains_key(id) {
            return Err(SubjectUpgradeError::UnknownUpgrade);
        }
        if !tie.upgrades.contains(id) {
            return Err(SubjectUpgradeError::NotApplied);
        }
        Ok(())
    }

    /// Revokes one upgrade at `date`, applying its scripted removal effects and events atomically.
    pub fn revoke_subject_upgrade(
        &mut self,
        overlord: &str,
        subject: &str,
        id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), SubjectUpgradeError> {
        self.quote_revoke_subject_upgrade(overlord, subject, id)?;
        Ok(self.remove_subject_upgrades(subject, Some(id), date, humans, sink)?)
    }

    /// Runs removal effects while the old relationship still resolves both script scopes.
    pub fn clear_subject_upgrades(
        &mut self,
        subject: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), SubjectUpgradeError> {
        Ok(self.clear_subject_upgrade_effects(subject, date, sink)?)
    }

    pub(in crate::world) fn clear_subject_upgrade_effects(
        &mut self,
        subject: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), ScriptError> {
        self.remove_subject_upgrades(subject, None, date, None, sink)
    }

    fn remove_subject_upgrades(
        &mut self,
        subject: &str,
        id: Option<&str>,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), ScriptError> {
        let Some(tie) = self
            .diplomacy
            .subject(subject)
            .filter(|tie| !tie.upgrades.is_empty())
        else {
            return Ok(());
        };
        let mut candidate = self.clone();
        let active = &mut candidate
            .diplomacy
            .subjects
            .get_mut(subject)
            .expect("existing subject")
            .upgrades;
        // A removal hook may end the relationship and reenter upgrade cleanup.
        if let Some(id) = id {
            active.remove(id);
        } else {
            active.clear();
        }
        if active.is_empty()
            && let Some(subjects) = candidate.subject_upgrade_ties.get_mut(&tie.overlord)
        {
            subjects.remove(subject);
            if subjects.is_empty() {
                candidate.subject_upgrade_ties.remove(&tie.overlord);
            }
        }
        let mut events = EventSink::for_commit();
        for active_id in tie
            .upgrades
            .iter()
            .filter(|active| id.is_none_or(|id| active.as_str() == id))
        {
            if let Some(rules) = self.diplomacy_rules.subject_upgrades.get(active_id)
                && !rules.removed_effect.is_empty()
            {
                candidate.diplomatic_script_effects(
                    &mut context(&tie.overlord, subject),
                    &rules.removed_effect,
                    date,
                    humans,
                    Some(&mut events),
                )?;
            }
        }
        candidate.mark_subject_upgrade_changed(&tie.overlord, subject);
        *self = candidate;
        if let Some(sink) = sink {
            for event in events.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(())
    }

    /// Active scripted modifiers for the country as either the subject or the overlord.
    pub fn subject_upgrade_modifiers<'a>(
        &'a self,
        tag: &'a str,
    ) -> impl Iterator<Item = (ModifierKey, ModifierValue)> + 'a {
        self.subject_upgrade_contributions(tag)
            .flat_map(|(_, _, modifiers)| modifiers)
            .map(|(&key, &value)| (key, value))
    }

    /// 将每个直属属国为宗主国 `tag` 提供的 `key` 修正计入 `modifiers`。
    pub(in crate::world) fn collect_subject_overlord_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        let mut add = |type_id: &str| {
            if let Some(rules) = self.diplomacy_rules.subject_types.get(type_id) {
                for &(entry, value) in &rules.modifier_overlord {
                    if entry == key {
                        modifiers.push(ModifierEntry {
                            scope: ModifierScope::Country,
                            source: ModifierSource::SubjectStatus { kind: rules.kind },
                            value,
                        });
                    }
                }
            }
        };
        for tie in self
            .diplomacy
            .subjects
            .values()
            .filter(|tie| tie.overlord == tag)
        {
            add(tie.script_type_id());
        }
        for owner in self.diplomacy.tributary_overlords.values() {
            if owner == tag {
                add("tributary_state");
            }
        }
    }

    /// Adds active country modifiers and identifies the upgrade and subject that provide each one.
    pub(in crate::world) fn collect_subject_upgrade_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        for (subject, id, entries) in self.subject_upgrade_contributions(tag) {
            if let Some(&value) = entries.get(&key) {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::SubjectUpgrade {
                        upgrade_id: id.to_owned(),
                        subject_tag: subject.to_owned(),
                    },
                    value,
                });
            }
        }
    }

    fn subject_upgrade_contributions<'a>(
        &'a self,
        tag: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a str, &'a BTreeMap<ModifierKey, ModifierValue>)> + 'a
    {
        self.subject_upgrades_on(tag)
            .map(move |(id, rules)| (tag, id, &rules.modifier_subject))
            .chain(self.upgraded_subjects_of(tag).flat_map(move |subject| {
                self.subject_upgrades_on(subject)
                    .map(move |(id, rules)| (subject, id, &rules.modifier_overlord))
            }))
    }

    /// Additive liberty desire in percentage points, before the final 0–100 clamp.
    pub fn subject_upgrade_liberty_desire(&self, subject: &str) -> Money {
        self.subject_upgrades_on(subject)
            .map(|(_, rules)| rules.liberty_desire_subject)
            .chain(
                self.upgraded_subjects_of(subject)
                    .flat_map(|tag| self.subject_upgrades_on(tag))
                    .map(|(_, rules)| rules.liberty_desire_overlord),
            )
            .sum()
    }

    fn subject_upgrades_on<'a>(
        &'a self,
        subject: &str,
    ) -> impl Iterator<Item = (&'a str, &'a SubjectUpgradeRules)> + use<'a> {
        self.diplomacy
            .subject(subject)
            .into_iter()
            .flat_map(|tie| &tie.upgrades)
            .filter_map(|id| {
                self.diplomacy_rules
                    .subject_upgrades
                    .get(id)
                    .map(|rules| (id.as_str(), rules))
            })
    }

    fn upgraded_subjects_of<'a>(
        &'a self,
        overlord: &str,
    ) -> impl Iterator<Item = &'a str> + use<'a> {
        self.subject_upgrade_ties
            .get(overlord)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    /// Rebuilds the upgrade index after installing an opening or restored diplomatic state.
    pub(in crate::world) fn reindex_subject_upgrade_ties(&mut self) {
        self.subject_upgrade_ties.clear();
        for (subject, tie) in &self.diplomacy.subjects {
            if !tie.upgrades.is_empty() {
                self.subject_upgrade_ties
                    .entry(tie.overlord.clone())
                    .or_default()
                    .insert(subject.clone());
            }
        }
    }

    fn mark_subject_upgrade_changed(&mut self, overlord: &str, subject: &str) {
        for tag in [overlord, subject] {
            self.reconcile_sailors(tag);
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS | D::MANPOWER | D::MILITARY, tag);
        }
    }
}
