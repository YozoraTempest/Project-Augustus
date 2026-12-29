// SPDX-License-Identifier: GPL-3.0-only
use super::CountryInstance;
use crate::{DirtyDomains as D, GameDate, World};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryLineage {
    pub old_instance: CountryInstance,
    pub new_instance: CountryInstance,
    pub date: GameDate,
}
pub type IdentityMigrationResult = CountryLineage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldEvent {
    IdentityChanged(CountryLineage),
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryIdentity {
    pub is_former_colonial_nation: bool,

    pub definition_id: Option<String>,
    /// An explicit absence survives a changed opening selector and tag migration.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_national_ideas: bool,
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentitySyncSnapshot {
    pub history: Vec<CountryLineage>,
    pub countries: BTreeMap<String, CountryIdentity>,
    pub province_names: BTreeMap<u32, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdentityError {
    #[error("inactive source country")]
    Inactive,
    #[error("unknown country definition")]
    Unknown,
    #[error("target already in use")]
    Occupied,
    #[error("reserved dynamic tag")]
    Dynamic,
    #[error("cyclic country lineage")]
    Cycle,
    #[error("invalid identity history")]
    InvalidHistory,
    #[error("invalid rank or missing government")]
    Rank,
    #[error("unknown province")]
    Province,
}

impl World {
    pub fn capture_identity_lineage(&self) -> IdentitySyncSnapshot {
        (*self.lineage).clone()
    }
    pub fn restore_identity_lineage(
        &mut self,
        state: IdentitySyncSnapshot,
    ) -> Result<(), IdentityError> {
        if state
            .history
            .windows(2)
            .any(|edges| edges[0].date > edges[1].date)
        {
            return Err(IdentityError::InvalidHistory);
        }
        let mut retired = std::collections::BTreeSet::new();
        let mut parents = BTreeMap::new();
        for edge in &state.history {
            let a = &edge.old_instance;
            let b = &edge.new_instance;
            if self.country(&a.tag).is_none()
                || self.country(&b.tag).is_none()
                || !retired.insert(a)
                || retired.contains(b)
                || a.generation == 0
                || b.generation < 2
                || a.generation >= self.country_instance(&a.tag).generation
                || b.generation > self.country_instance(&b.tag).generation
                || parents.insert(b, a).is_some()
            {
                return Err(IdentityError::InvalidHistory);
            }
            let mut at = a;
            while let Some(parent) = parents.get(at) {
                if at.tag == b.tag {
                    return Err(IdentityError::Cycle);
                }
                at = parent;
            }
            if at.tag == b.tag {
                return Err(IdentityError::Cycle);
            }
        }
        if state.countries.iter().any(|(t, c)| {
            self.country(t).is_none()
                || (c.no_national_ideas && c.definition_id.is_some())
                || c.definition_id
                    .as_ref()
                    .is_some_and(|id| self.national_definition(id).is_none())
        }) || state
            .province_names
            .keys()
            .any(|p| !self.provinces.contains_key(p))
        {
            return Err(IdentityError::InvalidHistory);
        }
        self.modifier_keys.sources.take();
        self.lineage = state.into();
        self.identity_events.clear();
        self.change_log.mark(D::ALL);
        Ok(())
    }
    pub(crate) fn identity_events(&self) -> &[WorldEvent] {
        &self.identity_events
    }
    pub fn take_identity_events(&mut self) -> Vec<WorldEvent> {
        std::mem::take(&mut self.identity_events)
    }
    pub fn was_tag(&self, tag: &str, query_tag: &str) -> bool {
        if self.lineage.history.is_empty() || !self.owned_land.contains_key(tag) {
            return false;
        }
        let current = self.country_instance(tag);
        let mut at = &current;
        for edge in self.lineage.history.iter().rev() {
            if &edge.new_instance == at {
                at = &edge.old_instance;
                if at.tag == query_tag {
                    return true;
                }
            }
        }
        false
    }
    pub fn country_identity(&self, tag: &str) -> Option<&CountryIdentity> {
        self.lineage.countries.get(tag)
    }
    pub fn is_former_colonial_nation(&self, tag: &str) -> bool {
        self.country_identity(tag)
            .is_some_and(|c| c.is_former_colonial_nation)
    }
    pub(in crate::world) fn mark_colonial_independence(&mut self, tag: &str) {
        if self
            .diplomacy
            .subjects
            .get(tag)
            .is_some_and(|s| s.kind == crate::SubjectKind::Colony)
        {
            self.lineage
                .countries
                .entry(tag.into())
                .or_default()
                .is_former_colonial_nation = true;
            self.change_log.country(D::IDENTITY, tag);
        }
    }
    pub(in crate::world) fn set_country_name(
        &mut self,
        tag: &str,
        name: Option<&str>,
    ) -> Result<(), IdentityError> {
        let c = self.country_mut(tag).ok_or(IdentityError::Unknown)?;
        if c.override_name.as_deref() != name {
            c.override_name = name.map(str::to_owned);
            self.change_log
                .country(D::IDENTITY | D::SCRIPT | D::DYNAMIC_COUNTRIES, tag);
        }
        Ok(())
    }
    pub fn override_country_name(&mut self, tag: &str, name: &str) -> Result<(), IdentityError> {
        self.set_country_name(tag, Some(name))
    }
    pub fn restore_country_name(&mut self, tag: &str) -> Result<(), IdentityError> {
        self.set_country_name(tag, None)
    }
    pub fn change_country_color(&mut self, tag: &str, color: [u8; 3]) -> Result<(), IdentityError> {
        self.set_country_color(tag, Some(color))
    }
    pub(in crate::world) fn set_country_color(
        &mut self,
        tag: &str,
        color: Option<[u8; 3]>,
    ) -> Result<(), IdentityError> {
        let c = self.country_mut(tag).ok_or(IdentityError::Unknown)?;
        if c.override_color != color {
            c.override_color = color;
            self.change_log.country(
                D::IDENTITY | D::SCRIPT | D::DYNAMIC_COUNTRIES | D::MAP_CONTROL,
                tag,
            );
            self.change_log
                .map_control_provinces
                .extend(self.owned_land.get(tag).into_iter().flatten());
            self.change_log
                .map_control_provinces
                .extend(self.extra_territory.get(tag).into_iter().flatten());
            self.control_changed = true;
        }
        Ok(())
    }
    pub fn province_name_override(&self, id: u32) -> Option<&str> {
        self.lineage.province_names.get(&id).map(String::as_str)
    }
    pub fn change_province_name(&mut self, id: u32, name: &str) -> Result<(), IdentityError> {
        let p = self.provinces.get(&id).ok_or(IdentityError::Province)?;
        self.lineage.province_names.insert(id, name.into());
        self.change_log
            .province(D::IDENTITY, id, p.owner.as_deref());
        Ok(())
    }
    pub fn rename_capital(&mut self, tag: &str, name: &str) -> Result<(), IdentityError> {
        let id = self
            .country(tag)
            .and_then(|c| c.capital)
            .ok_or(IdentityError::Province)?;
        let p = self
            .provinces
            .get_mut(&id)
            .filter(|p| p.owner.as_deref() == Some(tag))
            .ok_or(IdentityError::Province)?;
        p.city_name = Some(name.into());
        self.change_log.province(D::IDENTITY, id, Some(tag));
        Ok(())
    }
    pub fn set_government_rank(&mut self, tag: &str, rank: u8) -> Result<(), IdentityError> {
        if !self.is_playable_country(tag) {
            return Err(IdentityError::Inactive);
        }
        if !(1..=3).contains(&rank) {
            return Err(IdentityError::Rank);
        }
        self.country_mut(tag)
            .and_then(|c| c.government.as_mut())
            .ok_or(IdentityError::Rank)?
            .base_rank = rank;
        self.modifier_keys.sources.take();
        self.change_log.country(
            D::GOVERNMENT
                | D::GOVERNMENT_MECHANICS
                | D::SCRIPT
                | D::MODIFIERS
                | D::DIPLOMACY
                | D::PROVINCE_ECO,
            tag,
        );
        Ok(())
    }
}
