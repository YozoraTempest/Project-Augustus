// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    ModifierKey,
    events::{EventKind, EventSink, emit},
    script::OnAction,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonarchDeathOutcome {
    pub deceased: PersonId,
    pub dynasty: Option<String>,
    pub countries: Vec<String>,
    pub successor: PersonId,
}

/// Integration can capture treaty context before scripts and resolve a new pool
/// after they run. Returning None delegates selection to the domestic succession.
pub trait SuccessionHooks {
    fn before_death(&mut self, _world: &World, _tag: &str, _old: PersonId, _date: GameDate) {}
    fn select_successor(
        &mut self,
        _world: &mut World,
        _tag: &str,
        _old: PersonId,
        _date: GameDate,
    ) -> Option<PersonId> {
        None
    }
    fn after_accession(
        &mut self,
        _world: &mut World,
        _outcome: &MonarchDeathOutcome,
        _date: GameDate,
    ) {
    }
}
impl SuccessionHooks for () {}
impl World {
    fn holders(&self, id: PersonId) -> Vec<String> {
        self.court
            .households
            .iter()
            .filter(|(_, h)| h.roles.values().any(|i| *i == id))
            .map(|(t, _)| t.clone())
            .collect()
    }
    pub(crate) fn script_court_change(
        &mut self,
        tag: &str,
        ctx: &crate::script::ScopeContext,
        e: &crate::script::EffectStmt,
    ) -> Result<(), crate::script::ScriptError> {
        use crate::script::EffectStmt::*;
        use crate::script::ScriptError;
        let role = match e {
            SetCourtCulture(role, _) | SetCourtReligion(role, _) => *role,
            _ => Role::Ruler,
        };
        let id = self.person_id(tag, role).ok_or(ScriptError::Unavailable)?;
        match e {
            ChangeSkill(power, delta) => {
                let person = self.court.people.get_mut(&id).unwrap();
                let skill = match power {
                    crate::MonarchPowerKind::Adm => &mut person.profile.adm,
                    crate::MonarchPowerKind::Dip => &mut person.profile.dip,
                    crate::MonarchPowerKind::Mil => &mut person.profile.mil,
                };
                *skill = skill.saturating_add_signed(*delta).min(6);
            }
            SetCourtCulture(_, culture) => {
                let value = culture.culture(self, ctx)?;
                self.court.people.get_mut(&id).unwrap().profile.culture = Some(value);
            }
            SetCourtReligion(_, religion) => {
                let value = religion.religion(self, ctx)?;
                self.court.people.get_mut(&id).unwrap().profile.religion = Some(value);
            }
            _ => return Err(ScriptError::Unavailable),
        }
        for t in self.holders(id) {
            for role in Role::ALL {
                if self.person_id(&t, role) == Some(id) {
                    self.project(&t, role);
                }
            }
        }
        Ok(())
    }
    pub(super) fn mark_person(&mut self, id: PersonId) {
        for t in self.holders(id) {
            self.mark_court(&t)
        }
    }
    pub(crate) fn dismiss_person(&mut self, tag: &str, role: Role, date: GameDate) {
        if let Some(id) = self.person_id(tag, role) {
            self.retire(id, date);
            for holder in self.holders(id) {
                self.bind_person(&holder, role, None);
            }
        }
    }
    fn retire(&mut self, id: PersonId, date: GameDate) {
        let p = self.court.people.get_mut(&id).unwrap();
        p.office.flags.clear();
        p.modifiers.clear();
        p.died = Some(date);
    }
    pub(crate) fn generate_person(&mut self, tag: &str, date: GameDate, age: u16) -> CourtPerson {
        let dynasty = self
            .officeholder(tag, Role::Ruler)
            .and_then(|p| p.profile.dynasty.clone());
        let mut skill = || self.monarch_rng.next_bounded(6) as u32 + 1;
        CourtPerson {
            name: format!("{tag} {}", date.year()),
            adm: skill(),
            dip: skill(),
            mil: skill(),
            dynasty,
            birth_date: GameDate::new(
                date.year().saturating_sub(age as i16),
                date.month(),
                date.day(),
            ),
            female: false,
            culture: self.countries[tag].primary_culture.clone(),
            religion: self.countries[tag].religion.clone(),
        }
    }
    /// Death scripts see the outgoing ruler. Resolve against the post-script pool.
    pub fn resolve_monarch_death(
        &mut self,
        tag: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Option<MonarchDeathOutcome> {
        self.resolve_monarch_death_with(tag, date, sink, &mut ())
    }
    pub fn resolve_monarch_death_with(
        &mut self,
        tag: &str,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
        hooks: &mut impl SuccessionHooks,
    ) -> Option<MonarchDeathOutcome> {
        if self
            .diplomacy
            .subject(tag)
            .is_some_and(|s| s.kind == SubjectKind::PersonalUnion)
        {
            return None;
        }
        let deceased = self.person_id(tag, Role::Ruler)?;
        let old = self.person(deceased)?.clone();
        let mut countries = self.holders(deceased);
        hooks.before_death(self, tag, deceased, date);
        self.court.transition = Some(tag.into());
        self.court_hook(OnAction::MonarchDeath, tag, date);
        self.court.transition = None;
        let selected = hooks
            .select_successor(self, tag, deceased, date)
            .filter(|id| *id != deceased && self.person(*id).is_some_and(|p| p.died.is_none()));
        countries.retain(|t| {
            self.person_id(t, Role::Ruler)
                .is_some_and(|i| i == deceased || Some(i) == selected || t == tag)
        });
        let successor = self
            .person_id(tag, Role::Ruler)
            .filter(|id| *id != deceased)
            .or(selected)
            .or_else(|| self.person_id(tag, Role::Heir))
            .unwrap_or_else(|| {
                let profile = self.generate_person(tag, date, 25);
                self.appoint(tag, Role::Ruler, profile, Appointment::default())
            });
        if self.person_id(tag, Role::Heir) == Some(successor) {
            self.bind_person(tag, Role::Heir, None);
        }
        self.retire(deceased, date);
        let existing = !countries.iter().any(|t| t == tag)
            || self
                .diplomacy
                .subject(tag)
                .is_some_and(|s| s.kind == SubjectKind::PersonalUnion);
        let next = self.court.people.get_mut(&successor).unwrap();
        if !existing {
            next.office.since = Some(date);
            next.office.regent = next.profile.age_at(date).is_some_and(|a| a < 15);
        }
        let new_name = next.profile.name.clone();
        for t in &countries {
            self.court
                .households
                .get_mut(t)
                .unwrap()
                .ancestors
                .extend(old.office.traits.keys().cloned());
            self.bind_person(t, Role::Ruler, Some(successor));
        }
        if !existing {
            self.award_personalities(tag, Role::Ruler, date);
        }
        for t in &countries {
            emit(sink.as_deref_mut(), date, || EventKind::MonarchDied {
                country: t.clone(),
                old_ruler: old.profile.name.clone(),
                new_ruler: new_name.clone(),
            });
            self.on_ruler_changed(t, date);
            if self.government(t).is_some_and(|g| g.kind == "republic") {
                self.court_hook(OnAction::DeathElection, t, date);
            }
            self.on_ruler_changed_faith(t, date, super::super::FaithRulerChange::NaturalDeath);
            self.reconcile_faith_focus_gates(t, date, None, sink.as_deref_mut());
            self.lift_excommunication(t, date, sink.as_deref_mut());
            if !self.hre.dissolved && self.hre.emperor.as_ref() == Some(t) {
                self.hold_imperial_election(date, sink.as_deref_mut());
            }
            if *t == self.papacy_rules.papal_tag {
                self.hold_curia_election(date, sink.as_deref_mut());
            }
            self.court_hook(OnAction::NewMonarch, t, date);
        }
        let outcome = MonarchDeathOutcome {
            deceased,
            dynasty: old.profile.dynasty,
            countries,
            successor,
        };
        hooks.after_accession(self, &outcome, date);
        self.reconcile_spy_targets(date);
        Some(outcome)
    }

    fn mature(&mut self, tag: &str, role: Role, id: PersonId, date: GameDate) {
        let p = &self.court.people[&id];
        if role == Role::Ruler && p.office.regent && p.profile.age_at(date).is_some_and(|n| n >= 15)
        {
            self.court.people.get_mut(&id).unwrap().office.regent = false;
            for t in self.holders(id) {
                self.court.households.get_mut(&t).unwrap().regency = false;
                self.mark_court(&t);
            }
        }
        self.award_personalities(tag, role, date);
    }

    /// The first of each month is handled in Politics, after the power payment.
    pub(crate) fn court_anniversaries(&mut self, date: GameDate) {
        if date.day() == 1 {
            return;
        }
        let today = |d: GameDate| (d.month(), d.day()) == (date.month(), date.day());
        let mut due = Vec::new();
        for (tag, house) in &self.court.households {
            for (&role, &id) in &house.roles {
                let p = &self.court.people[&id];
                if (p.profile.birth_date.is_some_and(today) && p.profile.age_at(date) == Some(15))
                    || (role == Role::Ruler
                        && p.office
                            .since
                            .or(self.court.legacy_since)
                            .is_some_and(today))
                {
                    if role == Role::Ruler
                        && self
                            .diplomacy
                            .subject(tag)
                            .is_some_and(|s| s.kind == SubjectKind::PersonalUnion)
                    {
                        continue;
                    }
                    if self.owned_land_provinces(tag).next().is_some() {
                        due.push((tag.clone(), role, id));
                    }
                }
            }
        }
        for (tag, role, id) in due {
            self.mature(&tag, role, id, date)
        }
    }

    fn accrue_heir_claim(&mut self, tag: &str, id: PersonId) {
        use crate::Money;
        let office = &self.court.people[&id].office;
        let Some(claim) = office.claim else { return };
        let rate = self.country_flat(tag, ModifierKey::MonthlyHeirClaimIncrease);
        if rate.is_zero() {
            return;
        }
        let change = rate.clamp(-Money::from(101), Money::from(101))
            + Money::new(i64::from(office.claim_remainder_micro), 6);
        let delta = i32::try_from((change * Money::from(1_000_000)).round()).unwrap();
        let next = claim.saturating_add_signed(delta / 1_000_000).min(100);
        let remainder = if (next == 0 && delta < 0) || (next == 100 && delta > 0) {
            0
        } else {
            delta % 1_000_000
        };
        if (next, remainder) != (claim, office.claim_remainder_micro) {
            let office = &mut self.court.people.get_mut(&id).unwrap().office;
            office.claim = Some(next);
            office.claim_remainder_micro = remainder;
            if (claim < 33) != (next < 33) {
                self.set_weak_heir_claim(tag, next < 33);
            }
            self.mark_court(tag);
        }
    }

    pub(crate) fn monthly_court(
        &mut self,
        humans: &[&str],
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        self.unite_courts();
        let tags: Vec<_> = self.landed_country_tags().cloned().collect();
        let mut seen = Set::new();
        let mut rolls = Vec::new();
        for tag in &tags {
            let junior = self
                .diplomacy
                .subject(tag)
                .is_some_and(|r| r.kind == SubjectKind::PersonalUnion);
            // Resolve the throne first. An heir promoted this month no longer
            // occupies the queued heir slot and starts mortality next month.
            for role in Role::ALL {
                if junior && role == Role::Ruler {
                    continue;
                }
                if let Some(id) = self.person_id(tag, role)
                    && seen.insert(id)
                {
                    rolls.push((tag, role, id));
                }
            }
        }
        for (tag, role, id) in rolls {
            if self.person_id(tag, role) != Some(id) {
                continue;
            }
            if role == Role::Heir && self.script_catalog.enabled_dlcs.contains("Leviathan") {
                self.accrue_heir_claim(tag, id);
            }
            self.mature(tag, role, id, date);
            let age = self.court.people[&id].profile.age_at(date);
            // NCountry.HEIR_DEATH applies only after the heir turns twenty.
            if (role == Role::Heir && age.is_none_or(|n| n <= 20))
                || self.has_personality(tag, role, "immortal_personality")
            {
                continue;
            }
            let odds = match age.unwrap_or(40) {
                0..30 => 1,
                30..50 => 2,
                50..60 => 5,
                60..70 => 12,
                70..80 => 25,
                80..100 => 50,
                _ => 1200,
            };
            if self.monarch_rng.next_bounded(1200) >= odds {
                continue;
            }
            if role == Role::Ruler {
                self.resolve_monarch_death_with(
                    tag,
                    date,
                    sink.as_deref_mut(),
                    &mut DynasticSuccession::new(humans),
                );
            } else {
                self.court_hook(
                    if role == Role::Heir {
                        OnAction::HeirDeath
                    } else {
                        OnAction::QueenDeath
                    },
                    tag,
                    date,
                );
                self.retire(id, date);
                if self.person_id(tag, role) == Some(id) {
                    self.bind_person(tag, role, None);
                }
            }
        }
        for tag in tags {
            if self.person_id(&tag, Role::Ruler).is_none()
                || self.has_regency(&tag)
                || self.person_id(&tag, Role::Heir).is_some()
                || self
                    .diplomacy
                    .subject(&tag)
                    .is_some_and(|r| r.kind == SubjectKind::PersonalUnion)
                || (if self.has_government_content() {
                    self.government_flag_at(&tag, "heir", date)
                } else {
                    self.has_attribute(&tag, "heir")
                }) != Some(true)
            {
                continue;
            }
            if self.monarch_rng.next_bounded(60_000)
                < self.country_factor(&tag, ModifierKey::HeirChance) as u64
            {
                let baby = self.generate_person(&tag, date, 0);
                self.appoint(
                    &tag,
                    Role::Heir,
                    baby,
                    Appointment {
                        since: Some(date),
                        claim: Some(75),
                        ..Default::default()
                    },
                );
                self.court_hook(OnAction::NewHeir, &tag, date);
            }
        }
    }
}
