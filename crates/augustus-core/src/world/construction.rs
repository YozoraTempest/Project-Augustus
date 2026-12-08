// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    BuildingDefinition, Construction, ConstructionError, ConstructionQuote, GameDate,
    ModifierAccumulator, ModifierBreakdown, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, Money, Province, ProvinceKind,
};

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

    fn building_tax_breakdown(&self, province: &Province) -> ModifierBreakdown {
        let mut modifiers = ModifierAccumulator::new(ModifierKey::LocalTaxModifier);
        self.collect_building_tax_modifiers(province, &mut modifiers);
        modifiers.finish()
    }

    pub fn province_building_tax_modifier(&self, id: u32) -> Option<Money> {
        Some(self.building_tax_breakdown(self.province(id)?).flat_total)
    }

    pub fn province_annual_tax(&self, id: u32) -> Option<Money> {
        self.modified_annual_tax(id, self.province(id)?)
    }

    pub fn province_monthly_tax_after_building(&self, id: u32, building: &str) -> Option<Money> {
        let province = self.province(id)?;
        let definition = self.buildings.get(building)?;
        let mut completed = province.clone();
        completed.buildings.insert(definition.id.clone());
        remove_obsolete(&mut completed, &self.buildings);
        Some(self.modified_annual_tax(id, &completed)? / Money::from(12))
    }

    fn modified_annual_tax(&self, id: u32, province: &Province) -> Option<Money> {
        let base = province.annual_tax()?;
        let local_tax = self.building_tax_breakdown(province);
        let global_tax = self
            .province_tax_country(id)
            .and_then(|tag| self.country_modifier_breakdown(tag, ModifierKey::GlobalTaxModifier))
            .unwrap_or_default();
        let autonomy = self.province_modifier_breakdown(id, ModifierKey::LocalAutonomyEffect)?;
        let tax_rate = Money::ONE + local_tax.flat_total + Money::new(global_tax.permille_total, 3);
        Some(base * tax_rate * autonomy.apply(Money::ONE, Money::ZERO))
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
        let mut completed = province.clone();
        completed.buildings.insert(building.to_owned());
        remove_obsolete(&mut completed, &self.buildings);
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
    pub(crate) fn complete_constructions(&mut self, date: GameDate) {
        for id in &self.active_provinces {
            let province = self.provinces.get_mut(id).expect("core_text");
            if province
                .construction
                .as_ref()
                .is_some_and(|project| project.completes_on <= date)
            {
                let project = province.construction.take().expect("core_text");
                province.buildings.insert(project.building);
                remove_obsolete(province, &self.buildings);
            }
        }
        self.ensure_garrisons();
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
