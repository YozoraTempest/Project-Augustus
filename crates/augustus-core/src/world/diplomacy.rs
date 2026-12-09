// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use crate::diplomacy::{
    AcceptanceFactor, AcceptanceReason, DIPLOMAT_RETURN_DAYS, DiplomacyError, DiplomacyState,
    DiplomatTask, DiplomaticAction, DiplomaticQuote, IMPROVE_DECAY_MILLI, IMPROVE_LIMIT_MILLI,
    IMPROVE_MONTHLY_MILLI, OpinionModifier, OpinionModifierKind, SubjectKind, alliance_key,
};
use crate::events::{EventKind, EventSink, emit};
use crate::{DirtyDomains as D, GameDate, World};

impl World {
    pub fn with_diplomacy(mut self, diplomacy: DiplomacyState) -> Self {
        self.diplomacy = diplomacy;
        self
    }

    pub fn diplomacy(&self) -> &DiplomacyState {
        &self.diplomacy
    }

    /// Opinion is directed from the observer towards the target, in thousandths of a point.
    pub fn opinion_milli(&self, observer: &str, target: &str) -> Option<i32> {
        let observer_state = self.country(observer)?;
        let target_state = self.country(target)?;
        let religion = match (&observer_state.religion, &target_state.religion) {
            (Some(left), Some(right)) if left == right => 25_000,
            (Some(_), Some(_)) => -10_000,
            _ => 0,
        };
        let pair = (observer.to_owned(), target.to_owned());
        let static_milli = religion
            + 50_000 * i64::from(self.diplomacy.allied(observer, target))
            + 50_000 * i64::from(self.diplomacy.subject_pair(observer, target))
            - 200_000 * i64::from(self.at_war(observer, target))
            + 25_000 * i64::from(self.diplomacy.historical_friends.contains(&pair))
            - 25_000 * i64::from(self.diplomacy.historical_rivals.contains(&pair));
        let modifiers: i64 = self
            .diplomacy
            .opinion_modifiers(observer, target)
            .iter()
            .map(|modifier| i64::from(modifier.value_milli))
            .sum();
        Some((static_milli + modifiers).clamp(-200_000, 200_000) as i32)
    }

    pub fn quote_diplomatic_action(
        &self,
        actor: &str,
        target: &str,
        action: DiplomaticAction,
        date: GameDate,
    ) -> DiplomaticQuote {
        match self.evaluate_diplomatic_action(actor, target, action, date) {
            Ok((_, quote)) => quote,
            Err(error) => DiplomaticQuote {
                allowed: false,
                accepted: false,
                score: 0,
                reasons: Vec::new(),
                error_code: Some(error.error_code()),
            },
        }
    }

    fn evaluate_diplomatic_action(
        &self,
        actor: &str,
        target: &str,
        action: DiplomaticAction,
        date: GameDate,
    ) -> Result<(usize, DiplomaticQuote), DiplomacyError> {
        use DiplomacyError as E;
        use DiplomaticAction as A;
        let actor_country = self.country(actor).ok_or(E::UnknownCountry)?;
        let target_country = self.country(target).ok_or(E::UnknownCountry)?;
        if actor == target {
            return Err(E::SameCountry);
        }
        let allied = self.diplomacy.allied(actor, target);
        let access = self.diplomacy.has_military_access(actor, target);
        let actor_subject = self.diplomacy.subject(actor).is_some();
        let target_subject = self.diplomacy.subject(target);
        let pool = self.diplomacy.diplomat_pool(actor);
        let improving = pool.tasks().iter().position(|task| matches!(task, DiplomatTask::ImprovingRelations { target: assigned } if assigned == target));
        let recalling = pool.tasks().iter().position(|task| match task {
            DiplomatTask::ImprovingRelations { target: assigned } => assigned == target,
            DiplomatTask::FabricatingClaim { target_country, .. } => target_country == target,
            _ => false,
        });
        match action {
            A::OfferAlliance if actor_subject || target_subject.is_some() => {
                return Err(E::SubjectRestricted);
            }
            A::OfferAlliance if allied => return Err(E::AlreadyAllied),
            A::BreakAlliance if !allied => return Err(E::NotAllied),
            A::RequestMilitaryAccess if access => return Err(E::AlreadyHasAccess),
            A::CancelMilitaryAccess if !access => return Err(E::NoAccess),
            A::SendImproveRelations if improving.is_some() => return Err(E::AlreadyImproving),
            A::DemandVassalization if actor_subject => return Err(E::SubjectRestricted),
            A::DemandVassalization if target_subject.is_some() => return Err(E::AlreadySubject),
            A::ReleaseSubject if !target_subject.is_some_and(|tie| tie.overlord == actor) => {
                return Err(E::NotOverlord);
            }
            _ => {}
        }
        if action != A::SendImproveRelations
            && date.checked_add_days(DIPLOMAT_RETURN_DAYS).is_none()
        {
            return Err(E::ReturnDateOutOfRange);
        }
        let slot = if action == A::RecallDiplomat {
            recalling.ok_or(E::NotImproving)?
        } else {
            pool.available_slot(date).ok_or(E::NoDiplomat)?
        };
        use AcceptanceFactor as F;
        let mut reasons = Vec::new();
        let mut add = |factor, score| reasons.push(AcceptanceReason { factor, score });
        let opinion = self.opinion_milli(target, actor).expect("known countries");
        let same_religion =
            actor_country.religion.is_some() && actor_country.religion == target_country.religion;
        let at_war = self.at_war(actor, target);
        match action {
            A::OfferAlliance => {
                let target_alliances = self
                    .diplomacy
                    .alliances
                    .iter()
                    .filter(|(left, right)| left == target || right == target)
                    .count() as i32;
                add(F::Base, -30);
                add(F::Opinion, opinion / 2_000);
                add(F::SameReligion, if same_religion { 10 } else { 0 });
                add(F::ExistingAlliances, -10 * target_alliances);
                add(
                    F::TargetAtWar,
                    if self.wars_of(target).next().is_some() {
                        -50
                    } else {
                        0
                    },
                );
                add(
                    F::RelativeArmyStrength,
                    self.relative_army_score(actor, target),
                );
                if at_war {
                    add(F::AtWar, -1_000);
                }
            }
            A::RequestMilitaryAccess => {
                add(F::Base, -10);
                add(F::Opinion, opinion / 2_000);
                add(
                    F::AlliedOrSubject,
                    if allied || self.diplomacy.subject_pair(actor, target) {
                        50
                    } else {
                        0
                    },
                );
                add(F::AtWar, if at_war { -1_000 } else { 0 });
            }
            A::DemandVassalization => {
                add(F::Base, -60);
                add(F::Opinion, opinion / 2_000);
                add(
                    F::RelativeArmyStrength,
                    self.relative_army_score(actor, target),
                );
                add(
                    F::TargetAtWar,
                    if self.wars_of(target).next().is_some() {
                        -1_000
                    } else {
                        0
                    },
                );
            }
            _ => add(F::Base, 1),
        }
        let score = reasons.iter().map(|reason| reason.score).sum();
        let accepted = score > 0;
        Ok((
            slot,
            DiplomaticQuote {
                allowed: true,
                accepted,
                score,
                reasons,
                error_code: (!accepted).then_some(E::Refused.error_code()),
            },
        ))
    }

    pub(crate) fn apply_diplomatic_action(
        &mut self,
        actor: String,
        target: String,
        action: DiplomaticAction,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), DiplomacyError> {
        use DiplomaticAction as A;
        let (slot, quote) = self.evaluate_diplomatic_action(&actor, &target, action, date)?;
        if !quote.accepted {
            return Err(DiplomacyError::Refused);
        }
        if action == A::RecallDiplomat
            && let DiplomatTask::FabricatingClaim { completes_on, .. } =
                self.diplomacy.diplomats[&actor].tasks()[slot]
            && let Some(due) = self.diplomacy.claims_due.get_mut(&completes_on)
        {
            due.remove(&(actor.clone(), slot));
            if due.is_empty() {
                self.diplomacy.claims_due.remove(&completes_on);
            }
        }
        let task = if action == A::SendImproveRelations {
            DiplomatTask::ImprovingRelations {
                target: target.clone(),
            }
        } else {
            DiplomatTask::Returning {
                arrives_on: date
                    .checked_add_days(DIPLOMAT_RETURN_DAYS)
                    .expect("valid return date"),
            }
        };
        self.diplomacy
            .diplomats
            .entry(actor.clone())
            .or_default()
            .assign(slot, task);
        self.change_log.country(D::DIPLOMACY, &actor);
        let domains = match action {
            A::OfferAlliance => {
                self.diplomacy.add_alliance(&actor, &target);
                emit(sink, date, || EventKind::AllianceFormed {
                    actor: actor.clone(),
                    target: target.clone(),
                });
                D::MONARCH_PWR
            }
            A::BreakAlliance => {
                self.diplomacy
                    .alliances
                    .remove(&alliance_key(&actor, &target));
                emit(sink, date, || EventKind::AllianceBroken {
                    actor: actor.clone(),
                    target: target.clone(),
                });
                D::MONARCH_PWR
            }
            A::RequestMilitaryAccess => {
                self.diplomacy
                    .military_access
                    .insert((actor.clone(), target.clone()));
                self.change_log
                    .country(D::DIPLOMACY | D::MONARCH_PWR, &actor);
                D::DIPLOMACY
            }
            A::CancelMilitaryAccess => {
                self.diplomacy
                    .military_access
                    .remove(&(actor.clone(), target.clone()));
                self.change_log
                    .country(D::DIPLOMACY | D::MONARCH_PWR, &actor);
                D::DIPLOMACY
            }
            A::DemandVassalization | A::ReleaseSubject => {
                let kind = if action == A::DemandVassalization {
                    self.diplomacy
                        .add_subject(&actor, &target, SubjectKind::Vassal);
                    Some(SubjectKind::Vassal)
                } else {
                    self.diplomacy.subjects.remove(&target);
                    None
                };
                emit(sink, date, || EventKind::SubjectChanged {
                    overlord: actor.clone(),
                    subject: target.clone(),
                    kind,
                });
                D::MONARCH_PWR | D::TREASURY
            }
            A::SendImproveRelations | A::RecallDiplomat => return Ok(()),
        };
        if matches!(
            action,
            A::BreakAlliance | A::CancelMilitaryAccess | A::ReleaseSubject
        ) {
            self.settle_armies_after_passage_loss([&actor, &target], date);
        }
        self.change_log.country(D::DIPLOMACY | domains, &actor);
        self.change_log.country(D::DIPLOMACY | domains, &target);
        Ok(())
    }

    pub(crate) fn fabricate_claim(
        &mut self,
        country: String,
        target: String,
        province: u32,
        date: GameDate,
    ) -> Result<(), DiplomacyError> {
        use DiplomacyError as E;
        if self.country(&country).is_none() || self.country(&target).is_none() {
            return Err(E::UnknownCountry);
        }
        if country == target {
            return Err(E::SameCountry);
        }
        if self.province(province).and_then(|p| p.owner.as_deref()) != Some(target.as_str())
            || !self.is_active_land(province)
            || !self.land_neighbors(province).is_some_and(|neighbors| {
                neighbors
                    .keys()
                    .any(|id| self.provinces[id].owner.as_deref() == Some(country.as_str()))
            })
        {
            return Err(E::InvalidClaimTarget);
        }
        let pool = self.diplomacy.diplomat_pool(&country);
        if self.diplomacy.has_claim(&country, province) || pool.tasks().iter().any(|task| {
            matches!(task, DiplomatTask::FabricatingClaim { province: pending, .. } if *pending == province)
        }) {
            return Err(E::DuplicateClaim);
        }
        let slot = pool.available_slot(date).ok_or(E::NoDiplomat)?;
        let completes_on = date.checked_add_days(180).ok_or(E::ReturnDateOutOfRange)?;
        self.diplomacy
            .diplomats
            .entry(country.clone())
            .or_default()
            .assign(
                slot,
                DiplomatTask::FabricatingClaim {
                    target_country: target,
                    province,
                    started_on: date,
                    completes_on,
                },
            );
        self.diplomacy
            .claims_due
            .entry(completes_on)
            .or_default()
            .insert((country.clone(), slot));
        self.change_log.country(D::DIPLOMACY, &country);
        Ok(())
    }

    pub(crate) fn settle_claims(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        while self
            .diplomacy
            .claims_due
            .first_key_value()
            .is_some_and(|(due, _)| *due <= date)
        {
            let (_, tasks) = self.diplomacy.claims_due.pop_first().unwrap();
            for (country, slot) in tasks {
                let pool = self.diplomacy.diplomats.get_mut(&country).unwrap();
                let DiplomatTask::FabricatingClaim { province, .. } = pool.tasks()[slot] else {
                    continue;
                };
                pool.assign(slot, DiplomatTask::Idle);
                self.change_log.country(D::DIPLOMACY, &country);
                if self.provinces[&province]
                    .owner
                    .as_deref()
                    .is_some_and(|owner| owner != country)
                    && self
                        .diplomacy
                        .claims
                        .entry(country.clone())
                        .or_default()
                        .insert(province)
                {
                    emit(sink.as_deref_mut(), date, || EventKind::ClaimFabricated {
                        country,
                        province,
                    });
                }
            }
        }
    }

    pub(crate) fn settle_diplomat_returns(&mut self, date: GameDate) {
        for (tag, pool) in &mut self.diplomacy.diplomats {
            if pool.finish_returns(date) {
                self.change_log.country(D::DIPLOMACY, tag);
            }
        }
    }

    pub fn aggressive_expansion_milli(&self, observer: &str, target: &str) -> i32 {
        self.diplomacy
            .opinion_modifiers(observer, target)
            .iter()
            .filter(|modifier| modifier.kind == OpinionModifierKind::AggressiveExpansion)
            .map(|modifier| -modifier.value_milli)
            .sum()
    }

    pub(super) fn add_aggressive_expansion(&mut self, observer: &str, target: &str, amount: i32) {
        let modifiers = self
            .diplomacy
            .opinions
            .entry((observer.to_owned(), target.to_owned()))
            .or_default();
        if let Some(existing) = modifiers
            .iter_mut()
            .find(|m| m.kind == OpinionModifierKind::AggressiveExpansion)
        {
            existing.value_milli = (existing.value_milli - amount).max(-1_000_000);
        } else {
            modifiers.push(OpinionModifier {
                kind: OpinionModifierKind::AggressiveExpansion,
                value_milli: -amount.min(1_000_000),
                yearly_decay_milli: 2_000,
                max_abs_milli: 1_000_000,
            });
        }
        self.change_log.country(D::DIPLOMACY, observer);
        self.change_log.country(D::DIPLOMACY, target);
    }

    pub fn active_coalition(&self, target: &str) -> Option<&std::collections::BTreeSet<String>> {
        self.diplomacy
            .coalition_members(target)
            .filter(|members| members.len() >= 4)
    }

    pub fn coalition_eligible(&self, country: &str, target: &str, date: GameDate) -> bool {
        self.coalition_relationship_allows(country, target, date)
            && self.aggressive_expansion_milli(country, target) >= 50_000
            && self
                .opinion_milli(country, target)
                .is_some_and(|opinion| opinion < 0)
    }

    pub(super) fn coalition_relationship_allows(
        &self,
        country: &str,
        target: &str,
        date: GameDate,
    ) -> bool {
        country != target
            && self.country(country).is_some()
            && self.country(target).is_some()
            && self.diplomacy.subject(country).is_none()
            && !self.diplomacy.allied(country, target)
            && !self.diplomacy.subject_pair(country, target)
            && !self.at_war(country, target)
            && !self
                .truce_between(country, target)
                .is_some_and(|truce| truce.active_on(date))
    }

    pub(crate) fn join_coalition(
        &mut self,
        country: String,
        target: String,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), DiplomacyError> {
        if !self.coalition_eligible(&country, &target, date) {
            return Err(DiplomacyError::CoalitionIneligible);
        }
        if !self
            .diplomacy
            .coalitions
            .entry(target.clone())
            .or_default()
            .insert(country.clone())
        {
            return Err(DiplomacyError::AlreadyInCoalition);
        }
        self.change_log.country(D::DIPLOMACY, &country);
        self.change_log.country(D::DIPLOMACY, &target);
        emit(sink, date, || EventKind::CoalitionJoined {
            country,
            target,
        });
        Ok(())
    }

    pub(crate) fn leave_coalition(
        &mut self,
        country: String,
        target: String,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), DiplomacyError> {
        let members = self
            .diplomacy
            .coalitions
            .get_mut(&target)
            .ok_or(DiplomacyError::NotInCoalition)?;
        if !members.remove(&country) {
            return Err(DiplomacyError::NotInCoalition);
        }
        if members.is_empty() {
            self.diplomacy.coalitions.remove(&target);
        }
        self.change_log.country(D::DIPLOMACY, &country);
        self.change_log.country(D::DIPLOMACY, &target);
        emit(sink, date, || EventKind::CoalitionLeft { country, target });
        Ok(())
    }

    pub(crate) fn settle_coalitions(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        let leaving: Vec<_> = self
            .diplomacy
            .coalitions
            .iter()
            .flat_map(|(target, members)| members.iter().map(move |country| (country, target)))
            .filter(|(country, target)| {
                self.aggressive_expansion_milli(country, target) < 30_000
                    || self
                        .opinion_milli(country, target)
                        .is_some_and(|opinion| opinion > 0)
            })
            .map(|(country, target)| (country.clone(), target.clone()))
            .collect();
        for (country, target) in leaving {
            self.leave_coalition(country, target, date, sink.as_deref_mut())
                .expect("member selected for exit");
        }
    }

    pub(crate) fn settle_monthly_diplomacy(&mut self, date: GameDate) {
        if date.month() == 1 {
            self.diplomacy
                .opinions
                .retain(|(observer, target), modifiers| {
                    for modifier in modifiers.iter_mut() {
                        let prior = modifier.value_milli;
                        modifier.decay();
                        if modifier.value_milli != prior {
                            self.change_log.country(D::DIPLOMACY, observer);
                            self.change_log.country(D::DIPLOMACY, target);
                        }
                    }
                    modifiers.retain(|modifier| modifier.value_milli != 0);
                    !modifiers.is_empty()
                });
        }
        for (actor, pool) in &self.diplomacy.diplomats {
            for task in pool.tasks() {
                if let DiplomatTask::ImprovingRelations { target } = task {
                    let modifiers = self
                        .diplomacy
                        .opinions
                        .entry((target.clone(), actor.clone()))
                        .or_default();
                    if let Some(modifier) = modifiers
                        .iter_mut()
                        .find(|modifier| modifier.kind == OpinionModifierKind::ImprovedRelations)
                    {
                        let prior = modifier.value_milli;
                        modifier.value_milli = modifier
                            .value_milli
                            .saturating_add(IMPROVE_MONTHLY_MILLI)
                            .min(IMPROVE_LIMIT_MILLI);
                        if modifier.value_milli == prior {
                            continue;
                        }
                    } else {
                        modifiers.push(OpinionModifier {
                            kind: OpinionModifierKind::ImprovedRelations,
                            value_milli: IMPROVE_MONTHLY_MILLI,
                            yearly_decay_milli: IMPROVE_DECAY_MILLI as u32,
                            max_abs_milli: IMPROVE_LIMIT_MILLI as u32,
                        });
                    }
                    self.change_log.country(D::DIPLOMACY, target);
                    self.change_log.country(D::DIPLOMACY, actor);
                }
            }
        }
    }

    fn relative_army_score(&self, actor: &str, target: &str) -> i32 {
        let (mut own, mut other) = (0_i128, 0_i128);
        for army in self.armies().values() {
            if army.country == actor {
                own += i128::from(army.strength());
            } else if army.country == target {
                other += i128::from(army.strength());
            }
        }
        if own + other == 0 {
            0
        } else {
            (30 * (own - other) / (own + other)) as i32
        }
    }

    pub fn liberty_desire(&self, subject: &str) -> Option<u8> {
        let overlord = self.diplomacy.subject(subject)?.overlord.as_str();
        let (mut subjects, mut ruler) = (0, 0);
        for army in self.armies().values() {
            if army.country == overlord {
                ruler += i128::from(army.strength());
            }
            if self
                .diplomacy
                .subject(&army.country)
                .is_some_and(|tie| tie.overlord == overlord)
            {
                subjects += i128::from(army.strength());
            }
        }
        self.liberty_desire_from_strength(subject, overlord, subjects, ruler)
    }

    pub(super) fn vassal_tribute_links<'a>(
        &'a self,
        participant: Option<&'a str>,
    ) -> impl Iterator<Item = (&'a str, &'a str)> {
        let mut strengths = None;
        self.diplomacy
            .subjects
            .iter()
            .filter_map(move |(subject, tie)| {
                if tie.kind != SubjectKind::Vassal
                    || participant.is_some_and(|tag| tag != subject && tag != tie.overlord)
                {
                    return None;
                }
                let (countries, subjects) =
                    strengths.get_or_insert_with(|| self.diplomatic_army_strength());
                let overlord = tie.overlord.as_str();
                self.liberty_desire_from_strength(
                    subject,
                    overlord,
                    subjects.get(overlord).copied().unwrap_or_default(),
                    countries.get(overlord).copied().unwrap_or_default(),
                )
                .filter(|desire| *desire < 50)
                .map(|_| (subject.as_str(), overlord))
            })
    }

    fn diplomatic_army_strength(&self) -> (BTreeMap<&str, i128>, BTreeMap<&str, i128>) {
        let mut countries = BTreeMap::new();
        for army in self.armies().values() {
            *countries.entry(army.country.as_str()).or_default() += i128::from(army.strength());
        }
        let mut subjects_by_overlord = BTreeMap::new();
        for (subject, tie) in &self.diplomacy.subjects {
            if let Some(strength) = countries.get(subject.as_str()) {
                *subjects_by_overlord
                    .entry(tie.overlord.as_str())
                    .or_default() += strength;
            }
        }
        (countries, subjects_by_overlord)
    }

    fn liberty_desire_from_strength(
        &self,
        subject: &str,
        overlord: &str,
        subjects: i128,
        ruler: i128,
    ) -> Option<u8> {
        let ratio = match (subjects, ruler) {
            (0, _) => 0,
            (_, 0) => 100,
            _ => 100 * subjects / ruler,
        };
        let opinion = i128::from(self.opinion_milli(subject, overlord)?);
        Some((ratio - opinion / 4_000).clamp(0, 100) as u8)
    }
}
