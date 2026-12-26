// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Conversion, ConversionError as E, DirtyDomains as D, Faith, GameDate, Money, ReligionRules,
    TimedTask,
};

impl super::World {
    pub fn with_religion_rules(mut self, rules: ReligionRules) -> Self {
        self.religion_rules = rules.into();
        self
    }

    pub(super) fn initialize_religions(&mut self, date: GameDate) {
        // Unlanded registry entries may carry a future country's historical faith.
        self.enabled_religions = self
            .religion_rules
            .faiths
            .iter()
            .filter(|(_, f)| f.enable_date.is_none_or(|d| d <= date))
            .map(|(id, _)| id.clone())
            .chain(
                self.country_entries()
                    .filter(|(tag, _)| self.owned_land_provinces(tag).next().is_some())
                    .filter_map(|(_, c)| c.religion.clone()),
            )
            .chain(
                self.province_entries()
                    .filter(|(id, _)| self.active_provinces.contains(id))
                    .filter_map(|(_, p)| p.religion.clone()),
            )
            .collect();
    }

    fn faith_pair(&self, tag: &str, id: u32) -> Option<(&Faith, &Faith, usize)> {
        let state = self.country(tag)?.religion.as_ref()?;
        let local = self.province(id)?.religion.as_ref()?;
        let faiths = &self.religion_rules.faiths;
        let (a, b) = (faiths.get(state)?, faiths.get(local)?);
        let kind = if state == local {
            0
        } else if a.group == b.group {
            1
        } else {
            2
        };
        Some((a, b, kind))
    }

    pub(super) fn collect_faith_modifiers(
        &self,
        tag: &str,
        key: crate::ModifierKey,
        into: &mut crate::ModifierAccumulator,
    ) {
        use crate::{ModifierEntry, ModifierKey::*, ModifierScope, ModifierSource, ModifierValue};
        let index = match key {
            ToleranceOwn => 0,
            ToleranceHeretic => 1,
            ToleranceHeathen => 2,
            GlobalMissionaryStrength => 3,
            _ => return,
        };
        let value = |tolerance: [i32; 3], strength: i32| {
            if index == 3 {
                ModifierValue::Permille(i64::from(strength))
            } else {
                ModifierValue::Flat(Money::from(tolerance[index]))
            }
        };
        let rules = &self.religion_rules;
        into.push(ModifierEntry {
            scope: ModifierScope::Global,
            source: ModifierSource::BaseRule,
            value: value(rules.base_tolerance, rules.base_strength_permille),
        });
        if let Some(id) = &self.countries[tag].religion
            && let Some(faith) = rules.faiths.get(id)
        {
            let bonus = value(faith.tolerance, faith.strength_permille);
            if bonus != ModifierValue::Flat(Money::ZERO) && bonus != ModifierValue::Permille(0) {
                into.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Religion { id: id.clone() },
                    value: bonus,
                });
            }
        }
    }
    pub fn province_tolerance(&self, id: u32) -> Option<Money> {
        self.tolerance_with(id, |key| {
            Some(self.province_modifier_breakdown(id, key)?.flat_total)
        })
    }

    pub(super) fn tolerance_with(
        &self,
        id: u32,
        local: impl FnOnce(crate::ModifierKey) -> Option<Money>,
    ) -> Option<Money> {
        let owner = self.province(id)?.owner.as_deref()?;
        let (_, _, kind) = self.faith_pair(owner, id)?;
        use crate::ModifierKey::*;
        let key = [ToleranceOwn, ToleranceHeretic, ToleranceHeathen][kind];
        let penalty = self.rebels.tolerance_penalty_until.contains_key(owner);
        let tolerance = local(key)? - Money::from(i32::from(penalty));
        Some(if kind == 0 {
            tolerance
        } else {
            tolerance.min(Money::from(3))
        })
    }

    pub(super) fn intolerance_tax(&self, id: u32) -> i64 {
        self.tax_from_tolerance(self.province_tolerance(id))
    }

    pub(super) fn tax_from_tolerance(&self, tolerance: Option<Money>) -> i64 {
        let tolerance = tolerance.unwrap_or_default().min(Money::ZERO);
        i64::try_from(
            (tolerance * Money::from(self.religion_rules.intolerance_tax_permille)).round(),
        )
        .unwrap_or_default()
    }

    fn unity_weight(&self, id: u32, tag: &str) -> u32 {
        match self.faith_pair(tag, id) {
            None | Some((_, _, 0)) => 1_000,
            Some(_) => {
                let weight = (Money::ONE + self.province_tolerance(id).unwrap_or_default())
                    * Money::from(250);
                u32::try_from(weight.max(Money::ZERO).min(Money::from(1000)).round()).unwrap()
            }
        }
    }

    pub fn religious_unity_permille(&self, tag: &str) -> Option<u32> {
        let state = self.country(tag)?.religion.as_ref()?;
        let faith = self.religion_rules.faiths.get(state)?;
        let (weighted, total) = self.owned_land_provinces(tag).fold((0, 0), |(w, t), id| {
            let dev = self.provinces[&id].development.total().unwrap();
            (w + dev * u64::from(self.unity_weight(id, tag)), t + dev)
        });
        let base = weighted.checked_div(total).unwrap_or(1_000);
        Some((base as i64 + i64::from(faith.unity_permille)).clamp(0, 1_000) as u32)
    }

    pub fn missionaries(&self, tag: &str) -> Option<(u32, u32)> {
        let state = self.country(tag)?.religion.as_ref()?;
        let faith = self.religion_rules.faiths.get(state)?;
        let used = self
            .conversions
            .iter()
            .filter(|id| self.provinces[id].conversion.as_ref().unwrap().country == tag)
            .count() as u32;
        Some((
            (self.religion_rules.base_missionaries + faith.missionaries).max(0) as u32,
            used,
        ))
    }

    pub fn quote_conversion(&self, tag: &str, id: u32, date: GameDate) -> Result<Conversion, E> {
        let province = self
            .province(id)
            .filter(|p| self.is_active_land(id) && p.owner.as_deref() == Some(tag))
            .ok_or(E::Ownership)?;
        if province.controller.as_deref() != Some(tag) {
            return Err(E::Occupied);
        }
        if province.conversion.is_some() {
            return Err(E::AlreadyAssigned);
        }
        let (faith, local, kind) = self.faith_pair(tag, id).ok_or(E::UnknownFaith)?;
        if kind == 0 {
            return Err(E::SameFaith);
        }
        let (capacity, used) = self.missionaries(tag).ok_or(E::UnknownFaith)?;
        if used >= capacity {
            return Err(E::Capacity);
        }
        let dev = province.development.total().unwrap();
        // Thousandths of monthly progress. The signed strength also includes
        // the province faith's resistance and the development penalty.
        let strength = self
            .province_modifier_breakdown(id, crate::ModifierKey::GlobalMissionaryStrength)
            .unwrap()
            .permille_total
            + if kind == 1 {
                self.country_rate(tag, crate::ModifierKey::GlobalHereticMissionaryStrength)
            } else {
                0
            }
            + i64::from(faith.other_strength_permille[kind - 1])
            - i64::from(local.resistance_permille)
            - dev as i64 * i64::from(self.religion_rules.strength_penalty_per_dev);
        if strength <= 0 {
            return Err(E::Strength);
        }
        let days = 30_000_u32.div_ceil(strength.min(30_000) as u32);
        let task = TimedTask::append(date, None, days).ok_or(E::Date)?;
        // Deterministic linear maintenance approximation, prepaid at the quoted
        // rate. Paused days do not cost anything, and unused days are refundable.
        let autonomy = self
            .province_effective_autonomy_milli(id)
            .ok_or(E::Ownership)?;
        let monthly = Money::new(dev.min(30) as i64 * 5, 2)
            * (Money::ONE + Money::new(i64::from(autonomy) * 75, 5))
            * (Money::ONE + Money::new(i64::from(faith.maintenance_permille), 3)).max(Money::ZERO);
        let paid = (monthly * Money::from(days) / Money::from(30)).trunc_with_scale(3);
        let country = &self.countries[tag];
        if country.finances.treasury() < paid {
            return Err(E::Funds);
        }
        Ok(Conversion {
            country: tag.into(),
            target: country.religion.clone().unwrap(),
            task,
            paid,
        })
    }

    pub(crate) fn start_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Money, E> {
        let project = self.quote_conversion(tag, id, date)?;
        let paid = project.paid;
        self.countries.get_mut(tag).unwrap().finances.spend(paid);
        self.provinces.get_mut(&id).unwrap().conversion = Some(project);
        self.conversions.insert(id);
        self.mark_conversion(id, tag);
        Ok(paid)
    }

    pub(crate) fn cancel_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Money, E> {
        let project = self
            .province(id)
            .and_then(|p| p.conversion.as_ref())
            .filter(|p| p.country == tag)
            .ok_or(E::NotAssigned)?;
        let progress = project.task.progress(date);
        let refund = (project.paid * Money::from(progress.remaining_days)
            / Money::from(progress.total_days))
        .trunc_with_scale(3);
        self.countries.get_mut(tag).unwrap().finances.refund(refund);
        self.clear_conversion(id, tag);
        Ok(refund)
    }

    pub(super) fn clear_conversion(&mut self, id: u32, tag: &str) {
        self.provinces.get_mut(&id).unwrap().conversion = None;
        self.conversions.remove(&id);
        self.mark_conversion(id, tag);
    }

    fn mark_conversion(&mut self, id: u32, tag: &str) {
        self.change_log
            .province(D::PROVINCE_ECO | D::TREASURY | D::MODIFIERS, id, Some(tag));
    }

    pub(crate) fn advance_conversions(&mut self, date: GameDate) {
        for id in self.conversions.iter().copied().collect::<Vec<_>>() {
            let province = &self.provinces[&id];
            let project = province.conversion.as_ref().unwrap();
            if province.controller.as_deref() != Some(&project.country) {
                let project = self
                    .provinces
                    .get_mut(&id)
                    .unwrap()
                    .conversion
                    .as_mut()
                    .unwrap();
                project.task.defer_one_day();
            } else if project.task.is_complete(date) {
                let Conversion {
                    country, target, ..
                } = project.clone();
                let owner = self.provinces[&id].owner.clone();
                let previous_religion = self.provinces[&id].religion.clone();
                let development = self.provinces[&id].development.total().unwrap_or(0);
                self.provinces.get_mut(&id).unwrap().religion = Some(target);
                let charged = owner.as_deref() == Some(country.as_str())
                    && previous_religion.as_deref() != self.provinces[&id].religion.as_deref()
                    && self
                        .countries
                        .get(&country)
                        .and_then(|country| country.religion.as_deref())
                        == self.provinces[&id].religion.as_deref();
                if charged {
                    self.charge_harmony_conversion_loss(&country, development, date);
                }
                self.maintain_cardinals(false);
                self.clear_conversion(id, &country);
            }
        }
    }

    pub(super) fn best_conversion(&self, tag: &str, date: GameDate, reserve: Money) -> Option<u32> {
        let (capacity, used) = self.missionaries(tag)?;
        if used >= capacity {
            return None;
        }
        let funds = self.countries[tag].finances.treasury() - reserve;
        self.owned_land_provinces(tag)
            .filter_map(|id| {
                let weight = 1_000 - self.unity_weight(id, tag);
                if weight == 0 && self.intolerance_tax(id) == 0 {
                    return None;
                }
                let quote = self.quote_conversion(tag, id, date).ok()?;
                let dev = self.provinces[&id].development.total().unwrap();
                (quote.paid <= funds).then_some((
                    std::cmp::Reverse(dev * u64::from(weight)),
                    quote.paid,
                    id,
                ))
            })
            .min()
            .map(|(_, _, id)| id)
    }
}
