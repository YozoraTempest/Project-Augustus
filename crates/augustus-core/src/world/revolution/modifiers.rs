// SPDX-License-Identifier: GPL-3.0-only

use super::zeal::{AuthorityRules, ZealChange};
use crate::{
    DirtyDomains as D, GameDate, Money, World,
    revolution_types::{EffectiveAuthority, MilliPoints},
};

impl World {
    pub(crate) fn dormant_absolutism(&self, tag: &str) -> Option<u32> {
        self.revolution
            .history
            .dormant_absolutism
            .get(&self.revolution_instance(tag))
            .copied()
    }
    pub fn uses_revolutionary_zeal(&self, tag: &str) -> bool {
        self.revolution_enabled()
            && self.government_flag(tag, "uses_revolutionary_zeal") == Some(true)
    }
    pub fn effective_authority(&self, tag: &str) -> (EffectiveAuthority, MilliPoints) {
        if self.uses_revolutionary_zeal(tag) {
            let balance = self
                .revolution
                .history
                .authorities
                .get(&self.revolution_instance(tag))
                .map_or(MilliPoints(0), |a| a.effective(MilliPoints(0)).1);
            (EffectiveAuthority::Zeal, balance)
        } else if self.is_absolutism_active()
            && let Some(c) = self.country(tag)
        {
            (
                EffectiveAuthority::Absolutism,
                MilliPoints(c.absolutism_milli as i32),
            )
        } else {
            (EffectiveAuthority::None, MilliPoints(0))
        }
    }
    pub fn revolutionary_zeal(&self, tag: &str) -> Option<MilliPoints> {
        let (mode, points) = self.effective_authority(tag);
        (mode == EffectiveAuthority::Zeal).then_some(points)
    }
    pub fn max_revolutionary_zeal(&self, tag: &str) -> Option<MilliPoints> {
        self.uses_revolutionary_zeal(tag)
            .then(|| self.authority_rules(tag).zeal_cap())
    }
    fn authority_rules(&self, tag: &str) -> AuthorityRules {
        let coverage = self.revolution_coverage(tag).states;
        let base = (50_000 * coverage.completed)
            .checked_div(coverage.eligible)
            .unwrap_or(0) as i32;
        let mut bonus =
            if self.has_reform(tag, "junior_revolutionary_republic_reform") == Some(true) {
                25_000
            } else {
                50_000
            };
        if self
            .ages
            .countries
            .get(tag)
            .is_some_and(|a| a.golden_age_until.is_some())
        {
            bonus += 10_000;
        }
        if self.has_revolutionary_ideas(tag) {
            bonus += 5000;
        }
        AuthorityRules {
            absolutism_enabled: self.is_absolutism_active(),
            zeal_enabled: self.revolution_enabled(),
            uses_revolutionary_zeal: self.uses_revolutionary_zeal(tag),
            absolutism_cap: MilliPoints(0),
            zeal_base: MilliPoints(base),
            zeal_modifiers: MilliPoints(bonus),
            zeal_limit: MilliPoints(100_000),
            starting_zeal: MilliPoints(0),
        }
    }
    pub(crate) fn refresh_revolution_authority(&mut self, tag: &str) {
        if !self.revolution_enabled() || self.revolution.in_transition {
            return;
        }
        let id = self.revolution_instance(tag);
        if self.uses_revolutionary_zeal(tag) {
            let rules = self.authority_rules(tag);
            // Raw script metrics read the active balance. Keep the dormant value
            // in history so the intermediate monarchy cannot expose it.
            let country = self.countries.get_mut(tag).unwrap();
            self.revolution
                .history
                .dormant_absolutism
                .entry(id.clone())
                .or_insert(country.absolutism_milli);
            country.absolutism_milli = 0;
            self.revolution
                .history
                .authorities
                .entry(id)
                .or_default()
                .refresh(rules, &mut MilliPoints(0));
        } else if self.revolution.history.authorities.remove(&id).is_some() {
            if let Some(old) = self.revolution.history.dormant_absolutism.remove(&id)
                && let Some(country) = self.countries.get_mut(tag)
            {
                country.absolutism_milli = old;
            }
            self.adjust_absolutism(tag, 0);
        }
    }
    pub(in crate::world) fn apply_zeal(
        &mut self,
        tag: &str,
        change: ZealChange,
    ) -> Option<MilliPoints> {
        let rules = self.revolution.rules?;
        self.refresh_revolution_authority(tag);
        let id = self.revolution_instance(tag);
        let result = self
            .revolution
            .history
            .authorities
            .get_mut(&id)?
            .apply(change, &rules)?;
        self.change_log
            .country(D::REVOLUTION | D::AGES | D::MODIFIERS, tag);
        Some(result.points)
    }
    pub fn add_revolutionary_zeal(
        &mut self,
        tag: &str,
        amount: MilliPoints,
    ) -> Option<MilliPoints> {
        self.apply_zeal(tag, ZealChange::Script(amount))
    }
    pub(crate) fn strengthen_zeal(&mut self, tag: &str) -> Option<MilliPoints> {
        self.apply_zeal(tag, ZealChange::Strengthening)
    }
    pub(crate) fn zeal_strengthening_quote(&self, tag: &str) -> Option<(Money, Money)> {
        let current = self.revolutionary_zeal(tag)?.0;
        let gain = self
            .revolution
            .rules?
            .zeal_per_strengthening
            .0
            .min(self.max_revolutionary_zeal(tag)?.0 - current);
        Some((Money::new(current.into(), 3), Money::new(gain.into(), 3)))
    }
    pub fn revolutionary_guard_share_permille(&self, tag: &str) -> i32 {
        self.revolutionary_zeal(tag).map_or(0, |points| {
            (i64::from(points.0) * i64::from(self.revolution.guard_at_full) / 100000) as i32
        })
    }
    pub(super) fn settle_zeal(&mut self, date: GameDate) {
        let countries: Vec<_> = self
            .revolution
            .history
            .authorities
            .keys()
            .cloned()
            .collect();
        for id in countries {
            self.refresh_revolution_authority(&id.tag);
            let rate = if self.wars_of(&id.tag).next().is_none()
                && self
                    .owned_land_provinces(&id.tag)
                    .flat_map(|p| self.land_neighbors(p).into_iter().flat_map(|m| m.keys()))
                    .filter_map(|p| self.province_owner(*p))
                    .any(|c| c.tag() != id.tag && self.is_revolutionary(c.tag()) == Some(false))
            {
                self.revolution.peace_zeal
            } else {
                MilliPoints(0)
            };
            if let Some(a) = self.revolution.history.authorities.get_mut(&id)
                && a.settle_month(date, rate).is_some()
                && rate.0 != 0
            {
                self.change_log
                    .country(D::REVOLUTION | D::AGES | D::MODIFIERS, &id.tag);
            }
        }
    }
}

#[cfg(test)]
mod f22_authority {
    use super::super::examples::*;
    use crate::{
        AbsolutismAction, AgeDef, AgeRules, ModifierKey, ModifierValue, script::TriggerExpr,
    };
    #[test]
    fn zealous_government_suspends_absolutism_and_pays_for_each_strengthening_once() {
        let mut w = world().with_age_rules(
            AgeRules {
                base_max_absolutism: 100,
                absolutism_modifiers: vec![(ModifierKey::Discipline, ModifierValue::Permille(120))],
                definitions: vec![AgeDef {
                    id: "age_of_revolutions".into(),
                    start_year: 1700,
                    can_start: TriggerExpr::Always(true),
                    religious_conflicts: false,
                    papacy_factor_permille: 0,
                    absolutism_actions: [(AbsolutismAction::Stability, 1)].into(),
                    objectives: vec![],
                    abilities: vec![],
                }],
                ..Default::default()
            },
            date(),
        );
        w.country_mut("FRA").unwrap().absolutism_milli = 50000;
        let rate = |w: &crate::World| {
            w.country_modifier_breakdown("FRA", ModifierKey::Discipline)
                .unwrap()
                .permille_total
        };
        let before = rate(&w);
        embrace(&mut w, "FRA");
        assert_eq!(rate(&w), before - 60);
        assert_eq!(
            w.absolutism_after_action("FRA", AbsolutismAction::Stability),
            Some(50000)
        );
        let quote = w.quote_strengthen_government("FRA", date()).unwrap();
        w.strengthen_government("FRA", quote.clone(), date())
            .unwrap();
        assert!(w.strengthen_government("FRA", quote, date()).is_err());
        assert_eq!(w.country("FRA").unwrap().monarch_power.mil, 200);
        assert_eq!(w.revolutionary_zeal("FRA").unwrap().0, 5000);
        assert_eq!(rate(&w), before - 58);
    }
}
