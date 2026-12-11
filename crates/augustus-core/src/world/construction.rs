// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    BuildingDefinition, Construction, ConstructionError, ConstructionQuote, ConstructionRefund,
    ConstructionRules, GameDate, ModifierAccumulator, ModifierBreakdown, ModifierEntry,
    ModifierScope, ModifierSource, ModifierValue, Money, Province, ProvinceKind,
};

use crate::events::{EventKind, EventSink, emit};

use super::World;

impl World {
    pub fn with_construction_rules(mut self, rules: ConstructionRules) -> Self {
        self.construction_rules = rules;
        self
    }

    /// 按槽位顺序返回解锁所需的总发展度；自带槽的门槛为 0。
    pub fn province_building_slot_requirements(&self, id: u32) -> Vec<i64> {
        let Some(province) = self.province(id).filter(|p| p.kind == ProvinceKind::Land) else {
            return Vec::new();
        };
        let rules = &self.construction_rules;
        let base = self.base_building_slots(id, province);
        (1..=rules.slot_limit)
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

    fn base_building_slots(&self, id: u32, province: &Province) -> Money {
        let rules = &self.construction_rules;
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
        let city = if province.owner.is_some() {
            rules.city_slots
        } else {
            Money::ZERO
        };
        city + terrain + climate + buildings
    }

    fn building_slot_capacity(&self, id: u32, province: &Province) -> usize {
        let rules = &self.construction_rules;
        let development = Money::from(province.development.total().unwrap_or_default());
        let slots =
            self.base_building_slots(id, province) + development * rules.slots_per_development;
        u32::try_from(
            slots
                .floor()
                .clamp(Money::ZERO, Money::from(rules.slot_limit)),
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
        self.country_modifier_breakdown(tag, crate::ModifierKey::GlobalTaxModifier)
            .expect("registered country")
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
                .sum::<Money>()
                + Money::new(self.intolerance_tax(id) + self.culture_tax(id), 3),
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
            .ok_or(ConstructionError::UnavailableBuilding)?;
        let upgrade = self.construction_rules.upgrades.get(building);
        if !definition.constructible && upgrade.is_none() {
            return Err(ConstructionError::UnavailableBuilding);
        }
        if let Some(&(index, level)) = self
            .construction_rules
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
        if completed.buildings.len() > province.buildings.len()
            && completed.buildings.len() > self.building_slot_capacity(id, &completed)
        {
            return Err(ConstructionError::NoBuildingSlots);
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
        let province = self.provinces.get_mut(&id).expect("core_text");
        province.construction_order_id += 1;
        province.construction = Some(Construction {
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
                self.active_provinces.contains(&id) && province.kind == ProvinceKind::Land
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
        self.construction_rules.building_effects.get(building)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, CommandError, Country, Development, SavedGame, Simulation};

    #[test]
    fn construction_cancel_refunds_paid_cost_at_the_scripted_progress_boundary() {
        let started_on = GameDate::new(1445, 1, 1).unwrap();
        let paid = Money::new(100_001, 3);
        let mut country = Country::new("AAA");
        country.finances.refund(paid);
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some("AAA".into());
        province.controller = province.owner.clone();
        province.development = Development {
            tax: Some(1),
            production: Some(1),
            manpower: Some(1),
        };
        let content = |cost| {
            let mut rules = crate::save::codec_tests::rules();
            rules.recruitment_full_refund_progress = Money::new(1, 1);
            World::new(
                [country.clone(), Country::new("BBB")],
                BTreeMap::from([(1, province.clone())]),
                [1],
                [BuildingDefinition {
                    id: "castle".into(),
                    cost,
                    months: 30,
                    tax_modifier: Money::ZERO,
                    local_production_efficiency: Money::ZERO,
                    land_forcelimit: Money::ZERO,
                    local_regiment_cost: Money::ZERO,
                    regiment_recruit_speed: Money::ZERO,
                    fort_level: 0,
                    replaces: None,
                    constructible: true,
                }],
                rules,
                [],
            )
            .unwrap()
        };
        let mut world = content(paid);
        world
            .start_construction("AAA", 1, "castle", started_on)
            .unwrap();
        let mut same_day = world.clone();
        let saved = SavedGame::capture(&world, &Simulation::new(started_on), "AAA");
        let saved: SavedGame =
            serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        let mut world = saved.restore(&content(Money::from(999))).unwrap().world;
        let project = world.province(1).unwrap().construction.as_ref().unwrap();
        let completes_on = project.completes_on;
        assert_eq!(project.paid_cost, paid);
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::ZERO
        );
        assert_eq!(
            project.progress(started_on.add_days(92)).progress_permille,
            100
        );

        let full = ConstructionRefund {
            permille: 1_000,
            money: paid,
        };
        let half = ConstructionRefund {
            permille: 500,
            money: Money::from(50),
        };
        for (date, expected) in [
            (started_on, full),
            (started_on.add_days(92), full),
            (started_on.add_days(93), half),
            (completes_on.add_days(-1), half),
        ] {
            assert_eq!(
                world.quote_cancel_construction("AAA", 1, "castle", date),
                Ok(expected)
            );
        }
        assert_eq!(
            world.quote_cancel_construction("AAA", 1, "castle", completes_on),
            Err(ConstructionError::NoMatchingConstruction)
        );
        let date = started_on.add_days(93);
        let order_id = world.province(1).unwrap().construction_order_id;
        let cancel = |country: &str, building: &str, order_id, expected_refund| {
            Command::CancelConstruction {
                country: country.into(),
                province: 1,
                building: building.into(),
                order_id,
                expected_refund,
            }
        };
        let old_quote = serde_json::to_vec(&cancel("AAA", "castle", order_id, full)).unwrap();
        let old_quote: Command = serde_json::from_slice(&old_quote).unwrap();
        for (command, error) in [
            (
                cancel("BBB", "castle", order_id, half),
                ConstructionError::NotPlayerConstruction,
            ),
            (
                cancel("AAA", "temple", order_id, half),
                ConstructionError::NoMatchingConstruction,
            ),
            (old_quote.clone(), ConstructionError::RefundChanged),
        ] {
            assert_eq!(
                world.execute(command, date),
                Err(CommandError::Construction(error))
            );
        }
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::ZERO
        );
        assert!(world.province(1).unwrap().construction.is_some());
        world
            .execute(cancel("AAA", "castle", order_id, half), date)
            .unwrap();
        assert!(world.province(1).unwrap().construction.is_none());
        assert_eq!(
            world.execute(cancel("AAA", "castle", order_id, half), date),
            Err(CommandError::Construction(
                ConstructionError::NoMatchingConstruction
            ))
        );
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            half.money
        );
        assert_eq!(
            world.country("BBB").unwrap().finances.treasury(),
            Money::ZERO
        );
        same_day.execute(old_quote.clone(), started_on).unwrap();
        same_day
            .start_construction("AAA", 1, "castle", started_on)
            .unwrap();
        assert_eq!(
            same_day.execute(old_quote, started_on),
            Err(CommandError::Construction(
                ConstructionError::NoMatchingConstruction
            ))
        );
        assert!(same_day.province(1).unwrap().construction.is_some());
    }
}
