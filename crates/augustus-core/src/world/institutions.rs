// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    CommandError, DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey,
    ModifierScope, ModifierSource, MonarchPowerKind, Money, REBEL_TAG, SaveError, World,
    institution::{InstitutionError as E, *},
    script::{Evaluator, ScopeContext, ScopeTarget},
};
use std::sync::OnceLock;

mod trade_centers;

impl World {
    pub fn institutions(&self) -> &InstitutionState {
        &self.institutions
    }
    pub fn institution_rules(&self) -> &InstitutionRules {
        &self.institution_rules
    }

    pub fn with_institution_rules(mut self, rules: InstitutionRules, date: GameDate) -> Self {
        self.modifier_date = Some(date);
        self.institution_rules = rules.into();
        self.modifier_keys.sources.take();
        self.institutions = InstitutionState::default().into();
        self.replay_institutions(date);
        self
    }

    pub(super) fn restore_institutions(
        &mut self,
        saved: crate::InstitutionState,
        date: GameDate,
    ) -> Result<(), SaveError> {
        self.modifier_date = Some(date);
        self.institutions = saved.into();
        let state = &self.institutions;
        let known = |key: &String| {
            self.institution_rules
                .definitions
                .iter()
                .any(|def| def.id == *key)
        };
        if state
            .origins
            .iter()
            .any(|(key, o)| !known(key) || o.date > date || !self.is_active_land(o.province))
            || state.country_embraced.iter().any(|(tag, ids)| {
                tag == REBEL_TAG
                    || self.country(tag).is_none()
                    || ids.iter().any(|key| !state.origins.contains_key(key))
            })
            || state.province_progress.iter().any(|(&id, map)| {
                !self.is_active_land(id)
                    || map
                        .iter()
                        .any(|(key, n)| !known(key) || !(1..=FULL_PROGRESS).contains(n))
            })
            || state.trade_center_levels.iter().any(|(&id, &level)| {
                !self.is_active_land(id)
                    || !self.institution_rules.trade_centers.contains_key(&id)
                    || self.trade_center_tier(id, level).is_none()
            })
        {
            return Err(SaveError::IncompatibleContent);
        }
        Ok(())
    }

    fn institution_provinces(&self) -> impl Iterator<Item = u32> + '_ {
        self.active_provinces.iter().copied().filter(|&id| {
            self.is_active_land(id)
                && self.provinces[&id]
                    .owner
                    .as_deref()
                    .is_some_and(|tag| tag != REBEL_TAG)
        })
    }

    fn replay_institutions(&mut self, date: GameDate) {
        let rules = self.institution_rules.clone();
        for def in &rules.definitions {
            if i32::from(def.historical_start_year) > i32::from(date.year()) {
                continue;
            }
            let eval = Evaluator::new(self, date, None);
            let hits: Vec<_> = self
                .institution_provinces()
                .filter(|&id| {
                    eval.eval_bool(
                        &ScopeContext::new(ScopeTarget::Province(id)),
                        &def.history_trigger,
                    )
                })
                .collect();
            let Some(&first) = hits.first() else { continue };
            let province = def
                .historical_start_province
                .filter(|&p| {
                    self.is_active_land(p) && self.provinces[&p].owner.as_deref() != Some(REBEL_TAG)
                })
                .unwrap_or(first);
            let origin = GameDate::new(def.historical_start_year as i16, 1, 1).unwrap_or(date);
            self.institutions.origins.insert(
                def.id.clone(),
                InstitutionOrigin {
                    province,
                    date: origin,
                },
            );
            for id in hits {
                if self.institutions.progress(id, &def.id) == 0 {
                    self.institutions.advance(id, &def.id, FULL_PROGRESS.into());
                }
            }
            for tag in self
                .owned_land
                .keys()
                .filter(|tag| tag.as_str() != REBEL_TAG)
            {
                let (present, total) = self.institution_coverage(tag, &def.id);
                if total > 0 && present * 10 >= total
                    || self.countries[tag]
                        .capital
                        .is_some_and(|id| self.institutions.progress(id, &def.id) == FULL_PROGRESS)
                {
                    self.institutions
                        .country_embraced
                        .entry(tag.clone())
                        .or_default()
                        .insert(def.id.clone());
                }
            }
        }
    }

    fn spawn_institutions(&mut self, date: GameDate) {
        let rules = self.institution_rules.clone();
        let rank = OnceLock::new();
        for def in &rules.definitions {
            let age = i32::from(date.year()) - i32::from(def.historical_start_year);
            if age < 0 || self.institutions.origins.contains_key(&def.id) {
                continue;
            }
            let mut eval = Evaluator::new(self, date, None);
            eval.trade_rank = Some(&rank);
            let candidates: Vec<_> = self
                .institution_provinces()
                .filter(|&id| {
                    eval.eval_bool(
                        &ScopeContext::new(ScopeTarget::Province(id)),
                        &def.can_start,
                    )
                })
                .collect();
            let province = if candidates.is_empty() {
                if age <= 5 {
                    continue;
                }
                let Some(best) = self.institution_provinces().max_by_key(|&id| {
                    (
                        self.provinces[&id].development.total(),
                        std::cmp::Reverse(id),
                    )
                }) else {
                    continue;
                };
                best
            } else {
                candidates[self.institutions.rng.next_bounded(candidates.len() as u64) as usize]
            };
            self.institutions
                .origins
                .insert(def.id.clone(), InstitutionOrigin { province, date });
            self.institutions
                .advance(province, &def.id, FULL_PROGRESS.into());
            self.change_log.province(
                D::INSTITUTIONS | D::SCRIPT,
                province,
                self.provinces[&province].owner.as_deref(),
            );
        }
    }

    /// Monthly progress in thousandths of a percentage point, before saturation.
    pub fn institution_monthly_growth(&self, id: u32, key: &str, date: GameDate) -> u32 {
        let Some(def) = self
            .institution_rules
            .definitions
            .iter()
            .find(|d| d.id == key)
        else {
            return 0;
        };
        if !self.is_active_land(id)
            || self.provinces[&id]
                .owner
                .as_deref()
                .is_none_or(|tag| tag == REBEL_TAG)
            || !self.institutions.origins.contains_key(key)
            || self.institutions.progress(id, key) == FULL_PROGRESS
        {
            return 0;
        }
        self.spread_delta(id, def, &Evaluator::new(self, date, None))
    }

    fn spread_delta(&self, id: u32, def: &InstitutionDef, eval: &Evaluator<'_>) -> u32 {
        let p = &self.provinces[&id];
        let tag = p.owner.as_deref().unwrap();
        // ROOT owns the destination. Entering an origin then makes this province PREV.
        let scope = ScopeContext::country(tag)
            .enter(ScopeTarget::Province(id))
            .unwrap();
        if !eval.eval_bool(&scope, &def.can_embrace) {
            return 0;
        }
        let dev = p.development.total().unwrap_or(0);
        let rate: i128 = def
            .spread_rules
            .iter()
            .filter(|rule| eval.eval_bool(&scope, &rule.trigger))
            .map(|rule| i128::from(rule.factor) * if rule.scale { i128::from(dev) } else { 1 })
            .sum();
        let rate = rate
            + if self.papacy.cardinal_provinces.contains(&id)
                && self.bull_mechanic("cardinals_spread_institution")
            {
                i128::from(self.papacy_rules.cardinals_institution_growth) * 1000
            } else {
                0
            };
        let rate = rate + i128::from(self.sharing_growth(tag, id, &def.id, eval.date));
        if rate <= 0 {
            return 0;
        }
        let global = self.country_rate(tag, ModifierKey::GlobalInstitutionSpread);
        let local = self
            .province_modifier_breakdown(id, ModifierKey::LocalInstitutionSpread)
            .unwrap()
            .permille_total;
        // Script factors are annual. Apply both permille multipliers before rounding.
        let delta = rate * institution_spread_factor_millionths(global, local) / 12_000_000;
        delta.min(FULL_PROGRESS.into()) as u32
    }

    pub(crate) fn settle_institutions(&mut self, date: GameDate) {
        if date.month() == 1 {
            self.spawn_institutions(date);
        }
        // All provinces see the same frontier, independent of traversal order.
        let rules = self.institution_rules.clone();
        let mut changes = Vec::new();
        let rank = OnceLock::new();
        let mut eval = Evaluator::new(self, date, None);
        eval.trade_rank = Some(&rank);
        for def in &rules.definitions {
            if !self.institutions.origins.contains_key(&def.id) {
                continue;
            }
            for id in self.institution_provinces() {
                if self.institutions.progress(id, &def.id) == FULL_PROGRESS {
                    continue;
                }
                let delta = self.spread_delta(id, def, &eval);
                if delta > 0 {
                    changes.push((id, &def.id, i64::from(delta)));
                }
            }
        }
        for (id, key, delta) in changes {
            self.institutions.advance(id, key, delta);
            self.change_log.province(
                D::INSTITUTIONS | D::SCRIPT,
                id,
                self.provinces[&id].owner.as_deref(),
            );
        }
        self.prune_sharing(date);
    }

    pub(super) fn collect_institution_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let Some(ids) = self.institutions.country_embraced.get(tag) else {
            return;
        };
        for def in &self.institution_rules.definitions {
            for &(k, value) in &def.bonus {
                if k == key && ids.contains(&def.id) {
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::InstitutionBonus { id: def.id.clone() },
                        value,
                    });
                }
            }
        }
    }

    /// Autonomy is measured in thousandths of a percentage point.
    pub fn institution_coverage(&self, tag: &str, key: &str) -> (u64, u64) {
        let mut total = 0;
        let mut present = 0;
        for id in self.owned_land_provinces(tag) {
            let dev = self.provinces[&id].development.total().unwrap_or_default();
            let effective =
                dev * u64::from(100_000 - self.province_effective_autonomy_milli(id).unwrap());
            total += effective;
            if self.institutions.progress(id, key) == FULL_PROGRESS {
                present += effective;
            }
        }
        (present, total)
    }

    pub fn quote_embrace_institution(
        &self,
        tag: &str,
        key: &str,
        date: GameDate,
    ) -> Result<Money, E> {
        if !self.institutions.origins.contains_key(key) {
            return Err(E::Inactive);
        }
        if tag == REBEL_TAG {
            return Err(E::Prerequisite);
        }
        if self.institutions.embraced(tag, key) {
            return Err(E::AlreadyEmbraced);
        }
        let (present, total) = self.institution_coverage(tag, key);
        if total == 0 || present * 10 < total {
            return Err(E::Threshold);
        }
        let def = self
            .institution_rules
            .definitions
            .iter()
            .find(|d| d.id == key)
            .ok_or(E::Inactive)?;
        let eval = Evaluator::new(self, date, None);
        if !self.owned_land_provinces(tag).any(|id| {
            self.institutions.progress(id, key) == FULL_PROGRESS
                && eval.eval_bool(
                    &ScopeContext::country(tag)
                        .enter(ScopeTarget::Province(id))
                        .unwrap(),
                    &def.can_embrace,
                )
        }) {
            return Err(E::Prerequisite);
        }
        let base = Money::from(total - present) / Money::from(100_000)
            * self.institution_rules.embrace_cost;
        Ok(
            (base * Money::new(self.country_factor(tag, ModifierKey::EmbracementCost), 3))
                .max(Money::ONE),
        )
    }

    pub(crate) fn embrace_institution(
        &mut self,
        tag: &str,
        key: String,
        date: GameDate,
    ) -> Result<(), E> {
        let cost = self.quote_embrace_institution(tag, &key, date)?;
        let finances = &mut self.countries.get_mut(tag).unwrap().finances;
        if finances.treasury() < cost {
            return Err(E::Funds);
        }
        finances.spend(cost);
        self.institutions
            .country_embraced
            .entry(tag.into())
            .or_default()
            .insert(key);
        self.prune_sharing(date);
        self.rescore_great_power(tag, date);
        self.change_log.country(
            D::INSTITUTIONS | D::TREASURY | D::MODIFIERS | D::TRADE | D::MANPOWER | D::SCRIPT,
            tag,
        );
        Ok(())
    }

    pub fn quote_develop_province(
        &self,
        tag: &str,
        id: u32,
        kind: DevelopmentKind,
    ) -> Result<u32, E> {
        let p = self
            .owned_controlled_land(tag, id)
            .map_err(|_| E::InvalidProvince)?;
        if tag == REBEL_TAG || !p.cores.contains(tag) {
            return Err(E::InvalidProvince);
        }
        let d = p.development;
        let slot = match kind {
            DevelopmentKind::Tax => d.tax,
            DevelopmentKind::Production => d.production,
            DevelopmentKind::Manpower => d.manpower,
        };
        if slot.is_none_or(|n| n == u32::MAX) {
            return Err(E::InvalidProvince);
        }
        let dev = d.total().ok_or(E::InvalidProvince)? as i64;
        // Each ten-point band adds another three percentage points per increment.
        let bands = dev / 10;
        let penalty = 30 * (bands * (dev % 10 + 1) + 5 * bands * (bands - 1));
        let rate: i64 = [
            ModifierKey::DevelopmentCost,
            ModifierKey::LocalDevelopmentCost,
        ]
        .into_iter()
        .map(|key| {
            self.province_modifier_breakdown(id, key)
                .unwrap()
                .permille_total
        })
        .sum();
        let rate = rate
            + if p.culture.is_some() && p.culture == self.country(tag).unwrap().primary_culture {
                self.country_rate(tag, ModifierKey::DevelopmentCostInPrimaryCulture)
            } else {
                0
            };
        let cost = i128::from(self.institution_rules.development_cost)
            * i128::from(
                (1000 + rate + penalty + self.country_rate(tag, ModifierKey::AllPowerCost))
                    .max(100),
            )
            / 1000;
        Ok(cost.clamp(1, u32::MAX.into()) as u32)
    }

    /// Actual gain from the next development point, capped at full presence.
    pub fn development_institution_gain(&self, id: u32) -> Option<(String, u32)> {
        let dev = self.province(id)?.development.total()? + 1;
        let rules = &self.institution_rules;
        let def = rules.definitions.iter().find(|def| {
            self.institutions.origins.contains_key(&def.id)
                && self.institutions.progress(id, &def.id) < FULL_PROGRESS
        })?;
        let bonus = u64::from(rules.development_bonus);
        let base = u64::from(rules.development_base);
        let cap = u64::from(rules.development_cap) * base;
        let delta = dev.min(cap.checked_div(bonus)?) * (1000 * bonus).checked_div(base)?;
        let remaining = FULL_PROGRESS - self.institutions.progress(id, &def.id);
        Some((def.id.clone(), delta.min(u64::from(remaining)) as u32))
    }

    pub(crate) fn develop_province(
        &mut self,
        tag: &str,
        id: u32,
        kind: DevelopmentKind,
        date: GameDate,
    ) -> Result<(), CommandError> {
        let cost = self.quote_develop_province(tag, id, kind)?;
        let stock = (self.provinces[&id].infrastructure.is_some() && self.port_sea(id).is_some())
            .then(|| self.sailors(tag).0);
        let gain = self.development_institution_gain(id);
        let d = &mut self.provinces.get_mut(&id).unwrap().development;
        let (power, slot) = match kind {
            DevelopmentKind::Tax => (MonarchPowerKind::Adm, &mut d.tax),
            DevelopmentKind::Production => (MonarchPowerKind::Dip, &mut d.production),
            DevelopmentKind::Manpower => (MonarchPowerKind::Mil, &mut d.manpower),
        };
        self.countries
            .get_mut(tag)
            .unwrap()
            .monarch_power
            .spend(power, cost)?;
        *slot = Some(slot.unwrap() + 1);
        if let Some(available) = stock {
            self.preserve_sailors(tag, available);
        }
        if self.provinces[&id].infrastructure.is_some() {
            self.change_log
                .province(D::MODIFIERS | D::CONSTRUCTION | D::MILITARY, id, Some(tag));
        }

        self.rescore_great_power(tag, date);
        if let Some((key, delta)) = gain {
            self.institutions.advance(id, &key, i64::from(delta));
        }

        self.change_log.province(
            D::INSTITUTIONS
                | D::PROVINCE_ECO
                | D::MONARCH_PWR
                | D::MANPOWER
                | D::TRADE
                | D::TREASURY
                | D::SCRIPT,
            id,
            Some(tag),
        );
        Ok(())
    }
}
