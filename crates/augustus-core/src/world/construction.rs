// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    BuildingDefinition, Construction, ConstructionError, ConstructionQuote, GameDate,
    ModifierAccumulator, ModifierBreakdown, ModifierEntry, ModifierScope, ModifierSource,
    ModifierValue, Money, Province, ProvinceKind,
};

use crate::events::{EventKind, EventSink, emit};

use super::World;

impl World {
    pub fn building_definitions(&self) -> &BTreeMap<String, BuildingDefinition> {
        &self.buildings
    }

    pub(super) fn collect_building_tax_modifiers(
        &self,
        province: &Province,
        modifiers: &mut ModifierAccumulator,
    ) {
        for id in &province.buildings {
            let tax_modifier = self.buildings[id].tax_modifier;
            if tax_modifier != Money::ZERO {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::Building { id: id.clone() },
                    // A flat addition to the tax rate retains the content's decimal precision.
                    value: ModifierValue::Flat(tax_modifier),
                });
            }
        }
    }

    pub fn province_building_tax_modifier(&self, id: u32) -> Option<Money> {
        Some(
            self.province(id)?
                .buildings
                .iter()
                .map(|id| self.buildings[id].tax_modifier)
                .sum(),
        )
    }

    pub fn province_annual_tax(&self, id: u32) -> Option<Money> {
        let country_rate = self.province_tax_modifier(id);
        self.modified_annual_tax(id, self.province(id)?, &country_rate)
    }

    pub fn province_monthly_tax_after_building(&self, id: u32, building: &str) -> Option<Money> {
        let completed = self.province_after_building(id, building)?;
        Some(
            self.modified_annual_tax(id, &completed, &self.province_tax_modifier(id))?
                / Money::from(12),
        )
    }

    pub(super) fn province_after_building(&self, id: u32, building: &str) -> Option<Province> {
        let mut completed = self.province(id)?.clone();
        completed
            .buildings
            .insert(self.buildings.get(building)?.id.clone());
        remove_obsolete(&mut completed, &self.buildings);
        Some(completed)
    }

    fn province_tax_modifier(&self, id: u32) -> ModifierBreakdown {
        self.province(id)
            .and_then(|_| self.province_tax_country(id))
            .map_or_else(ModifierBreakdown::default, |tag| {
                self.country_tax_modifier(tag)
            })
    }

    pub(super) fn country_tax_modifier(&self, tag: &str) -> ModifierBreakdown {
        ModifierBreakdown::rate(Money::ZERO, self.stability_tax_permille(tag))
    }

    pub(super) fn modified_annual_tax(
        &self,
        id: u32,
        province: &Province,
        country_rate: &ModifierBreakdown,
    ) -> Option<Money> {
        let base = province.annual_tax()?;
        let local_rate = ModifierBreakdown::rate(
            province
                .buildings
                .iter()
                .map(|id| self.buildings[id].tax_modifier)
                .sum(),
            0,
        );
        // Local bonuses add to the national rate. Autonomy independently reduces output.
        let rate = local_rate.apply(country_rate.apply(Money::ONE, Money::ZERO), Money::ZERO);
        Some(base * rate * self.autonomy_modifier(id).apply(Money::ONE, Money::ZERO))
    }

    /// 预览和实际建造共用条件；界面禁用按钮不能替代核心层对命令的检查。
    pub fn quote_construction(
        &self,
        country: &str,
        id: u32,
        building: &str,
        date: GameDate,
    ) -> Result<ConstructionQuote, ConstructionError> {
        let country = self
            .country(country)
            .ok_or(ConstructionError::UnknownCountry)?;
        let province = self
            .province(id)
            .filter(|province| {
                self.active_provinces.contains(&id) && province.kind == ProvinceKind::Land
            })
            .ok_or(ConstructionError::InvalidProvince)?;
        if province.owner.as_deref() != Some(country.tag())
            || province.controller.as_deref() != Some(country.tag())
        {
            return Err(ConstructionError::NotOwnedAndControlled);
        }
        let definition = self
            .buildings
            .get(building)
            .filter(|definition| definition.constructible)
            .ok_or(ConstructionError::UnavailableBuilding)?;
        let completed = self
            .province_after_building(id, building)
            .expect("validated building and province");
        if province.buildings.contains(building) || !completed.buildings.contains(building) {
            return Err(ConstructionError::AlreadyBuilt);
        }
        if province.construction.is_some() {
            return Err(ConstructionError::AlreadyConstructing);
        }
        let available = country.finances.treasury();
        if available < definition.cost {
            return Err(ConstructionError::InsufficientFunds {
                cost: definition.cost,
                available,
            });
        }
        Ok(ConstructionQuote {
            cost: definition.cost,
            completes_on: date
                .checked_add_months(definition.months)
                .ok_or(ConstructionError::DateOutOfRange)?,
            monthly_tax_before: self.province_monthly_tax(id).expect("core_text"),
            monthly_tax_after: self
                .province_monthly_tax_after_building(id, building)
                .expect("core_text"),
        })
    }

    pub fn start_construction(
        &mut self,
        country: &str,
        id: u32,
        building: &str,
        date: GameDate,
    ) -> Result<(), ConstructionError> {
        let quote = self.quote_construction(country, id, building, date)?;
        self.countries
            .get_mut(country)
            .expect("core_text")
            .finances
            .spend(quote.cost);
        self.provinces.get_mut(&id).expect("core_text").construction = Some(Construction {
            building: building.to_owned(),
            country: country.to_owned(),
            started_on: date,
            completes_on: quote.completes_on,
        });
        Ok(())
    }

    /// 已付款的建设不因失去控制而取消或退款，仍按完工日建成。
    pub(crate) fn complete_constructions(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let completed: Vec<_> = self
            .active_provinces
            .iter()
            .copied()
            .filter(|id| {
                self.provinces[id]
                    .construction
                    .as_ref()
                    .is_some_and(|project| project.completes_on <= date)
            })
            .collect();
        for id in completed {
            let previous_fort = self.fort_sources_at(id);
            let province = self.provinces.get_mut(&id).expect("core_text");
            let project = province.construction.take().expect("core_text");
            emit(sink.as_deref_mut(), date, || EventKind::BuildingCompleted {
                country: project.country,
                province: id,
                building: project.building.clone(),
            });
            province.buildings.insert(project.building);
            remove_obsolete(province, &self.buildings);
            self.change_log.province(
                D::CONSTRUCTION | D::PROVINCE_ECO | D::TREASURY | D::MANPOWER | D::MODIFIERS,
                id,
                province.owner.as_deref(),
            );
            if self.fort_sources_at(id) != previous_fort {
                self.sync_province_fort(id);
            }
        }
    }
}

pub(super) fn remove_obsolete(
    province: &mut Province,
    definitions: &BTreeMap<String, BuildingDefinition>,
) {
    let mut obsolete = BTreeSet::new();
    for building in &province.buildings {
        let mut next = definitions
            .get(building)
            .and_then(|definition| definition.replaces.as_ref());
        while let Some(id) = next {
            if !obsolete.insert(id.clone()) {
                break;
            }
            next = definitions
                .get(id)
                .and_then(|definition| definition.replaces.as_ref());
        }
    }
    province.buildings.retain(|id| !obsolete.contains(id));
}
