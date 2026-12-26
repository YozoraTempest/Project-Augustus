// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DirtyDomains as D, GameDate, SubjectKind, World,
    revolution_types::{RevolutionBlock as Block, RevolutionPhase, TargetChangeCause},
    script::EffectStmt as E,
};

impl World {
    pub(crate) fn revolution_transition_active(&self) -> bool {
        self.revolution.in_transition
    }
    pub(super) fn revolution_transaction<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T, Block>,
    ) -> Result<T, Block> {
        let mut candidate = self.clone();
        let result = run(&mut candidate)?;
        if candidate.revolution.in_transition
            || candidate
                .revolution_target()
                .is_some_and(|id| candidate.is_revolutionary(&id.tag) != Some(true))
        {
            return Err(Block::IneligibleGovernment);
        }
        candidate.change_log.mark(D::REVOLUTION);
        *self = candidate;
        Ok(result)
    }
    pub(super) fn revolution_effects(
        &mut self,
        tag: &str,
        effects: &[E],
        date: GameDate,
    ) -> Result<(), Block> {
        self.country_effects(tag, effects, date, None, None, |_| {})
            .map_err(|_| Block::Unavailable)
    }
    pub(super) fn revolution_reform(
        &mut self,
        tag: &str,
        kind: &str,
        reform: &str,
        date: GameDate,
    ) -> Result<(), Block> {
        self.revolution.in_transition = true;
        if self.government(tag).is_none_or(|g| g.kind != kind) {
            self.revolution_effects(tag, &[E::ChangeGovernment(kind.into())], date)?;
        }
        if self.has_reform(tag, reform) != Some(true) {
            self.revolution_effects(tag, &[E::AddGovernmentReform(reform.into())], date)?;
        }
        if self.has_reform(tag, reform) != Some(true) || self.is_revolutionary(tag) != Some(true) {
            return Err(Block::IneligibleGovernment);
        }
        self.revolution.in_transition = false;
        self.converge_government_absolutism(tag);
        self.change_log
            .country(D::MISSIONS | D::GOVERNMENT | D::MODIFIERS, tag);
        Ok(())
    }
    pub fn can_embrace_revolution(&self, tag: &str) -> Result<(), Block> {
        if !self.revolution_enabled() {
            return Err(Block::Unavailable);
        }
        let rules = self.revolution.rules.unwrap();
        if !self.owned_land.contains_key(tag) {
            return Err(Block::StaleCountry);
        }
        if self.revolution.history.center.phase() == RevolutionPhase::Ended {
            return Err(Block::Ended);
        }
        if self.is_revolutionary(tag) == Some(true) {
            return Err(Block::AlreadyRevolutionary);
        }
        if self.disasters.active.contains_key(tag) {
            return Err(Block::ActiveDisaster);
        }
        if self.revolution_flag(tag, "had_revolution") {
            return Err(Block::HadRevolution);
        }
        if self.celestial_emperor() == Some(tag) || tag == "PAP" {
            return Err(Block::IneligibleGovernment);
        }
        if self
            .diplomacy()
            .subjects
            .get(tag)
            .is_some_and(|s| s.kind == SubjectKind::Colony)
        {
            return Err(Block::ColonialSubject);
        }
        let coverage = self.revolution_coverage(tag);
        if !coverage.states.reaches(rules.embrace_min_spread) {
            return Err(Block::InsufficientSpread);
        }
        if coverage.nationwide.eligible < u128::from(rules.embrace_min_development) {
            return Err(Block::InsufficientDevelopment);
        }
        Ok(())
    }
    pub fn embrace_revolution(&mut self, tag: &str, date: GameDate) -> Result<(), Block> {
        self.can_embrace_revolution(tag)?;
        self.revolution_transaction(|next| next.enact_revolution(tag, date, None))
    }
    pub fn enact_disaster_revolution(
        &mut self,
        tag: &str,
        date: GameDate,
        instance: u64,
    ) -> Result<(), Block> {
        if !self.revolution_enabled()
            || !self
                .disasters
                .active
                .get(tag)
                .is_some_and(|d| matches!(d.id.as_str(), "revolution" | "french_revolution"))
        {
            return Err(Block::Unavailable);
        }
        self.revolution_transaction(|next| next.enact_revolution(tag, date, Some(instance)))
    }
    fn enact_revolution(
        &mut self,
        tag: &str,
        date: GameDate,
        disaster: Option<u64>,
    ) -> Result<(), Block> {
        if self.is_revolutionary(tag) == Some(true) {
            return Err(Block::AlreadyRevolutionary);
        }
        let first = self.revolution_target().is_none()
            && (disaster.is_some() || self.is_great_power(tag) == Some(true));
        let subjects: Vec<_> = self
            .diplomacy()
            .subjects
            .iter()
            .filter(|(_, s)| s.overlord == tag)
            .map(|(t, _)| t.clone())
            .collect();
        for t in subjects {
            if let Some(ms) = self.script_state.country_modifiers.get_mut(&t) {
                ms.retain(|m| m.id != "colony_inspired_by_revolution");
                self.change_log.country(D::MODIFIERS | D::SCRIPT, &t);
            }
        }
        let exile = disaster.is_some()
            && (self
                .disasters
                .active
                .get(tag)
                .is_some_and(|d| d.id == "french_revolution")
                || self.revolution_flag(tag, "use_french_disaster_exile_effect"));
        if disaster.is_some() {
            self.dismiss_revolution_rebels(tag)?;
            self.dismantle_revolution_celestial(tag);
        }
        self.revolution.in_transition = true;
        if self.government(tag).is_none_or(|g| g.kind != "republic") {
            self.revolution_effects(tag, &[E::ChangeGovernment("republic".into())], date)?;
        }
        if first && disaster.is_none() {
            self.install_first_target(tag, date, TargetChangeCause::Embrace)?;
        }
        let reform = if first {
            "revolutionary_republic_reform"
        } else {
            "junior_revolutionary_republic_reform"
        };
        self.revolution_reform(tag, "republic", reform, date)?;
        let breaks: Vec<_> = self
            .diplomacy()
            .allies_of(tag)
            .filter(|other| {
                self.government(other).is_some_and(|g| g.kind != "republic")
                    && self.is_revolutionary(other) != Some(true)
            })
            .map(|other| E::Alliance(crate::script::ScopeRef::CountryTag(other.into()), false))
            .collect();
        self.revolution_effects(tag, &breaks, date)?;
        if first && disaster.is_some() {
            self.install_first_target(tag, date, TargetChangeCause::Disaster)?;
        }
        for id in ["parliamentary_reform", "states_general_reform"] {
            if (disaster.is_some() || id == "parliamentary_reform")
                && self.has_reform(tag, id) == Some(true)
            {
                self.revolution_effects(tag, &[E::RemoveGovernmentReform(id.into())], date)?;
            }
        }
        if exile {
            self.exile_french_court(tag, date, disaster.unwrap());
        } else {
            self.execute_revolution_ruler(tag);
        }
        if disaster.is_some() {
            self.revolution_effects(tag, &[E::AddYearlyManpower(5000)], date)?;
            if self.revolution_flag(tag, "revolution_disaster_reactionary") {
                self.revolution_modifier(tag, "reactionaries_failed", date.checked_add_days(9125));
            }
            self.set_revolution_flag(tag, "revolution_disaster_immediate_revolution", false, date);
        } else {
            if first {
                let previous: Vec<_> = self
                    .country_tags()
                    .filter(|t| self.revolution_flag(t, "last_revolutionary_country"))
                    .cloned()
                    .collect();
                for old in previous {
                    self.set_revolution_flag(&old, "last_revolutionary_country", false, date);
                }
            }
            self.set_revolution_flag(tag, "had_revolution", true, date);
        }
        self.set_revolution_flag(tag, "revolutionary_republic_flag", true, date);
        if tag == "FRA"
            && self.script_catalog.enabled_dlcs.contains("Domination")
            && (first || disaster.is_some())
        {
            self.swap_non_generic_missions(tag);
            if self.script_catalog.events.contains_key("ideagroups.1") {
                self.fire_revolution_event(tag, "ideagroups.1", None, date, None, None)
                    .map_err(|_| Block::Unavailable)?;
            }
        }
        Ok(())
    }
    fn dismiss_revolution_rebels(&mut self, tag: &str) -> Result<(), Block> {
        let ids: Vec<_> = self
            .rebels()
            .army_factions
            .iter()
            .filter_map(|(id, faction)| {
                let f = self.rebels().factions.get(faction)?;
                (f.owner_country == tag
                    && matches!(f.kind.as_str(), "revolutionary_rebels" | "anti_tax_rebels"))
                .then_some(*id)
            })
            .collect();
        for id in ids {
            let army = self.army_rows().get(&id).ok_or(Block::Unavailable)?.clone();
            self.disband_army(crate::REBEL_TAG, id)
                .map_err(|_| Block::Unavailable)?;
            self.forget_rebel_army(&army);
        }
        Ok(())
    }
}

#[cfg(test)]
mod f24_transition {
    use super::super::examples::*;
    use crate::revolution_types::{MilliPoints, RevolutionBlock};
    #[test]
    fn passive_conversion_bypasses_button_but_claim_must_match_the_incumbent() {
        let mut w = world();
        w.disasters.active.insert(
            "BBB".into(),
            crate::ActiveDisaster {
                id: "revolution".into(),
                started_on: date(),
            },
        );
        w.set_revolution_flag("BBB", "had_revolution", true, date());
        assert_eq!(
            w.can_embrace_revolution("BBB"),
            Err(RevolutionBlock::ActiveDisaster)
        );
        w.enact_disaster_revolution("BBB", date(), 1).unwrap();
        assert_eq!(w.revolution_target(), Some(&country("BBB")));
        embrace(&mut w, "FRA");
        assert_eq!(
            w.has_reform("FRA", "junior_revolutionary_republic_reform"),
            Some(true)
        );
        w.add_revolutionary_zeal("FRA", MilliPoints(25000));
        let claim = |w: &mut crate::World| {
            w.claim_revolution_target(&country("BBB"), &[country("FRA")], date())
        };
        assert_eq!(claim(&mut w), Ok(country("FRA")));
        assert_eq!(claim(&mut w), Err(RevolutionBlock::StaleTarget));
        assert_eq!(
            w.has_reform("FRA", "revolutionary_republic_reform"),
            Some(true)
        );
    }
}
