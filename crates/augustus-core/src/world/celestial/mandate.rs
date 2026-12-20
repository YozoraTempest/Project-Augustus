// SPDX-License-Identifier: GPL-3.0-only

use super::{CelestialAccount, CelestialSeat, DISMANTLED, GameDate, World};
use crate::{
    CasusBelli, MandateWarRules, War,
    script::{Evaluator, ScopeContext, ScopeTarget, ScriptError},
};

impl World {
    fn mandate_contest(&self, challenger: &str, holder: &str) -> Option<&MandateWarRules> {
        let rules = &self.script_catalog.celestial_rules;
        if !rules.enabled
            || self.shadow_target.is_some()
            || self.script_state.global_flags.contains(DISMANTLED)
            || self.celestial_emperor() != Some(holder)
            || challenger == holder
            || !self.landed_celestial_country(challenger)
            || !self.landed_celestial_country(holder)
            || self.diplomacy.subject(challenger).is_some()
            || self.diplomacy.tributary_overlord(challenger).is_some()
            || self.celestial.reign == u64::MAX
        {
            return None;
        }
        rules.mandate_war.as_ref()
    }

    pub(in crate::world) fn mandate_cb(
        &self,
        attacker: &str,
        defender: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Option<CasusBelli> {
        let rules = self.mandate_contest(attacker, defender)?;
        self.government_rules()
            .government(&self.government(attacker)?.kind)?;
        let capital = self.country(defender)?.capital?;
        if self.province(capital)?.owner.as_deref() != Some(defender) {
            return None;
        }
        let mut context = ScopeContext::country(attacker);
        context.from = ScopeTarget::Country(defender.into());
        Evaluator::new(self, date, humans)
            .eval_bool(&context, &rules.prerequisites)
            .then_some(CasusBelli::TakeMandate {
                reign: self.celestial.reign,
            })
    }

    // 边界、文化、宗教和停战属于开战条件，成交只核验主战国、任期与当前资格。
    pub(in crate::world) fn mandate_terms(
        &self,
        war: &War,
        proposer: &str,
        target: &str,
    ) -> Option<&MandateWarRules> {
        if war.attacker() != proposer
            || war.defender() != target
            || war.casus_belli()
                != (CasusBelli::TakeMandate {
                    reign: self.celestial.reign,
                })
        {
            return None;
        }
        self.mandate_contest(proposer, target)
    }

    pub(crate) fn install_mandate(
        &mut self,
        old: &str,
        new: &str,
        rules: &MandateWarRules,
    ) -> Result<(), ScriptError> {
        self.mandate_contest(new, old)
            .ok_or(ScriptError::Unavailable)?;
        if let Some(rank) = rules.lost_rank {
            self.government_rules()
                .rank(rank)
                .ok_or(ScriptError::Unavailable)?;
            self.country_mut(old)
                .and_then(|c| c.government.as_mut())
                .ok_or(ScriptError::Unavailable)?
                .base_rank = rank;
            self.converge_government_absolutism(old);
        }
        // 在位账、诏令及已通过的中华改革只属于上届。各国贤能独立封存。
        let prior = std::mem::take(&mut self.celestial);
        self.clear_mandate_land();
        self.celestial.reign = prior.reign + 1;
        self.celestial.seat = CelestialSeat::Held {
            holder: new.into(),
            decree: None,
            mandate: CelestialAccount {
                balance: rules.mandate,
                ..Default::default()
            },
        };
        self.celestial.meritocracy = prior.meritocracy;
        self.celestial.meritocracy.insert(
            new.into(),
            CelestialAccount {
                balance: rules.meritocracy,
                ..Default::default()
            },
        );
        for tag in [old, new] {
            self.invalidate_celestial_reign(tag);
        }
        Ok(())
    }
}
