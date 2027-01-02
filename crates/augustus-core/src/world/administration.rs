// SPDX-License-Identifier: GPL-3.0-only

#[path = "administration/actions.rs"]
pub(crate) mod actions;
#[path = "administration/capacity.rs"]
pub(crate) mod capacity;
#[path = "administration/maintenance.rs"]
pub(crate) mod maintenance;

use crate::politics::{CoreGrade, CoreTransition};
use crate::{DirtyDomains as D, GameDate, Money, PoliticsError, ProvinceKind, World};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandStatus {
    State,
    Territory,
    Unowned,
    Foreign,
    NonLand,
    UnknownGeography,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AreaQuote {
    pub country: String,
    pub area: String,
    pub state: bool,
    pub date: GameDate,
    pub provinces: Vec<AreaProvinceChange>,
    pub prosperity: Option<Money>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AreaProvinceChange {
    pub id: u32,
    pub revision: u64,
    pub from: Option<CoreGrade>,
    pub to: Option<CoreGrade>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leaves_trade_company: bool,
    pub autonomy_before_milli: u32,
    pub autonomy_after_milli: u32,
}

impl World {
    /// 直属州以国家和地区共同标识，与繁荣功能的开关无关。
    pub fn is_state(&self, tag: &str, area: &str) -> bool {
        if let Some(target) = &self.shadow_target {
            return target.own() == Some(tag)
                && self.script_regions.get(area).is_some_and(|(_, ids)| {
                    ids.iter().any(|id| {
                        self.shadow_administration.state_land.contains_key(id)
                            && self.area_of(*id) == Some(area)
                    })
                });
        }
        self.land_conditions
            .states
            .get(tag)
            .is_some_and(|states| states.contains_key(area))
    }

    /// 开局以本国核心所在地区建州。此后获得新地区不自动建州，首都除外。
    pub fn with_opening_states(mut self) -> Self {
        if self.shadow_target.is_some() {
            return self;
        }
        let states = &mut self.land_conditions.states;
        for (tag, ids) in self.owned_land.iter() {
            for id in ids {
                if matches!(
                    self.provinces[id].core_grade(tag),
                    Some(CoreGrade::Full | CoreGrade::LegacyUnclassified)
                ) && let Some(area) = self.script_geography.get(id).and_then(|g| g.area.as_ref())
                {
                    states
                        .entry(tag.clone())
                        .or_default()
                        .entry(area.clone())
                        .or_default();
                }
            }
        }
        self.ensure_capital_states();
        self.classify_legacy_cores();
        self
    }

    // 历史公司声明已通过资格检查。开局退州时，同一地区的本国正式核心改为领地核心。
    pub(in crate::world) fn remove_inferred_opening_state(&mut self, tag: &str, area: &str) {
        let states = &mut self.land_conditions.states;
        let Some(areas) = states.get_mut(tag) else {
            return;
        };
        if areas.remove(area).is_none() {
            return;
        }
        if areas.is_empty() {
            states.remove(tag);
        }
        for id in &self.owned_land[tag] {
            if self
                .script_geography
                .get(id)
                .and_then(|g| g.area.as_deref())
                == Some(area)
            {
                let province = self.provinces.get_mut(id).unwrap();
                if province.core_grade(tag) == Some(CoreGrade::Full) {
                    province.set_core_grade(tag, Some(CoreGrade::Territorial));
                }
            }
        }
    }

    pub(in crate::world) fn ensure_capital_states(&mut self) {
        for (tag, ids) in self.owned_land.iter() {
            if let Some(id) = self.countries[tag].capital
                && ids.contains(&id)
                && let Some(area) = self.script_geography.get(&id).and_then(|g| g.area.as_ref())
                && !self.is_state(tag, area)
            {
                self.land_conditions
                    .states
                    .entry(tag.clone())
                    .or_default()
                    .insert(area.clone(), Default::default());
            }
        }
    }

    pub(in crate::world) fn reconcile_states(&mut self) {
        if self.shadow_target.is_some() || self.script_geography.is_empty() {
            return;
        }
        self.land_conditions.states.retain(|tag, states| {
            let Some(ids) = self.owned_land.get(tag) else {
                return false;
            };
            states.retain(|area, _| {
                self.script_regions
                    .get(area)
                    .is_some_and(|(_, members)| members.iter().any(|id| ids.contains(id)))
            });
            !states.is_empty()
        });
        self.ensure_capital_states();
    }
}

impl World {
    pub fn land_status(&self, tag: &str, id: u32) -> LandStatus {
        let Some(p) = self.province(id) else {
            return LandStatus::UnknownGeography;
        };
        if p.kind != ProvinceKind::Land {
            return LandStatus::NonLand;
        }
        if !self.active_provinces.contains(&id) {
            return LandStatus::UnknownGeography;
        }
        match p.owner.as_deref() {
            None => return LandStatus::Unowned,
            Some(owner) if owner != tag => return LandStatus::Foreign,
            _ => {}
        }
        self.owned_land_administration(tag, id).0
    }

    // Active land owned by tag. A projected status does not imply a visible state action.
    pub(in crate::world) fn owned_land_administration(
        &self,
        tag: &str,
        id: u32,
    ) -> (LandStatus, Option<bool>) {
        let Some(area) = self.area_of(id) else {
            return (LandStatus::UnknownGeography, Some(false));
        };
        if self.shadow_target.is_some() {
            let status = if self.shadow_administration.state_land.contains_key(&id) {
                LandStatus::State
            } else {
                LandStatus::Territory
            };
            return (status, None);
        }
        match self
            .land_conditions
            .states
            .get(tag)
            .and_then(|states| states.get(area))
        {
            Some(state) => (LandStatus::State, Some(state.pasha)),
            None => (LandStatus::Territory, Some(false)),
        }
    }

    pub fn area_of(&self, id: u32) -> Option<&str> {
        self.script_geography
            .get(&id)?
            .area
            .as_deref()
            .filter(|a| !a.is_empty())
    }

    pub(in crate::world) fn has_administrative_areas(&self) -> bool {
        self.active_land().any(|id| self.area_of(id).is_some())
    }

    pub fn owned_state_provinces<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = u32> + 'a {
        self.owned_land_provinces(tag)
            .filter(move |&id| self.land_status(tag, id) == LandStatus::State)
    }

    pub fn core_grade(&self, tag: &str, id: u32) -> Option<CoreGrade> {
        if self.shadow_target.is_some() {
            return self.projected_core_grade(tag, id);
        }
        self.province(id)?.core_grade(tag)
    }

    pub(in crate::world) fn owner_core_target(&self, tag: &str, id: u32) -> CoreGrade {
        match self.land_status(tag, id) {
            LandStatus::State => CoreGrade::Full,
            LandStatus::Territory => CoreGrade::Territorial,
            _ => CoreGrade::LegacyUnclassified,
        }
    }

    // 只在州键就绪后调用。外主、缺失地理以及显式等级均保留。
    pub(super) fn classify_legacy_cores(&mut self) {
        for (tag, ids) in self.owned_land.iter() {
            for id in ids {
                let target = self.owner_core_target(tag, *id);
                let p = self.provinces.get_mut(id).unwrap();
                if p.core_grade(tag) == Some(CoreGrade::LegacyUnclassified) {
                    p.set_core_grade(tag, Some(target));
                }
                // World::new 先于地图和存档州键恢复，此时索引只能标记未分级的旧工程。
                if let Some(project) = &mut p.coring
                    && project
                        .transition
                        .is_none_or(|t| t == CoreTransition::legacy(CoreGrade::LegacyUnclassified))
                {
                    project.transition = Some(CoreTransition::legacy(target));
                }
            }
        }
    }

    pub fn quote_area_status(
        &self,
        tag: &str,
        area: &str,
        state: bool,
        date: GameDate,
    ) -> Result<AreaQuote, PoliticsError> {
        self.prepare_area_status(tag, area, state, date)
            .map(|(quote, _)| quote)
    }

    fn prepare_area_status(
        &self,
        tag: &str,
        area: &str,
        state: bool,
        date: GameDate,
    ) -> Result<(AreaQuote, Option<Self>), PoliticsError> {
        let country = self.country(tag).ok_or(PoliticsError::UnknownCountry)?;
        if self.script_geography.is_empty() || area.is_empty() {
            return Err(PoliticsError::UnknownArea);
        }
        if self.is_state(tag, area) == state {
            return Err(PoliticsError::InvalidAreaChange);
        }
        if !state && country.capital.and_then(|id| self.area_of(id)) == Some(area) {
            return Err(PoliticsError::CapitalState);
        }
        let mut provinces = Vec::new();
        for id in self
            .owned_land_provinces(tag)
            .filter(|&id| self.area_of(id) == Some(area))
        {
            let p = &self.provinces[&id];
            if p.coring.is_some() {
                return Err(PoliticsError::PendingCore);
            }
            let from = p.core_grade(tag);
            let to = if !state && from == Some(CoreGrade::Full) {
                Some(CoreGrade::Territorial)
            } else {
                from
            };
            provinces.push(AreaProvinceChange {
                id,
                revision: p.administration_revision,
                leaves_trade_company: state && self.is_in_trade_company(id),
                from,
                to,
                autonomy_before_milli: self.province_effective_autonomy_milli(id).unwrap(),
                autonomy_after_milli: p.local_autonomy_milli,
            });
        }
        if provinces.is_empty() {
            return Err(PoliticsError::InvalidAreaChange);
        }
        // Forced exits also remove investments and run hooks. Project all affected
        // provinces on the same staged world that the command can commit.
        let mut staged = None;
        for row in provinces.iter().filter(|p| p.leaves_trade_company) {
            staged
                .get_or_insert_with(|| self.clone())
                .force_company_exit(tag, row.id, date)
                .map_err(|_| PoliticsError::InvalidAreaChange)?;
        }
        let next = staged.as_ref().unwrap_or(self);
        let status = if state {
            LandStatus::State
        } else {
            LandStatus::Territory
        };
        for row in &mut provinces {
            row.autonomy_after_milli = next.provinces[&row.id]
                .local_autonomy_milli
                .max(next.projected_floor(row.id, status, row.to));
        }
        Ok((
            AreaQuote {
                country: tag.into(),
                area: area.into(),
                state,
                date,
                provinces,
                prosperity: self.state_prosperity(tag, area),
            },
            staged,
        ))
    }

    pub(crate) fn set_area_status(
        &mut self,
        tag: &str,
        expected: AreaQuote,
        date: GameDate,
    ) -> Result<(), PoliticsError> {
        let (quote, staged) =
            self.prepare_area_status(tag, &expected.area, expected.state, date)?;
        if quote != expected {
            return Err(PoliticsError::StaleAdministrationQuote);
        }
        let stocks = self.stocks_before_local_changes(expected.provinces.iter().map(|p| p.id));
        if let Some(next) = staged {
            *self = next;
        }
        let states = &mut self.land_conditions.states;
        if expected.state {
            states
                .entry(tag.into())
                .or_default()
                .insert(expected.area, Default::default());
        } else if let Some(areas) = states.get_mut(tag) {
            areas.remove(&expected.area);
            if areas.is_empty() {
                states.remove(tag);
            }
        }
        for row in expected.provinces {
            let id = row.id;
            let p = self.provinces.get_mut(&id).unwrap();
            if row.from != row.to {
                p.set_core_grade(tag, row.to);
            }
            p.administration_revision += 1;
            self.change_log.province(
                D::PROVINCE_ECO
                    | D::MANPOWER
                    | D::TREASURY
                    | D::MODIFIERS
                    | D::TRADE
                    | D::SCRIPT
                    | D::CELESTIAL,
                id,
                Some(tag),
            );
        }
        self.settle_port_stocks(stocks);
        self.recall_excess_merchants(std::collections::BTreeSet::from([tag.to_owned()]));
        Ok(())
    }
}

impl World {
    fn ensure_owned_capital(&mut self, tag: &str) -> Option<u32> {
        let still_owned = self
            .countries
            .get(tag)
            .and_then(|country| country.capital)
            .is_some_and(|id| {
                self.provinces
                    .get(&id)
                    .and_then(|province| province.owner.as_deref())
                    == Some(tag)
            });
        if still_owned {
            return None;
        }
        let replacement = self.owned_land_provinces(tag).next();
        self.countries.get_mut(tag).unwrap().capital = replacement;
        replacement
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::world) enum LandChangeReason {
    Peace,
    Script(u32),
    Annexation,
    DiplomaticAnnexation,
    Colony(u32),
    ColonialNation,
}

pub(in crate::world) struct LandChangeSet {
    reason: LandChangeReason,
    owners: std::collections::BTreeMap<u32, (Option<String>, Option<String>)>,
}

impl LandChangeSet {
    pub(in crate::world) fn port_owners<'a>(
        &'a self,
        world: &'a World,
    ) -> impl Iterator<Item = &'a str> {
        self.owners
            .iter()
            .filter(|(id, (old, new))| old != new && world.port_sea(**id).is_some())
            .flat_map(|(_, (old, new))| old.iter().chain(new))
            .map(String::as_str)
    }
}

impl World {
    // 旧索引在整个外层事务完成之前不变，包括外交吞并和整批殖民领接管。
    pub(in crate::world) fn land_changes(&self, reason: LandChangeReason) -> LandChangeSet {
        let mut changes = LandChangeSet {
            reason,
            owners: Default::default(),
        };
        if self.shadow_target.is_some()
            || (self.owned_land.is_empty() && reason == LandChangeReason::DiplomaticAnnexation)
        {
            return changes;
        }
        for (old, ids) in self.owned_land.iter() {
            for &id in ids {
                let new = &self.provinces[&id].owner;
                if new.as_ref() != Some(old) {
                    changes.owners.insert(id, (Some(old.clone()), new.clone()));
                }
            }
        }
        // 新殖民地、弃置及城市化可在没有前业主或没有易主时发生。
        if let LandChangeReason::Colony(id) | LandChangeReason::Script(id) = reason {
            let new = self.provinces[&id].owner.clone();
            let old = new
                .as_ref()
                .filter(|t| self.owned_land.get(*t).is_some_and(|ids| ids.contains(&id)))
                .cloned();
            changes.owners.entry(id).or_insert((old, new));
        }
        changes
    }

    pub(in crate::world) fn apply_land_changes(&mut self, changes: LandChangeSet) {
        if self.shadow_target.is_some() {
            return;
        }
        // 同一条约或脚本还可能再次转让领土，等整笔操作成功后再核对间谍任务。
        self.spy_targets_need_review |= changes.owners.values().any(|(old, _)| {
            old.as_ref()
                .is_some_and(|tag| !self.owned_land.contains_key(tag))
        });
        if self.companies.settling {
            return;
        }
        let tags: std::collections::BTreeSet<_> = changes
            .owners
            .values()
            .flat_map(|(old, new)| old.iter().chain(new))
            .collect();
        let former_owners: std::collections::BTreeSet<_> = changes
            .owners
            .values()
            .filter_map(|(old, _)| old.as_deref())
            .collect();
        for tag in &tags {
            self.reconcile_league_land(tag);
        }
        for tag in former_owners {
            self.retire_landless_country(tag);
        }
        if !tags.is_empty()
            && let Some(date) = self.modifier_date
        {
            self.refresh_great_power_tags(tags.iter().copied().cloned().collect(), date, true);
        }
        for tag in &tags {
            self.index_company_country(tag);
            // 外交吞并后，第三国外交官仍从属国旧都返程。失地州由下方按实际领土清除。
            if changes.reason == LandChangeReason::DiplomaticAnnexation
                && !self.owned_land.contains_key(*tag)
            {
                continue;
            }
            if let Some(id) = self.ensure_owned_capital(tag) {
                self.sync_province_fort(id);
                self.reset_capital_autonomy(tag);
            } else if changes.reason == LandChangeReason::ColonialNation {
                self.reset_capital_autonomy(tag);
            }
        }
        self.reconcile_states();
        self.cancel_split_projects();
        for tag in tags {
            if let Some(&port) = self.trade_sites.independent_trade_ports.get(tag)
                && self.countries[tag].capital == Some(port)
            {
                self.trade_sites.independent_trade_ports.remove(tag);
            }
            self.reconcile_home_merchant(tag);
        }
        for (id, (old, new)) in changes.owners {
            if old != new
                && let Some(previous) = old.as_deref()
            {
                if self.provinces[&id].conversion.is_some() {
                    self.clear_conversion(id, previous);
                }
                self.lose_trade_site(previous, id);
                self.clear_pasha_removal_on_transfer(id);
            }
            let target = new.as_deref().map(|tag| self.owner_core_target(tag, id));
            let p = self.provinces.get_mut(&id).unwrap();
            p.administration_revision += 1;
            if new.is_none() {
                self.infrastructure_payments.remove(&id);
                p.infrastructure = None;
            }
            if old != new {
                p.coring = None;
            }
            if let (Some(tag), Some(target)) = (new, target) {
                match p.core_grade(&tag) {
                    Some(CoreGrade::LegacyUnclassified) => p.set_core_grade(&tag, Some(target)),
                    Some(CoreGrade::Full) if target == CoreGrade::Territorial => {
                        p.set_core_grade(&tag, Some(target))
                    }
                    _ => {}
                }
            }
        }
        self.clean_company_land();
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/administration.rs"]
mod tests;
