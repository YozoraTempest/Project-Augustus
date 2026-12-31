// SPDX-License-Identifier: GPL-3.0-only
use crate::Money;
use crate::{DirtyDomains as D, GameDate, MonarchPowerKind, TimedTask};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CultureStatus {
    Primary,
    Accepted,
    SameGroup,
    OtherGroup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CultureConversion {
    pub country: String,
    pub target: String,
    pub paid_dip: u32,
    pub task: TimedTask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CultureError {
    #[error("Not accepted")]
    NotAccepted,
    #[error("Not owned")]
    NotOwned,
    #[error("Slots full")]
    SlotsFull,
    #[error("Insufficient dev")]
    InsufficientDev,
    #[error("Is primary")]
    IsPrimary,
    #[error("Already accepted")]
    AlreadyAccepted,
    #[error("Requires an owned land province")]
    Ownership,
    #[error("Province is occupied")]
    Occupied,
    #[error("Requires an owner core")]
    Core,
    #[error("Requires the owner's state religion")]
    Religion,
    #[error("No available target culture")]
    Target,
    #[error("Province already has the target culture")]
    SameCulture,
    #[error("Culture conversion is already underway")]
    Active,
    #[error("No culture conversion to cancel")]
    Inactive,
    #[error("Insufficient diplomatic power")]
    Funds,
    #[error("Completion date is outside the supported calendar")]
    Date,
}

impl CultureError {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::NotAccepted => "culture_not_accepted",
            Self::NotOwned => "culture_not_owned",
            Self::SlotsFull => "culture_slots_full",
            Self::InsufficientDev => "culture_insufficient_dev",
            Self::IsPrimary => "culture_is_primary",
            Self::AlreadyAccepted => "culture_already_accepted",
            Self::Ownership => "culture_ownership",
            Self::Occupied => "culture_occupied",
            Self::Core => "culture_core",
            Self::Religion => "culture_religion",
            Self::Target => "culture_target",
            Self::SameCulture => "culture_same_culture",
            Self::Active => "culture_active",
            Self::Inactive => "culture_inactive",
            Self::Funds => "culture_funds",
            Self::Date => "culture_date",
        }
    }
}

impl super::World {
    pub fn with_culture_groups(mut self, groups: BTreeMap<String, String>) -> Self {
        self.culture_groups = groups.into();
        self
    }

    pub fn culture_status(&self, id: u32) -> Option<CultureStatus> {
        let province = self.province(id)?;
        let country = self.country(province.owner.as_deref()?)?;
        let local = province.culture.as_ref()?;
        let primary = country.primary_culture.as_ref()?;
        Some(if local == primary {
            CultureStatus::Primary
        } else if country.accepted_cultures.contains(local) {
            CultureStatus::Accepted
        } else if self.culture_groups.get(local)? == self.culture_groups.get(primary)? {
            CultureStatus::SameGroup
        } else {
            CultureStatus::OtherGroup
        })
    }

    pub fn culture_tax(&self, id: u32) -> i64 {
        let key = crate::ModifierKey::LocalTaxModifier;
        let mut modifiers = crate::ModifierAccumulator::new(key);
        self.collect_culture_modifier(id, key, &mut modifiers);
        modifiers.finish().permille_total
    }

    pub fn quote_culture_conversion(
        &self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<CultureConversion, CultureError> {
        use CultureError as E;
        let province = self
            .province(id)
            .filter(|p| self.is_active_land(id) && p.owner.as_deref() == Some(tag))
            .ok_or(E::Ownership)?;
        if province.controller.as_deref() != Some(tag) {
            return Err(E::Occupied);
        }
        if !province.cores.contains(tag) {
            return Err(E::Core);
        }
        let country = &self.countries[tag];
        if country.religion.is_none() || country.religion != province.religion {
            return Err(E::Religion);
        }
        if province.culture_conversion.is_some() {
            return Err(E::Active);
        }
        let target = country
            .primary_culture
            .as_ref()
            .filter(|c| self.culture_groups.contains_key(*c))
            .ok_or(E::Target)?;
        let source = province
            .culture
            .as_ref()
            .filter(|c| self.culture_groups.contains_key(*c))
            .ok_or(E::Target)?;
        if source == target {
            return Err(E::SameCulture);
        }
        let development = province.development.total().unwrap().min(30) as u32;
        let paid_dip = self.country_points(
            tag,
            crate::ModifierKey::CultureConversionCost,
            development * 10,
        );
        if country.monarch_power.dip < paid_dip {
            return Err(E::Funds);
        }
        let task = TimedTask::append(date, None, (development * 300).max(1)).ok_or(E::Date)?;
        Ok(CultureConversion {
            country: tag.into(),
            target: target.clone(),
            paid_dip,
            task,
        })
    }

    pub(crate) fn start_culture_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), CultureError> {
        let project = self.quote_culture_conversion(tag, id, date)?;
        self.countries
            .get_mut(tag)
            .unwrap()
            .monarch_power
            .spend(MonarchPowerKind::Dip, project.paid_dip)
            .map_err(|_| CultureError::Funds)?;
        self.provinces.get_mut(&id).unwrap().culture_conversion = Some(project);
        self.culture_conversions.insert(id);
        self.mark_culture_conversion(id, tag);
        Ok(())
    }

    pub(crate) fn cancel_culture_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), CultureError> {
        let project = self
            .province(id)
            .and_then(|p| p.culture_conversion.as_ref())
            .filter(|p| p.country == tag)
            .ok_or(CultureError::Inactive)?;
        let progress = project.task.progress(date);
        let refund = (u64::from(project.paid_dip) * u64::from(progress.remaining_days)
            / u64::from(progress.total_days)) as u32;
        self.countries
            .get_mut(tag)
            .unwrap()
            .monarch_power
            .gain(MonarchPowerKind::Dip, refund);
        self.clear_culture_conversion(id, tag);
        Ok(())
    }

    pub(super) fn clear_culture_conversion(&mut self, id: u32, tag: &str) {
        self.provinces.get_mut(&id).unwrap().culture_conversion = None;
        self.culture_conversions.remove(&id);
        self.mark_culture_conversion(id, tag);
    }

    fn mark_culture_conversion(&mut self, id: u32, tag: &str) {
        self.change_log.province(
            D::PROVINCE_ECO | D::MONARCH_PWR | D::MODIFIERS | D::MANPOWER | D::REBELS | D::TREASURY,
            id,
            Some(tag),
        );
    }

    pub(crate) fn advance_culture_conversions(&mut self, date: GameDate) {
        for id in self.culture_conversions.iter().copied().collect::<Vec<_>>() {
            let province = &self.provinces[&id];
            let project = province.culture_conversion.as_ref().unwrap();
            if province.controller.as_deref() != Some(&project.country) {
                self.provinces
                    .get_mut(&id)
                    .unwrap()
                    .culture_conversion
                    .as_mut()
                    .unwrap()
                    .task
                    .defer_one_day();
            } else if project.task.is_complete(date) {
                let CultureConversion {
                    country, target, ..
                } = project.clone();
                self.change_sailor_capacity(&country, |w| {
                    w.provinces.get_mut(&id).unwrap().culture = Some(target);
                });
                self.clear_culture_conversion(id, &country);
            }
        }
    }

    pub(super) fn best_culture_conversion(&self, tag: &str, date: GameDate) -> Option<u32> {
        if self.culture_groups.is_empty()
            || self
                .culture_conversions
                .iter()
                .any(|id| self.provinces[id].owner.as_deref() == Some(tag))
        {
            return None;
        }
        self.owned_land_provinces(tag)
            .filter_map(|id| {
                let penalty = self.culture_tax(id);
                if penalty >= 0 {
                    return None;
                }
                let tax = self.provinces[&id].development.tax?;
                if tax == 0 {
                    return None;
                }
                let quote = self.quote_culture_conversion(tag, id, date).ok()?;
                Some((penalty * i64::from(tax), quote.paid_dip, id))
            })
            .min()
            .map(|(_, _, id)| id)
    }
}

impl super::World {
    pub(super) fn collect_culture_modifier(
        &self,
        id: u32,
        key: crate::ModifierKey,
        out: &mut crate::ModifierAccumulator,
    ) {
        let mut apply = |name: &str| {
            if !self.script_catalog.ambiguous_modifiers.contains(name)
                && let Some(&value) = self
                    .script_catalog
                    .modifiers
                    .get(name)
                    .and_then(|m| m.values.get(&key))
                && value != crate::ModifierValue::Permille(0)
                && value != crate::ModifierValue::Flat(Money::ZERO)
            {
                out.push(crate::ModifierEntry {
                    scope: crate::ModifierScope::Province,
                    source: crate::ModifierSource::CulturalDifference,
                    value,
                });
            }
        };
        match self.culture_status(id) {
            Some(CultureStatus::SameGroup) => apply("same_culture_group"),
            Some(CultureStatus::OtherGroup) => {
                apply("non_accepted_culture");
                if self.provinces[&id]
                    .owner
                    .as_deref()
                    .and_then(|tag| self.government(tag))
                    .is_some_and(|government| government.kind == "republic")
                {
                    apply("non_accepted_culture_republic");
                }
            }
            _ => {}
        }
    }

    pub fn max_accepted_cultures(&self, tag: &str) -> usize {
        (Money::from(self.culture_rules.base_max_accepted_cultures)
            + self
                .country_flat(tag, crate::ModifierKey::NumAcceptedCultures)
                .floor())
        .max(Money::ZERO)
        .try_into()
        .unwrap_or_default()
    }
    /// Returns the culture group that a culture belongs to.
    pub fn culture_group_of(&self, culture: &str) -> Option<&str> {
        self.culture_groups.get(culture).map(String::as_str)
    }
    /// Returns the diplomatic power required to promote or demote a culture.
    pub fn culture_rank_cost_dip(&self, tag: &str, promote: bool) -> Option<u32> {
        self.country(tag)?;
        let base = if promote {
            self.culture_rules.promote_cost_dip
        } else {
            self.culture_rules.demote_cost_dip
        };
        Some(self.culture_rank_price(tag, promote, base))
    }
    fn culture_rank_price(&self, tag: &str, promote: bool, base: u32) -> u32 {
        let key = if promote {
            crate::ModifierKey::PromoteCultureCost
        } else {
            crate::ModifierKey::AllPowerCost
        };
        self.country_points(tag, key, base)
    }
    pub fn cultural_development(&self, tag: &str) -> BTreeMap<&str, u64> {
        let mut totals = BTreeMap::new();
        for id in self.owned_land_provinces(tag) {
            let p = &self.provinces[&id];
            if let Some(c) = p.culture.as_deref()
                && p.cores.contains(tag)
            {
                *totals.entry(c).or_default() += p.development.total().unwrap_or_default();
            }
        }
        totals
    }
    pub(crate) fn change_culture_rank(
        &mut self,
        tag: &str,
        culture: &str,
        promote: bool,
        date: GameDate,
    ) -> Result<(), CultureError> {
        use CultureError as E;
        let c = self.country(tag).ok_or(E::NotOwned)?;
        let rules = &self.culture_rules;
        let (base, expiry) = if promote {
            if c.primary_culture.as_deref() == Some(culture) {
                return Err(E::IsPrimary);
            }
            if c.accepted_cultures.contains(culture) {
                return Err(E::AlreadyAccepted);
            }
            if c.accepted_cultures.len() >= self.max_accepted_cultures(tag) {
                return Err(E::SlotsFull);
            }
            let dev = self
                .cultural_development(tag)
                .get(culture)
                .copied()
                .ok_or(E::NotOwned)?;
            if dev < u64::from(rules.min_dev_to_promote) {
                return Err(E::InsufficientDev);
            }
            (rules.promote_cost_dip, None)
        } else {
            if !c.accepted_cultures.contains(culture) {
                return Err(E::NotAccepted);
            }
            (
                rules.demote_cost_dip,
                Some(
                    date.checked_add_months(u32::from(rules.demote_unrest_years) * 12)
                        .ok_or(E::Date)?,
                ),
            )
        };
        let cost = self.culture_rank_price(tag, promote, base);
        let c = self.countries.get_mut(tag).unwrap();
        c.monarch_power
            .spend(MonarchPowerKind::Dip, cost)
            .map_err(|_| E::Funds)?;
        self.change_sailor_capacity(tag, |w| {
            let accepted = &mut w.countries.get_mut(tag).unwrap().accepted_cultures;
            if promote {
                accepted.insert(culture.into());
            } else {
                accepted.remove(culture);
            }
        });
        let dirty = D::MONARCH_PWR
            | D::MODIFIERS
            | D::PROVINCE_ECO
            | D::SCRIPT
            | D::REBELS
            | D::MANPOWER
            | D::TREASURY;
        self.change_log.country(dirty, tag);
        for id in self
            .owned_land_provinces(tag)
            .filter(|id| self.provinces[id].culture.as_deref() == Some(culture))
            .collect::<Vec<_>>()
        {
            if let Some(end) = expiry {
                let list = self.script_state.province_modifiers.entry(id).or_default();
                list.retain(|m| m.id != "accepted_culture_demoted");
                list.push(crate::script::TimedModifier {
                    id: "accepted_culture_demoted".into(),
                    expires_on: Some(end),
                    hidden: false,
                });
            }
            self.change_log.province(dirty, id, Some(tag));
        }
        Ok(())
    }
}
