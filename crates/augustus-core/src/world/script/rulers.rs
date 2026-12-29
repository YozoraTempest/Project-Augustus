// SPDX-License-Identifier: GPL-3.0-only

use super::{
    D, EventSink, GameDate, RulerDefinition, ScopeContext, ScopeRef, ScopeTarget, ScriptError,
    World,
};
use crate::{
    Country, CourtPerson,
    court::{Appointment, Role},
};

fn source<'a>(
    world: &'a World,
    context: &ScopeContext,
    reference: &ScopeRef,
) -> Result<&'a Country, ScriptError> {
    let Some(ScopeTarget::Country(tag)) = context.resolve(world, reference) else {
        return Err(ScriptError::InvalidScope);
    };
    world.country(&tag).ok_or(ScriptError::InvalidScope)
}

impl crate::script::CourtAttributeSource {
    pub(crate) fn culture(
        &self,
        world: &World,
        context: &ScopeContext,
    ) -> Result<String, ScriptError> {
        match self {
            Self::Literal(id) => Ok(id.clone()),
            Self::Country(reference) => source(world, context, reference)?
                .primary_culture
                .clone()
                .ok_or(ScriptError::Unavailable),
        }
    }
    pub(crate) fn religion(
        &self,
        world: &World,
        context: &ScopeContext,
    ) -> Result<String, ScriptError> {
        match self {
            Self::Literal(id) => Ok(id.clone()),
            Self::Country(reference) => source(world, context, reference)?
                .religion
                .clone()
                .ok_or(ScriptError::Unavailable),
        }
    }
}

impl World {
    pub(super) fn transfer_script_heir(
        &mut self,
        context: &ScopeContext,
        reference: &ScopeRef,
        date: GameDate,
    ) -> Result<(), ScriptError> {
        let target = context.current.country().ok_or(ScriptError::InvalidScope)?;
        let donor = source(self, context, reference)?.tag().to_owned();
        if donor == target
            || self.country(target).is_none_or(|c| c.heir.is_some())
            || self.revolution_court(target).is_some()
            || self.revolution_court(&donor).is_some()
        {
            return Err(ScriptError::Unavailable);
        }
        let heir = self
            .person_id(&donor, Role::Heir)
            .ok_or(ScriptError::Unavailable)?;
        self.bind_person(&donor, Role::Heir, None);
        self.bind_person(target, Role::Heir, Some(heir));
        self.expire_leaders(date);
        for tag in [donor.as_str(), target] {
            self.change_log
                .country(D::SCRIPT | D::GOVERNMENT | D::MONARCH_PWR, tag);
        }
        Ok(())
    }

    pub(super) fn define_script_ruler(
        &mut self,
        context: &ScopeContext,
        def: &RulerDefinition,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), ScriptError> {
        use ScriptError::Unavailable;
        let tag = context.current.country().ok_or(ScriptError::InvalidScope)?;
        let target = self.country(tag).ok_or(ScriptError::InvalidScope)?;
        if self.revolution_court(tag).is_some() {
            return Err(Unavailable);
        }
        let [low, high] = self
            .script_catalog
            .monarch_skill_bounds
            .filter(|[low, high]| low <= high)
            .ok_or(Unavailable)?;
        let get = |r| source(self, context, r);
        let culture = get(&def.culture_from)?
            .primary_culture
            .as_deref()
            .filter(|v| !v.is_empty())
            .ok_or(Unavailable)?;
        let religion = match &def.religion_from {
            Some(r) => Some(
                get(r)?
                    .religion
                    .clone()
                    .filter(|v| !v.is_empty())
                    .ok_or(Unavailable)?,
            ),
            None => target.religion.clone(),
        };
        let birth_date = match def.min_age {
            Some(age) => {
                let year = date
                    .year()
                    .checked_sub(age)
                    .ok_or(ScriptError::InvalidDate)?;
                Some(
                    GameDate::new(year, date.month(), date.day())
                        .filter(|birth| *birth <= date)
                        .ok_or(ScriptError::InvalidDate)?,
                )
            }
            None => None,
        };
        let names = self.advisors.catalog.as_ref().ok_or(Unavailable)?;
        let mut rng = self.monarch_rng.clone();
        let mut pick = |country: &Country, culture: &str, index: usize| {
            let local = names.cultures.get(culture);
            let national = names.countries.get(country.tag());
            let pools = if index == 2 {
                [national, local]
            } else {
                [local, national]
            };
            pools
                .into_iter()
                .flatten()
                .find_map(|pool| {
                    let options = &pool[index];
                    (!options.is_empty())
                        .then(|| options[rng.next_bounded(options.len() as u64) as usize].clone())
                })
                .ok_or(Unavailable)
        };
        let female = def.male == Some(false);
        let name = match &def.advisor_name_from {
            Some(reference) => {
                let owner = get(reference)?;
                let local = owner.primary_culture.as_deref().ok_or(Unavailable)?;
                let first = pick(owner, local, usize::from(female))?;
                let family = pick(owner, local, 2)?;
                format!("{first} {family}")
            }
            None => pick(target, culture, usize::from(female))?,
        };
        let dynasty = match &def.dynasty_from {
            Some(r) => get(r)?
                .monarch
                .as_ref()
                .and_then(|p| p.dynasty.clone())
                .filter(|name| !name.is_empty())
                .ok_or(Unavailable)?,
            None => pick(target, culture, 2)?,
        };
        let span = high - low;
        let [adm, dip, mil] = def.skill_changes.map(|change| {
            let mut roll = |max: u32| rng.next_bounded(u64::from(max) + 1) as u32;
            let base = low + roll(span / 2) + roll(span - span / 2);
            base.saturating_add_signed(change).clamp(low, high)
        });
        let ruler = CourtPerson {
            name,
            adm,
            dip,
            mil,
            dynasty: Some(dynasty),
            birth_date,
            female,
            culture: Some(culture.to_owned()),
            religion,
        };
        self.appoint(
            tag,
            Role::Ruler,
            ruler,
            Appointment {
                since: Some(date),
                ..Default::default()
            },
        );
        self.monarch_rng = rng;
        self.award_personalities(tag, Role::Ruler, date);
        self.unite_courts();
        self.on_ruler_changed(tag, date);
        self.on_ruler_changed_faith(tag, date, crate::world::FaithRulerChange::Usurpation);
        self.reconcile_faith_focus_gates(tag, date, None, sink.as_deref_mut());
        self.lift_excommunication(tag, date, sink);
        self.change_log.country(
            D::SCRIPT | D::GOVERNMENT | D::MODIFIERS | D::MONARCH_PWR,
            tag,
        );
        Ok(())
    }
}
