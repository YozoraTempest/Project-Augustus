// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    BuildingDefinition, Construction, ConstructionError, ConstructionQuote, ConstructionRefund,
    ConstructionRules, GameDate, ModifierAccumulator, ModifierBreakdown, ModifierEntry,
    ModifierScope, ModifierSource, Money, Province, ProvinceKind,
};

use crate::events::{EventKind, EventSink, emit};

use super::World;

mod great_projects;

impl World {
    pub fn with_construction_rules(mut self, rules: ConstructionRules) -> Self {
        self.initialize_great_projects(&rules);
        self.buildings.rules = rules;
        self
    }

    /// 按槽位顺序返回解锁所需的总发展度；自带槽的门槛为 0。
    pub fn province_building_slot_requirements(&self, id: u32) -> Vec<i64> {
        let Some(province) = self.province(id).filter(|p| p.kind == ProvinceKind::Land) else {
            return Vec::new();
        };
        let rules = &self.buildings.rules;
        let base = self.base_building_slots(id, province);
        (1..=self.building_slot_limit(id))
            .map(|slot| {
                let missing = Money::from(slot) - base;
                if missing <= Money::ZERO {
                    0
                } else if rules.slots_per_development > Money::ZERO {
                    i64::try_from((missing / rules.slots_per_development).ceil())
                        .unwrap_or(i64::MAX)
                } else {
                    0
                }
            })
            .collect()
    }

    pub fn province_building_slot_capacity(&self, id: u32) -> Option<usize> {
        let province = self.province(id).filter(|p| p.kind == ProvinceKind::Land)?;
        Some(self.building_slot_capacity(id, province))
    }

    pub fn province_manufactory_capacity(&self, id: u32) -> Option<usize> {
        let base = self.buildings.rules.city_manufactories?;
        let extra = self
            .province_modifier_breakdown(id, crate::ModifierKey::AllowedNumOfManufactories)?
            .flat_total;
        Some(if self.is_city(id) {
            usize::try_from((base + extra).trunc()).unwrap_or_default()
        } else {
            0
        })
    }

    fn base_building_slots(&self, id: u32, province: &Province) -> Money {
        let rules = &self.buildings.rules;
        let terrain = Money::from(province.terrain_building_slots);
        let climate = if rules.arctic_provinces.contains(&id) {
            rules.arctic_slots
        } else {
            Money::ZERO
        };
        let buildings: Money = province
            .buildings
            .iter()
            .filter_map(|building| rules.building_slots.get(building).copied())
            .sum();
        let city = if self.is_city(id) {
            rules.city_slots
        } else {
            Money::ZERO
        };
        city + terrain
            + climate
            + buildings
            + self
                .province_modifiers(id, province, crate::ModifierKey::AllowedNumOfBuildings)
                .finish()
                .flat_total
    }

    fn building_slot_limit(&self, id: u32) -> u32 {
        let rules = &self.buildings.rules;
        if self.trade_center_level(id) > 0 {
            rules.slot_limit.saturating_sub(rules.trade_center_slots)
        } else {
            rules.slot_limit
        }
    }

    fn building_slot_capacity(&self, id: u32, province: &Province) -> usize {
        let rules = &self.buildings.rules;
        let development = Money::from(province.development.total().unwrap_or_default());
        let slots =
            self.base_building_slots(id, province) + development * rules.slots_per_development;
        u32::try_from(
            slots
                .floor()
                .clamp(Money::ZERO, Money::from(self.building_slot_limit(id))),
        )
        .expect("bounded building slots") as usize
    }

    /// 返回此候选建成时实际被替换的现有建筑。未占用的升级链不算替换。
    pub fn construction_replacement(&self, id: u32, building: &str) -> Option<&str> {
        let province = self.province(id)?;
        let completed = self.province_after_building(id, building)?;
        if !completed.buildings.contains(building) {
            return None;
        }
        province
            .buildings
            .iter()
            .find(|id| !completed.buildings.contains(*id))
            .map(String::as_str)
    }

    /// 返回此候选是否已经被该省更高阶的建筑替代。
    pub fn building_is_obsolete(&self, id: u32, building: &str) -> bool {
        self.province_after_building(id, building)
            .is_some_and(|completed| !completed.buildings.contains(building))
    }

    pub fn building_definitions(&self) -> &BTreeMap<String, BuildingDefinition> {
        &self.buildings
    }

    pub(super) fn collect_building_modifiers(
        &self,
        province: &Province,
        key: crate::ModifierKey,
        into: &mut ModifierAccumulator,
    ) {
        for id in &province.buildings {
            if let Some(&value) = self.buildings[id].modifiers.get(&key) {
                into.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::Building { id: id.clone() },
                    value,
                });
            }
        }
    }
    pub fn province_building_tax_modifier(&self, id: u32) -> Option<Money> {
        Some(
            self.province(id)?
                .buildings
                .iter()
                .map(|id| self.buildings[id].tax_modifier())
                .sum(),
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

    pub fn construction_terms(
        &self,
        id: u32,
        definition: &BuildingDefinition,
        date: GameDate,
    ) -> Option<(Money, GameDate)> {
        let global = self.province_modifier_breakdown(id, crate::ModifierKey::BuildCost)?;
        let local = self.province_modifier_breakdown(id, crate::ModifierKey::LocalBuildCost)?;
        let cost = ModifierBreakdown::rate(
            global.flat_total + local.flat_total,
            global.permille_total + local.permille_total,
        )
        .apply(definition.cost, Money::ZERO)
        .trunc_with_scale(3);
        let end = date.checked_add_months(definition.months)?;
        let days = self
            .province_modifier_breakdown(id, crate::ModifierKey::BuildTime)?
            .apply(Money::from(date.days_until(end)), Money::ZERO)
            .ceil()
            .max(Money::ONE);
        Some((cost, date.checked_add_days(u32::try_from(days).ok()?)?))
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
                self.active_provinces.contains(&id)
                    && province.kind == ProvinceKind::Land
                    && self.is_city(id)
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
            .ok_or(ConstructionError::UnavailableBuilding)?;
        let upgrade = self.buildings.rules.upgrades.get(building);
        if !definition.constructible && upgrade.is_none() {
            return Err(ConstructionError::UnavailableBuilding);
        }
        if let Some(&(index, level)) = self
            .buildings
            .rules
            .technology_requirements
            .get(building)
            .or(upgrade)
            && [country.adm_tech, country.dip_tech, country.mil_tech][index].unwrap_or(0) < level
        {
            return Err(ConstructionError::Technology {
                branch: index,
                level,
            });
        }
        let completed = self
            .province_after_building(id, building)
            .expect("validated building and province");
        if province.buildings.contains(building) || !completed.buildings.contains(building) {
            return Err(ConstructionError::AlreadyBuilt);
        }
        if province.construction.is_some() {
            return Err(ConstructionError::AlreadyConstructing);
        }
        if province.construction_order_id == u32::MAX {
            return Err(ConstructionError::OrderIdsExhausted);
        }
        let factories = &self.buildings.rules.manufactories;
        if let Some(goods) = factories.get(building) {
            if !goods.is_empty()
                && !province
                    .trade_good
                    .as_ref()
                    .is_some_and(|g| goods.contains(g))
            {
                return Err(ConstructionError::UnavailableBuilding);
            }
            if completed
                .buildings
                .iter()
                .filter(|id| factories.contains_key(*id))
                .count()
                > self.province_manufactory_capacity(id).unwrap_or_default()
            {
                return Err(ConstructionError::NoBuildingSlots);
            }
        }
        if completed.buildings.len() > province.buildings.len()
            && completed.buildings.len() > self.building_slot_capacity(id, &completed)
        {
            return Err(ConstructionError::NoBuildingSlots);
        }
        let available = country.finances.treasury();
        let (cost, completes_on) = self
            .construction_terms(id, definition, date)
            .ok_or(ConstructionError::DateOutOfRange)?;
        if available < cost {
            return Err(ConstructionError::InsufficientFunds { cost, available });
        }
        Ok(ConstructionQuote {
            cost,
            completes_on,
            monthly_tax_before: self.province_monthly_tax(id).expect("core_text"),
            monthly_tax_after: self
                .province_monthly_tax_after_building(id, building)
                .expect("core_text"),
        })
    }

    /// 为省份 `id` 的三类工程分配共同的入队顺序。同日下单也保留先后，清空后从一开始。
    pub(super) fn next_site_order(&self, id: u32) -> u64 {
        let building = self.province(id).and_then(|p| p.construction.as_ref());
        building
            .map_or(0, |b| b.site_order)
            .max(
                self.recruitment_queue(id)
                    .last()
                    .map_or(0, |r| r.site_order),
            )
            .max(self.ship_queue(id).last().map_or(0, |s| s.site_order))
            .saturating_add(1)
    }

    pub fn start_construction(
        &mut self,
        country: &str,
        id: u32,
        building: &str,
        date: GameDate,
    ) -> Result<(), ConstructionError> {
        let quote = self.quote_construction(country, id, building, date)?;
        let site_order = self.next_site_order(id);
        self.countries
            .get_mut(country)
            .expect("core_text")
            .finances
            .spend(quote.cost);
        let province = self.provinces.get_mut(&id).expect("core_text");
        province.construction_order_id += 1;
        province.construction = Some(Construction {
            site_order,
            building: building.to_owned(),
            country: country.to_owned(),
            paid_cost: quote.cost,
            started_on: date,
            completes_on: quote.completes_on,
        });
        Ok(())
    }

    /// 返回国家 `country` 在日期 `date` 取消省份 `id` 的指定工程时，应退的比例和金币。
    pub fn quote_cancel_construction(
        &self,
        country: &str,
        id: u32,
        building: &str,
        date: GameDate,
    ) -> Result<ConstructionRefund, ConstructionError> {
        self.country(country)
            .ok_or(ConstructionError::UnknownCountry)?;
        let project = self
            .province(id)
            .filter(|province| {
                self.active_provinces.contains(&id)
                    && province.kind == ProvinceKind::Land
                    && self.is_city(id)
            })
            .and_then(|province| province.construction.as_ref())
            .filter(|project| {
                project.building == building
                    && (project.started_on..project.completes_on).contains(&date)
            })
            .ok_or(ConstructionError::NoMatchingConstruction)?;
        if project.country != country {
            return Err(ConstructionError::NotPlayerConstruction);
        }
        let progress = Money::new(i64::from(project.progress(date).progress_permille), 3);
        // 原版按向下取整的千分比比较 NMilitary.REGAIN_COST_BEFORE_PROGRESS。
        let refund = if progress > self.military_rules.recruitment_full_refund_progress {
            ConstructionRefund {
                permille: 500,
                money: (project.paid_cost / Money::TWO).trunc_with_scale(3),
            }
        } else {
            ConstructionRefund {
                permille: 1_000,
                money: project.paid_cost,
            }
        };
        Ok(refund)
    }

    /// 取消省份 `id` 的指定未完订单；只有日期 `date` 的实际退款和已确认的报价一致时才返还金币。
    pub fn cancel_construction(
        &mut self,
        country: &str,
        id: u32,
        building: &str,
        order_id: u32,
        expected_refund: ConstructionRefund,
        date: GameDate,
    ) -> Result<(), ConstructionError> {
        let refund = self.quote_cancel_construction(country, id, building, date)?;
        let province = self.provinces.get_mut(&id).expect("quoted province");
        if province.construction_order_id != order_id {
            return Err(ConstructionError::NoMatchingConstruction);
        }
        if refund != expected_refund {
            return Err(ConstructionError::RefundChanged);
        }
        province.construction = None;
        self.countries
            .get_mut(country)
            .expect("quoted country")
            .finances
            .refund(refund.money);
        Ok(())
    }

    /// 返回建筑脚本中声明的省份修正，用于建造报价展示。
    pub fn construction_effects(&self, building: &str) -> Option<&BTreeMap<String, Money>> {
        self.buildings.rules.building_effects.get(building)
    }

    /// 已付款的建设不因失去控制而取消或退款，仍按完工日建成。
    pub(crate) fn complete_constructions(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        self.complete_great_projects(date);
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
            let previous_fort = self.province_fort_level(id);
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
            if self.province_fort_level(id) != previous_fort {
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
