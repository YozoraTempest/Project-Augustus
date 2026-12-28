// SPDX-License-Identifier: GPL-3.0-only

use super::{GreatPowers, Membership, MembershipEdge};
use crate::{
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, MonarchPowerKind, SaveError, World,
    revolution_types::{
        CountryInstance, CountryStatus, GreatPowerRules, ScoreInput, SubjectDevelopment,
    },
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default)]
pub struct GreatPowersState {
    pub(in crate::world) rules: Option<GreatPowerRules>,
    pub(in crate::world) modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub(crate) standings: GreatPowers,
    pub(crate) alliance_version: u64,
    pub(crate) influences: super::influence_debt::Influences,
    development: BTreeMap<String, u64>,
    subjects: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GreatPowerHistory {
    pub(crate) alliance_version: u64,
    pub(crate) influences: super::influence_debt::Influences,
    pub(in crate::world) generations: crate::world::identity::IdentityHistory,
    grace: Vec<(CountryInstance, GameDate, GameDate)>,
}

impl World {
    pub fn with_great_powers(
        mut self,
        rules: GreatPowerRules,
        modifiers: Vec<(ModifierKey, ModifierValue)>,
        date: GameDate,
    ) -> Self {
        self.modifier_date = Some(date);
        self.great_powers = GreatPowersState {
            rules: Some(rules),
            standings: GreatPowers::new(rules),
            modifiers,
            ..Default::default()
        }
        .into();
        self.rebuild_great_power_inputs(date, false);
        self
    }

    pub fn great_powers_enabled(&self) -> bool {
        self.great_powers.rules.is_some()
    }

    pub fn is_great_power(&self, tag: &str) -> Option<bool> {
        self.great_powers.rules.as_ref()?;
        self.country(tag)?;
        if self.shadow_target.is_some() {
            return Some(self.shadow_great_powers.badges.contains_key(tag));
        }
        let board = &self.great_powers.standings;
        Some(
            board
                .score(tag)
                .is_some_and(|s| board.membership(&s.country).is_some()),
        )
    }

    pub fn great_power_rank(&self, tag: &str) -> Option<usize> {
        if self.shadow_target.is_some() {
            return self
                .projected_great_power(tag)
                .and_then(|r| r.rank)
                .or_else(|| self.shadow_great_powers.badges.get(tag)?.rank)
                .map(|r| r as usize);
        }
        let board = &self.great_powers.standings;
        match board.membership(&board.score(tag)?.country)? {
            Membership::Ordinary { rank } => Some(rank),
            Membership::Grace { .. } => None,
        }
    }

    pub fn great_power_expiry(&self, tag: &str) -> Option<GameDate> {
        if self.shadow_target.is_some() {
            return self.projected_great_power(tag)?.expires_on;
        }
        let board = &self.great_powers.standings;
        match board.membership(&board.score(tag)?.country)? {
            Membership::Grace { expires_on, .. } => Some(expires_on),
            Membership::Ordinary { .. } => None,
        }
    }

    pub fn num_of_great_powers(&self) -> Option<usize> {
        self.great_powers.rules.as_ref()?;
        self.shadow_target
            .is_none()
            .then(|| self.great_powers.standings.members().count())
    }

    pub(in crate::world) fn collect_great_power_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        for &(k, value) in &self.great_powers.modifiers {
            if k == key && self.is_great_power(tag) == Some(true) {
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::GreatPower,
                    value,
                });
            }
        }
    }

    fn raw_development(&self, owner: &str) -> u64 {
        self.owned_land_provinces(owner)
            .filter_map(|id| self.provinces[&id].development.total())
            .sum()
    }

    fn great_power_input(&self, tag: &str, date: GameDate) -> ScoreInput {
        let state = &self.great_powers;
        let country = self.country_instance(tag);
        let development = |owner: &str| state.development.get(owner).copied().unwrap_or_default();
        let status = if !self.owned_land.contains_key(tag) || tag == crate::REBEL_TAG {
            CountryStatus::Extinct
        } else if self.diplomacy.subject(tag).is_some() {
            CountryStatus::Subject
        } else if self.diplomacy.tributary_overlord(tag).is_some() {
            CountryStatus::Tributary
        } else {
            CountryStatus::Independent
        };
        let subjects = state
            .subjects
            .get(tag)
            .into_iter()
            .flatten()
            .map(|s| SubjectDevelopment {
                subject: self.country_instance(s),
                overlord: country.clone(),
                development: development(s),
                tributary: false,
            })
            .collect();
        // Use the highest next-level institution surcharge, excluding all other technology costs.
        use MonarchPowerKind::*;
        let penalty = [Adm, Dip, Mil]
            .into_iter()
            .filter_map(|branch| {
                let next = self
                    .country(tag)?
                    .technology_level(branch)?
                    .checked_add(1)?;
                Some(
                    self.institution_tech_penalty(tag, branch, next, date)
                        .permille_total,
                )
            })
            .max()
            .unwrap_or_default();
        ScoreInput {
            country,
            status,
            own_development: development(tag),
            subjects,
            institution_penalty_permille: penalty as u32,
        }
    }

    pub(crate) fn refresh_great_powers(&mut self, date: GameDate) {
        if !self.great_powers_enabled() || self.shadow_target.is_some() {
            return;
        }
        self.rebuild_great_power_inputs(date, true);
    }

    fn rebuild_great_power_inputs(&mut self, date: GameDate, notify: bool) {
        let tags = self
            .owned_land
            .keys()
            .chain(self.great_powers.development.keys())
            .cloned()
            .collect();
        self.refresh_great_power_tags(tags, date, notify);
    }

    pub(in crate::world) fn rescore_great_power(&mut self, tag: &str, date: GameDate) {
        if !self.great_powers_enabled() || self.shadow_target.is_some() {
            return;
        }
        let mut tags = BTreeSet::from([tag.to_owned()]);
        if let Some(tie) = self.diplomacy.subject(tag) {
            tags.insert(tie.overlord.clone());
        }
        let dev = self.raw_development(tag);
        self.great_powers.development.insert(tag.into(), dev);
        self.publish_great_power_inputs(tags, date, true)
    }

    pub(in crate::world) fn refresh_great_power_tags(
        &mut self,
        mut tags: BTreeSet<String>,
        date: GameDate,
        notify: bool,
    ) {
        if !self.great_powers_enabled() || self.shadow_target.is_some() {
            return;
        }
        // Ownership and subject ties can change in the same settlement. Expand
        // to both previous and current overlords before submitting a single batch.
        let mut subjects = BTreeMap::<String, Vec<String>>::new();
        for (tag, relation) in &self.diplomacy.subjects {
            subjects
                .entry(relation.overlord.clone())
                .or_default()
                .push(tag.clone());
        }
        let old = &self.great_powers.subjects;
        let mut affected = BTreeSet::new();
        for owner in old.keys().chain(subjects.keys()) {
            if old.get(owner) != subjects.get(owner) {
                affected.insert(owner.clone());
                affected.extend(old.get(owner).into_iter().flatten().cloned());
                affected.extend(subjects.get(owner).into_iter().flatten().cloned());
            }
        }
        tags.extend(affected);
        self.great_powers.subjects = subjects;
        let mut owners = BTreeSet::new();
        for tag in &tags {
            if self.owned_land.contains_key(tag) {
                let dev = self.raw_development(tag);
                self.great_powers.development.insert(tag.clone(), dev);
            } else {
                self.great_powers.development.remove(tag);
            }
            if let Some(tie) = self.diplomacy.subject(tag) {
                owners.insert(tie.overlord.clone());
            }
        }
        tags.extend(owners);
        self.publish_great_power_inputs(tags, date, notify);
    }

    fn publish_great_power_inputs(&mut self, tags: BTreeSet<String>, date: GameDate, notify: bool) {
        let inputs = tags
            .iter()
            .map(|tag| self.great_power_input(tag, date))
            .filter(|input| {
                let old = self.great_powers.standings.score(&input.country.tag);
                match input.status {
                    CountryStatus::Extinct | CountryStatus::Subject => old.is_some(),
                    _ => old.is_none_or(|s| {
                        s.country != input.country
                            || s.own_development != input.own_development
                            || s.institution_penalty_permille != input.institution_penalty_permille
                            || s.subject_development
                                != input.subjects.iter().map(|s| s.development).sum::<u64>()
                    }),
                }
            })
            .collect::<Vec<_>>();
        if !inputs.is_empty()
            || self
                .great_powers
                .standings
                .next_expiry()
                .is_some_and(|d| d <= date)
        {
            self.commit_great_powers(date, &inputs, notify);
        }
    }

    pub(crate) fn tick_great_powers(&mut self, date: GameDate) {
        if date.day() == 1 {
            self.refresh_great_powers(date)
        } else if self
            .great_powers
            .standings
            .next_expiry()
            .is_some_and(|d| d <= date)
        {
            self.commit_great_powers(date, &[], true);
        }
    }

    fn commit_great_powers(&mut self, date: GameDate, inputs: &[ScoreInput], notify: bool) {
        let edges = self
            .great_powers
            .standings
            .refresh(date, inputs)
            .expect("valid world development and calendar");
        if !notify {
            return;
        }
        let catalog = self.script_catalog.clone();
        for edge in edges {
            match edge {
                MembershipEdge::Lost(c) => {
                    if self.country(&c.tag).is_some() {
                        self.adjust_absolutism(&c.tag, 0);
                        let _ = self.country_effects(
                            &c.tag,
                            &catalog.lose_great_power,
                            date,
                            None,
                            None,
                            |_| {},
                        );
                    }
                    self.change_log.country(D::MODIFIERS, &c.tag);
                }
                MembershipEdge::Gained(c) => {
                    let _ = self.country_effects(
                        &c.tag,
                        &catalog.gain_great_power,
                        date,
                        None,
                        None,
                        |_| {},
                    );
                    self.change_log.country(D::MODIFIERS, &c.tag);
                }
            }
        }
        self.change_log.mark(D::GREAT_POWERS | D::SCRIPT);
    }

    pub fn capture_great_powers(&self) -> GreatPowerHistory {
        GreatPowerHistory {
            alliance_version: self.great_powers.alliance_version,
            influences: self.great_powers.influences.clone(),
            generations: self.capture_identity(),
            grace: self
                .great_powers
                .standings
                .members()
                .filter_map(|(c, m)| match m {
                    Membership::Grace {
                        fell_on,
                        expires_on,
                    } => Some((c.clone(), fell_on, expires_on)),
                    _ => None,
                })
                .collect(),
        }
    }

    pub fn restore_great_powers(
        &mut self,
        date: GameDate,
        mut history: GreatPowerHistory,
    ) -> Result<(), SaveError> {
        let invalid = || SaveError::InvalidDomain("game.great_powers".into());
        let identity = std::mem::take(&mut history.generations);
        let Some(rules) = self.great_powers.rules else {
            return if history == GreatPowerHistory::default() {
                self.restore_identity(identity)
            } else {
                Err(invalid())
            };
        };
        let mut next = self.clone();
        next.restore_identity(identity)?;
        next.great_powers = GreatPowersState {
            rules: Some(rules),
            modifiers: self.great_powers.modifiers.clone(),
            standings: GreatPowers::new(rules),
            alliance_version: history.alliance_version,
            influences: history.influences,
            ..Default::default()
        }
        .into();
        next.rebuild_great_power_inputs(date, false);
        for (country, fell, expires) in history.grace {
            let board = &mut next.great_powers.standings;
            if fell > date
                || expires <= date
                || fell.checked_add_months(u32::from(rules.grace_years) * 12) != Some(expires)
                || board
                    .score(&country.tag)
                    .is_none_or(|s| s.country != country)
                || board.membership(&country).is_some()
            {
                return Err(invalid());
            }
            board.restore_grace(country, fell, expires);
        }
        self.identity = next.identity;
        self.great_powers = next.great_powers;
        Ok(())
    }
}

impl GreatPowersState {
    pub(in crate::world) fn migrate(&mut self, m: &crate::identity::Move) {
        if self.rules.is_none() {
            return;
        }
        self.alliance_version += 1;
        m.account(&mut self.development);
        m.account(&mut self.subjects);
        for tags in self.subjects.values_mut() {
            for t in tags.iter_mut() {
                m.tag(t)
            }
            tags.sort();
        }
        self.standings.migrate(m);
        self.influences.migrate(m);
    }
}
