// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::BTreeSet;

use crate::{
    AutonomyAction, Coring, Country, GameDate, MAX_AUTONOMY_MILLI, MAX_STABILITY,
    ModifierAccumulator, ModifierBreakdown, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, MonarchPowerKind, Money, NON_CORE_AUTONOMY_MILLI, PoliticsError,
    PoliticsRules, Province, ProvinceKind, RefundPolicy, TimedTask,
};

use crate::events::{EventKind, EventSink, emit};

use super::World;

impl World {
    pub fn politics_rules(&self) -> &PoliticsRules {
        &self.politics_rules
    }

    /// 返回国家 `tag` 每月行政、外交、军事点数的净收入，外交包含超出关系槽的扣减。
    /// 收入不计点数池的上下限；国家不存在时返回 `None`。
    pub fn monthly_monarch_power(&self, tag: &str) -> Option<[i64; 3]> {
        let [adm, dip, mil] = monthly_power_income(self.country(tag)?, &self.politics_rules);
        Some([
            i64::from(adm),
            i64::from(dip) - i64::from(self.diplomacy.relation_slot_penalty(tag)),
            i64::from(mil),
        ])
    }

    pub(crate) fn settle_monthly_politics(&mut self) {
        use MonarchPowerKind::{Adm, Dip, Mil};

        let rules = &self.politics_rules;
        let relation_penalties = self.diplomacy.monthly_relation_slot_penalties();
        for (tag, country) in &mut self.countries {
            let prior = country.monarch_power.clone();
            let [adm, dip, mil] = monthly_power_income(country, rules);
            for (kind, income) in [(Adm, adm), (Dip, dip), (Mil, mil)] {
                country.monarch_power.gain(kind, income);
            }
            let penalty = relation_penalties.get(tag.as_str()).copied().unwrap_or(0);
            country.monarch_power.dip = country.monarch_power.dip.saturating_sub(penalty);
            if country.monarch_power != prior {
                self.change_log.country(D::MONARCH_PWR, tag);
            }
        }
        let at_war: BTreeSet<_> = self
            .countries
            .keys()
            .filter(|tag| self.wars_of(tag).next().is_some())
            .collect();
        for id in &self.active_provinces {
            let province = self
                .provinces
                .get_mut(id)
                .expect("active province is defined");
            let Some(owner) = &province.owner else {
                continue;
            };
            let before = province.local_autonomy_milli;
            if self.countries[owner].capital == Some(*id) {
                province.local_autonomy_milli = 0;
            } else if !at_war.contains(owner) {
                let floor = autonomy_floor(province);
                if province.local_autonomy_milli > floor {
                    province.local_autonomy_milli = province
                        .local_autonomy_milli
                        .saturating_sub(rules.autonomy_peace_decay_milli)
                        .max(floor);
                }
            }
            if before != province.local_autonomy_milli {
                self.change_log.province(
                    D::PROVINCE_ECO | D::TREASURY | D::MANPOWER | D::MODIFIERS,
                    *id,
                    Some(owner),
                );
            }
        }
    }

    pub(super) fn reindex_owned_land(&mut self) {
        self.owned_land.clear();
        self.non_core_development.clear();
        for &id in &self.active_provinces {
            let province = &self.provinces[&id];
            if province.kind == ProvinceKind::Land
                && let Some(owner) = &province.owner
            {
                self.owned_land.entry(owner.clone()).or_default().insert(id);
                if !province.cores.contains(owner) {
                    *self.non_core_development.entry(owner.clone()).or_default() += province
                        .development
                        .total()
                        .expect("active owned land has development");
                }
            }
        }
    }

    pub fn diplomatic_relation_penalty_breakdown(&self, tag: &str) -> Option<ModifierBreakdown> {
        self.country(tag)?;
        let penalty = self.diplomacy.relation_slot_penalty(tag);
        let flat_total = -Money::from(penalty);
        let entries = if penalty == 0 {
            Vec::new()
        } else {
            vec![ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::BaseRule,
                value: ModifierValue::Flat(flat_total),
            }]
        };
        Some(ModifierBreakdown {
            flat_total,
            entries,
            ..ModifierBreakdown::default()
        })
    }

    pub fn country_overextension_permille(&self, tag: &str) -> Option<u32> {
        self.country(tag)?;
        let total = self.non_core_development.get(tag).copied().unwrap_or(0);
        Some(
            u32::try_from(total.saturating_mul(u64::from(
                self.politics_rules.overextension_per_dev_permille,
            )))
            .unwrap_or(u32::MAX),
        )
    }

    pub fn quote_stability(&self, tag: &str) -> Result<u32, PoliticsError> {
        let country = self.country(tag).ok_or(PoliticsError::UnknownCountry)?;
        if country.stability >= MAX_STABILITY {
            return Err(PoliticsError::AlreadyMaxStability);
        }
        let base = u64::from(self.politics_rules.base_stability_cost);
        let overextension = u64::from(
            self.country_overextension_permille(tag)
                .expect("known country"),
        );
        let positive_stability = u64::from(country.stability.max(0) as u8);
        // Both surcharges are additive percentages of the base cost.
        let disunity = 1_000 - u64::from(self.religious_unity_permille(tag).unwrap_or(1_000));
        let numerator = 2_000
            + positive_stability * 1_000
            + overextension
            + 2 * disunity * u64::from(self.religion_rules.disunity_stability_permille) / 1_000;
        let cost = u128::from(base) * u128::from(numerator) / 2_000;
        Ok(u32::try_from(cost).unwrap_or(u32::MAX))
    }

    pub fn boost_stability(&mut self, tag: &str) -> Result<(), PoliticsError> {
        let cost = self.quote_stability(tag)?;
        let country = self.countries.get_mut(tag).expect("known country");
        country.monarch_power.spend(MonarchPowerKind::Adm, cost)?;
        country.stability += 1;
        Ok(())
    }

    pub fn quote_coring(
        &self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Coring, PoliticsError> {
        let province = self.owned_controlled_land(tag, id)?;
        if province.cores.contains(tag) {
            return Err(PoliticsError::AlreadyCore);
        }
        if province.coring.is_some() {
            return Err(PoliticsError::AlreadyCoring);
        }
        if self.coring_blocked_by_war(tag, province) {
            return Err(PoliticsError::CoringBlockedByWar);
        }
        let task = date
            .checked_add_months(self.politics_rules.core_months)
            .and_then(|end| TimedTask::new(date, end))
            .ok_or(PoliticsError::DateOutOfRange)?;
        let dev = province
            .development
            .total()
            .expect("active owned province has development");
        let base = Money::from(dev) * Money::from(self.politics_rules.core_adm_per_dev);
        let modifiers = self
            .province_modifier_breakdown(id, ModifierKey::CoreCreationCost)
            .expect("known province");
        let cost = modifiers
            .apply(base, Money::ZERO)
            .floor()
            .clamp(Money::ZERO, Money::from(u32::MAX));
        Ok(Coring {
            country: tag.to_owned(),
            task,
            paid_adm: u32::try_from(cost).expect("bounded whole ADM cost"),
        })
    }

    pub fn start_coring(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), PoliticsError> {
        let project = self.quote_coring(tag, id, date)?;
        self.countries
            .get_mut(tag)
            .expect("known country")
            .monarch_power
            .spend(MonarchPowerKind::Adm, project.paid_adm)?;
        self.provinces.get_mut(&id).expect("known province").coring = Some(project);
        Ok(())
    }

    pub fn cancel_coring(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<u32, PoliticsError> {
        let province = self.owned_controlled_land(tag, id)?;
        let project = province.coring.as_ref().ok_or(PoliticsError::NotCoring)?;
        let refund = project.task.refund_points(
            project.paid_adm,
            date,
            RefundPolicy::FullBeforeElseHalf {
                threshold_permille: self.politics_rules.core_cancel_full_refund_permille,
            },
        );
        let pool = &mut self
            .countries
            .get_mut(tag)
            .expect("known country")
            .monarch_power;
        let before = pool.adm;
        pool.gain(MonarchPowerKind::Adm, refund);
        self.provinces.get_mut(&id).expect("known province").coring = None;
        Ok(pool.adm - before)
    }

    pub(crate) fn set_province_core(&mut self, id: u32, tag: &str, has_core: bool) {
        let province = self.provinces.get_mut(&id).unwrap();
        let had_project = province.coring.is_some();
        let changed = if has_core {
            if province
                .coring
                .as_ref()
                .is_some_and(|project| project.country == tag)
            {
                province.coring = None;
            }
            province.cores.insert(tag.to_owned())
        } else {
            province.cores.remove(tag)
        };
        let owner_core_changed = changed && province.owner.as_deref() == Some(tag);
        if changed || had_project != province.coring.is_some() {
            let mut domains = D::PROVINCE_ECO | D::MODIFIERS;
            if owner_core_changed {
                domains.insert(D::MANPOWER | D::TREASURY);
            }
            self.change_log
                .province(domains, id, province.owner.as_deref());
            if province.owner.as_deref() != Some(tag) {
                self.change_log.country(domains, tag);
            }
        }
        if owner_core_changed {
            self.reindex_owned_land();
        }
    }

    pub(crate) fn complete_corings(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        let completed: Vec<_> = self
            .active_provinces
            .iter()
            .copied()
            .filter(|id| {
                let province = &self.provinces[id];
                province.coring.as_ref().is_some_and(|project| {
                    project.task.is_complete(date)
                        && province.controller.as_deref() == Some(&project.country)
                        && !self.coring_blocked_by_war(&project.country, province)
                })
            })
            .collect();
        for id in completed {
            let province = self.provinces.get_mut(&id).expect("known province");
            let project = province.coring.take().expect("completed project");
            let development = province
                .development
                .total()
                .expect("owned land has development");
            *self
                .non_core_development
                .entry(project.country.clone())
                .or_default() -= development;
            emit(sink.as_deref_mut(), date, || EventKind::CoreCompleted {
                country: project.country.clone(),
                province: id,
            });
            self.change_log.province(
                D::PROVINCE_ECO | D::MODIFIERS | D::MANPOWER | D::TREASURY,
                id,
                Some(&project.country),
            );
            province.cores.insert(project.country);
        }
    }

    fn coring_blocked_by_war(&self, tag: &str, province: &Province) -> bool {
        province.cores.iter().any(|holder| self.at_war(tag, holder))
    }

    pub fn province_effective_autonomy_milli(&self, id: u32) -> Option<u32> {
        let province = self.province(id)?;
        (province.kind == ProvinceKind::Land).then(|| {
            if self.is_capital(id) {
                0
            } else {
                province.local_autonomy_milli.max(autonomy_floor(province))
            }
        })
    }

    pub fn change_autonomy(
        &mut self,
        tag: &str,
        id: u32,
        action: AutonomyAction,
        date: GameDate,
    ) -> Result<(), PoliticsError> {
        let province = self.owned_controlled_land(tag, id)?;
        if self.is_capital(id) {
            return Err(PoliticsError::AutonomyAtLimit);
        }
        if let Some(until) = province
            .autonomy_changed_until
            .filter(|&until| date < until)
        {
            return Err(PoliticsError::AutonomyOnCooldown { until });
        }
        let autonomy = province.local_autonomy_milli.max(autonomy_floor(province));
        let step = self.politics_rules.autonomy_step_milli;
        let autonomy_after = match action {
            AutonomyAction::Raise => autonomy.saturating_add(step).min(MAX_AUTONOMY_MILLI),
            AutonomyAction::Lower => autonomy.saturating_sub(step).max(autonomy_floor(province)),
        };
        if autonomy_after == autonomy {
            return Err(PoliticsError::AutonomyAtLimit);
        }
        let until = self
            .politics_rules
            .autonomy_cooldown_years
            .checked_mul(12)
            .and_then(|months| date.checked_add_months(months))
            .ok_or(PoliticsError::DateOutOfRange)?;
        let province = self.provinces.get_mut(&id).expect("known province");
        province.local_autonomy_milli = autonomy_after;
        province.autonomy_changed_until = Some(until);
        province.autonomy_action = Some(action);
        Ok(())
    }

    pub fn province_unrest(&self, id: u32, date: GameDate) -> Option<Money> {
        Some(self.province_unrest_breakdown(id, date)?.flat_total)
    }

    pub fn province_unrest_breakdown(&self, id: u32, date: GameDate) -> Option<ModifierBreakdown> {
        let province = self
            .province(id)
            .filter(|province| province.kind == ProvinceKind::Land)?;
        let mut modifiers = ModifierAccumulator::new(ModifierKey::LocalUnrest);
        if let Some(owner) = &province.owner {
            self.collect_politics_country_modifiers(
                owner,
                ModifierKey::GlobalUnrest,
                &mut modifiers,
            );
        }
        if province
            .autonomy_changed_until
            .is_some_and(|until| date < until)
            && let Some(action) = province.autonomy_action
        {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: ModifierSource::AutonomyChange,
                value: ModifierValue::Flat(Money::from(match action {
                    AutonomyAction::Raise => -10,
                    AutonomyAction::Lower => 10,
                })),
            });
        }
        Some(modifiers.finish())
    }

    pub(super) fn stability_tax_permille(&self, tag: &str) -> i64 {
        let stability = i64::from(self.countries[tag].stability);
        stability.max(0) * self.economy_rules.positive_stability_tax_permille
            + (-stability).max(0) * self.economy_rules.negative_stability_tax_permille
    }

    pub(super) fn collect_politics_country_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        let stability = self.countries[tag].stability;
        let level = i64::from(stability);
        let value = match key {
            ModifierKey::GlobalTaxModifier => {
                Some(ModifierValue::Permille(self.stability_tax_permille(tag)))
            }
            ModifierKey::GlobalUnrest => Some(ModifierValue::Flat(Money::from(
                -level * if level < 0 { 2 } else { 1 },
            ))),
            _ => None,
        };
        if let Some(value) = value.filter(|_| stability != 0) {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::Stability { level: stability },
                value,
            });
        }
        if key == ModifierKey::GlobalUnrest {
            let permille = self
                .country_overextension_permille(tag)
                .expect("known country");
            if permille > 0 {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Overextension { permille },
                    value: ModifierValue::Flat(Money::new(i64::from(permille) * 5, 3)),
                });
            }
        }
    }

    pub(super) fn autonomy_modifier(&self, id: u32) -> ModifierBreakdown {
        let autonomy = self.province_effective_autonomy_milli(id).unwrap_or(0);
        ModifierBreakdown::rate(-Money::new(i64::from(autonomy), 5), 0)
    }

    pub(super) fn collect_autonomy_modifiers(
        &self,
        id: u32,
        province: &Province,
        modifiers: &mut ModifierAccumulator,
    ) {
        if let Some(effective) = self
            .province_effective_autonomy_milli(id)
            .filter(|&value| value > 0)
        {
            let stored = province.local_autonomy_milli;
            if stored > 0 {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::LocalAutonomy {
                        permille: stored / 100,
                    },
                    value: ModifierValue::Flat(-Money::new(i64::from(stored), 5)),
                });
            }
            if effective > stored {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::NonCorePenalty,
                    value: ModifierValue::Flat(-Money::new(i64::from(effective - stored), 5)),
                });
            }
        }
    }

    pub(super) fn reset_capital_autonomies(&mut self) {
        for country in self.countries.values() {
            reset_capital_autonomy(&mut self.provinces, country);
        }
    }

    pub(super) fn reset_capital_autonomy(&mut self, tag: &str) {
        reset_capital_autonomy(&mut self.provinces, &self.countries[tag]);
    }

    fn is_capital(&self, id: u32) -> bool {
        self.province_owner(id)
            .is_some_and(|owner| owner.capital == Some(id))
    }

    fn owned_controlled_land(&self, tag: &str, id: u32) -> Result<&Province, PoliticsError> {
        self.country(tag).ok_or(PoliticsError::UnknownCountry)?;
        let province = self
            .province(id)
            .filter(|province| {
                self.active_provinces.contains(&id) && province.kind == ProvinceKind::Land
            })
            .ok_or(PoliticsError::InvalidProvince)?;
        if province.owner.as_deref() != Some(tag) || province.controller.as_deref() != Some(tag) {
            return Err(PoliticsError::NotOwnedAndControlled);
        }
        Ok(province)
    }
}

fn monthly_power_income(country: &Country, rules: &PoliticsRules) -> [u32; 3] {
    country
        .monarch
        .as_ref()
        .map_or([rules.fallback_ruler_skill; 3], |ruler| {
            [ruler.adm, ruler.dip, ruler.mil]
        })
        .map(|skill| rules.base_monthly_power.saturating_add(skill))
}

fn reset_capital_autonomy(
    provinces: &mut super::SnapshotTable<u32, Province>,
    country: &crate::Country,
) {
    if let Some(id) = country.capital
        && let Some(province) = provinces.get_mut(&id)
        && province.owner.as_deref() == Some(country.tag())
    {
        province.local_autonomy_milli = 0;
        province.autonomy_changed_until = None;
        province.autonomy_action = None;
    }
}

fn autonomy_floor(province: &Province) -> u32 {
    if province
        .owner
        .as_ref()
        .is_some_and(|owner| !province.cores.contains(owner))
    {
        NON_CORE_AUTONOMY_MILLI
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CombatRules, Command, CommandOutcome, Country, CourtPerson, Development, ManpowerRules,
        MilitaryRules, SaveError, SavedGame, Simulation, WorldError,
    };
    use std::collections::BTreeMap;

    fn date() -> GameDate {
        GameDate::new(1444, 11, 11).unwrap()
    }

    fn land(owner: &str) -> Province {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(owner.into());
        province.cores.insert(owner.into());
        province.development = Development {
            tax: Some(12),
            production: Some(5),
            manpower: Some(8),
        };
        province
    }

    fn sample() -> World {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        aaa.monarch_power.adm = 900;
        let mut capital = land("AAA");
        capital.local_autonomy_milli = 50_000;
        let mut non_core = land("AAA");
        non_core.cores = BTreeSet::from(["BBB".into()]);
        non_core.local_autonomy_milli = 50_000;
        World::new(
            [aaa, Country::new("BBB"), Country::new("CCC")],
            BTreeMap::from([
                (1, capital),
                (2, land("AAA")),
                (3, non_core),
                (4, land("BBB")),
                (5, land("AAA")),
            ]),
            [1, 2, 3, 4],
            [],
            MilitaryRules {
                infantry_cost: Money::from(10),
                cavalry_cost: Money::from(25),
                infantry_days: 60,
                cavalry_days: 90,
                infantry_speed: Money::ONE,
                cavalry_speed: Money::ONE,
                artillery_cost: Money::from(30),
                artillery_days: 120,
                artillery_speed: Money::ONE,
                recruitment_full_refund_progress: Money::ONE,
                land_maintenance_factor: Money::ZERO,
                monthly_reinforce: Money::ZERO,
                extra_land_reinforce_cost: Money::ZERO,
                supply_base: 6,
                base_land_forcelimit: Money::from(10),
                development_land_forcelimit: Money::ZERO,
                land_forcelimit_extra_cost_factor: Money::from(2),
                goods_land_forcelimit: BTreeMap::new(),
                tax_recruitment_time: Money::ZERO,
                starting_army_size: Money::ZERO,
                starting_army_size_at_war: Money::ZERO,
                manpower: ManpowerRules {
                    base_capacity: 1_000,
                    per_development: 1_000,
                    recovery_months: 10,
                    minimum_monthly: 1,
                    infantry_cost: 1_000,
                    cavalry_cost: 1_000,
                },
                combat: CombatRules::baseline(),
            },
            [],
        )
        .unwrap()
    }

    fn pool(world: &World) -> &crate::MonarchPowerPool {
        &world.country("AAA").unwrap().monarch_power
    }

    #[test]
    fn ruler_skills_pay_once_when_entering_a_new_month() {
        let mut world = sample();
        world.countries.get_mut("AAA").unwrap().monarch = Some(CourtPerson {
            name: "Ruler".into(),
            adm: 6,
            dip: 0,
            mil: 4,
            dynasty: None,
            birth_date: None,
            female: false,
        });
        assert_eq!(world.monthly_monarch_power("AAA"), Some([9, 3, 7]));
        let mut simulation = Simulation::new(date());
        simulation.advance_days(&mut world, 19, None);
        assert_eq!(
            (pool(&world).adm, pool(&world).dip, pool(&world).mil),
            (900, 0, 0)
        );
        simulation.advance_days(&mut world, 2, None);
        assert_eq!(
            (pool(&world).adm, pool(&world).dip, pool(&world).mil),
            (909, 3, 7)
        );
    }

    #[test]
    fn no_ruler_earns_six_points_in_each_pool() {
        let mut world = sample();
        world.settle_monthly_politics();
        assert_eq!(
            (pool(&world).adm, pool(&world).dip, pool(&world).mil),
            (906, 6, 6)
        );
    }

    #[test]
    fn monthly_points_respect_default_cap_even_for_large_gains() {
        let mut world = sample();
        world.countries.get_mut("AAA").unwrap().monarch_power.adm = 998;
        world.settle_monthly_politics();
        assert_eq!(pool(&world).adm, 999);
        world.settle_monthly_politics();
        assert_eq!(pool(&world).adm, 999);
    }

    #[test]
    fn politics_rules_override_default_power_gain_and_cap() {
        let mut world = sample().with_politics_rules(PoliticsRules {
            power_cap: 10,
            base_monthly_power: 5,
            fallback_ruler_skill: 2,
            ..PoliticsRules::default()
        });
        world.settle_monthly_politics();
        assert_eq!(
            (pool(&world).adm, pool(&world).dip, pool(&world).mil),
            (10, 7, 7)
        );
    }

    #[test]
    fn positive_stability_costs_increase_from_base_and_stack_with_overextension() {
        let mut world = sample();
        for cost in [150, 200, 250] {
            assert_eq!(world.quote_stability("AAA"), Ok(cost));
            assert_eq!(
                world
                    .execute(
                        Command::BoostStability {
                            country: "AAA".into()
                        },
                        date()
                    )
                    .unwrap(),
                CommandOutcome::Applied
            );
        }
        assert_eq!(pool(&world).adm, 300);
        assert_eq!(world.country("AAA").unwrap().stability, 3);
        assert_eq!(
            world.boost_stability("AAA").unwrap_err().error_code(),
            "politics.already_max_stability"
        );
    }

    #[test]
    fn boost_from_minimum_stability_charges_base_and_preserves_other_pools() {
        let mut world = sample();
        world.countries.get_mut("AAA").unwrap().stability = -3;
        world
            .provinces
            .get_mut(&3)
            .unwrap()
            .cores
            .insert("AAA".into());
        world.reindex_owned_land();
        assert_eq!(world.quote_stability("AAA"), Ok(100));
        world.boost_stability("AAA").unwrap();
        assert_eq!(world.country("AAA").unwrap().stability, -2);
        assert_eq!(
            (pool(&world).adm, pool(&world).dip, pool(&world).mil),
            (800, 0, 0)
        );
    }

    #[test]
    fn insufficient_power_leaves_stability_and_pool_unchanged() {
        let mut world = sample();
        world.countries.get_mut("AAA").unwrap().monarch_power.adm = 149;
        let result = world
            .execute(
                Command::BoostStability {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap_err();
        assert_eq!(result.error_code(), "politics.insufficient_monarch_power");
        assert_eq!(world.country("AAA").unwrap().stability, 0);
        assert_eq!(pool(&world).adm, 149);
    }

    #[test]
    fn stability_changes_tax_and_unrest_with_asymmetric_effects() {
        let mut world = sample();
        for (stability, rate, unrest) in [(3, 150, 2), (-3, -300, 11)] {
            world.countries.get_mut("AAA").unwrap().stability = stability;
            let tax = world
                .country_modifier_breakdown("AAA", ModifierKey::GlobalTaxModifier)
                .unwrap();
            assert_eq!(tax.permille_total, rate);
            assert_eq!(
                world.province_monthly_tax(1),
                Some(Money::ONE + Money::new(rate, 3))
            );
            assert_eq!(world.province_unrest(1, date()), Some(Money::from(unrest)));
        }
    }

    #[test]
    fn overextension_ignores_inactive_land_and_counts_occupied_owned_land() {
        let mut world = sample();
        world.provinces.get_mut(&5).unwrap().cores.clear();
        world.provinces.get_mut(&3).unwrap().controller = Some("BBB".into());
        assert_eq!(world.country_overextension_permille("AAA"), Some(1_000));
        assert_eq!(world.country_overextension_permille("BBB"), Some(0));
        assert_eq!(world.country_overextension_permille("XXX"), None);
    }

    #[test]
    fn start_coring_quotes_adm_and_uses_calendar_months() {
        let mut world = sample();
        let quote = world.quote_coring("AAA", 3, date()).unwrap();
        assert_eq!(quote.paid_adm, 250);
        assert_eq!(
            quote.task.completes_on,
            GameDate::new(1447, 11, 11).unwrap()
        );
        world
            .execute(
                Command::StartCoring {
                    country: "AAA".into(),
                    province: 3,
                },
                date(),
            )
            .unwrap();
        assert_eq!(world.province(3).unwrap().coring.as_ref(), Some(&quote));
        assert_eq!(pool(&world).adm, 650);
        assert_eq!(
            world.quote_coring("AAA", 3, date()),
            Err(PoliticsError::AlreadyCoring)
        );
    }

    #[test]
    fn coring_refunds_full_early_and_half_late() {
        let mut world = sample();
        world.start_coring("AAA", 3, date()).unwrap();
        assert_eq!(
            world.cancel_coring("AAA", 3, date().checked_add_months(3).unwrap()),
            Ok(250)
        );
        world.start_coring("AAA", 3, date()).unwrap();
        assert_eq!(
            world.cancel_coring("AAA", 3, date().checked_add_months(4).unwrap()),
            Ok(125)
        );
        assert_eq!(pool(&world).adm, 775);
        assert_eq!(
            world.cancel_coring("AAA", 3, date()),
            Err(PoliticsError::NotCoring)
        );
    }

    #[test]
    fn coring_refund_is_capped_and_cancel_command_clears_the_task() {
        let mut world = sample();
        world.start_coring("AAA", 3, date()).unwrap();
        world.countries.get_mut("AAA").unwrap().monarch_power.adm = 990;
        world
            .execute(
                Command::CancelCoring {
                    country: "AAA".into(),
                    province: 3,
                },
                date(),
            )
            .unwrap();
        assert_eq!(pool(&world).adm, 999);
        assert!(world.province(3).unwrap().coring.is_none());
    }

    #[test]
    fn simulation_adds_core_on_due_day_removing_overextension_and_floor() {
        let mut world = sample();
        world.start_coring("AAA", 3, date()).unwrap();
        let end = date().checked_add_months(36).unwrap();
        let mut simulation = Simulation::new(date());
        simulation.advance_days(&mut world, date().days_until(end) as u32 - 1, None);
        assert_eq!(world.country_overextension_permille("AAA"), Some(1_000));
        simulation.advance_days(&mut world, 1, None);
        let completed = world.province(3).unwrap();
        assert!(completed.cores.contains("AAA"));
        assert!(completed.coring.is_none());
        assert_eq!(world.country_overextension_permille("AAA"), Some(0));
        assert_eq!(world.province_effective_autonomy_milli(3), Some(50_000));
        assert_eq!(
            world.quote_coring("AAA", 3, end),
            Err(PoliticsError::AlreadyCore)
        );
    }

    #[test]
    fn occupied_coring_waits_for_the_owner_to_regain_control() {
        let mut world = sample();
        world.start_coring("AAA", 3, date()).unwrap();
        world.provinces.get_mut(&3).unwrap().controller = Some("BBB".into());
        assert_eq!(
            world.cancel_coring("AAA", 3, date()),
            Err(PoliticsError::NotOwnedAndControlled)
        );
        let end = date().checked_add_months(36).unwrap();
        world.complete_corings(end, None);
        assert!(world.province(3).unwrap().coring.is_some());
        world.provinces.get_mut(&3).unwrap().controller = Some("AAA".into());
        world.complete_corings(end.checked_add_days(1).unwrap(), None);
        assert!(world.province(3).unwrap().cores.contains("AAA"));
    }

    #[test]
    fn war_with_a_core_holder_blocks_coring() {
        let mut world = sample();
        world.declare_war("AAA", "BBB", date()).unwrap();
        assert_eq!(
            world.quote_coring("AAA", 3, date()),
            Err(PoliticsError::CoringBlockedByWar)
        );
        world.make_peace("AAA", "BBB", &[], date()).unwrap();
        assert!(world.quote_coring("AAA", 3, date()).is_ok());
    }

    #[test]
    fn coring_requires_known_country_and_active_owned_controlled_land() {
        let world = sample();
        assert_eq!(
            world.quote_coring("XXX", 3, date()),
            Err(PoliticsError::UnknownCountry)
        );
        assert_eq!(
            world.quote_coring("AAA", 5, date()),
            Err(PoliticsError::InvalidProvince)
        );
        assert_eq!(
            world.quote_coring("BBB", 3, date()),
            Err(PoliticsError::NotOwnedAndControlled)
        );
    }

    #[test]
    fn capital_starts_at_zero_and_cannot_change_autonomy() {
        let mut world = sample();
        assert_eq!(world.province(1).unwrap().local_autonomy_milli, 0);
        assert_eq!(world.province_effective_autonomy_milli(1), Some(0));
        for action in [AutonomyAction::Raise, AutonomyAction::Lower] {
            assert_eq!(
                world.change_autonomy("AAA", 1, action, date()),
                Err(PoliticsError::AutonomyAtLimit)
            );
        }
    }

    #[test]
    fn autonomy_decays_in_peace_only_and_respects_its_floor() {
        let mut world = sample();
        world.provinces.get_mut(&2).unwrap().local_autonomy_milli = 400;
        world.provinces.get_mut(&3).unwrap().local_autonomy_milli = 75_050;
        world.declare_war("AAA", "CCC", date()).unwrap();
        world.settle_monthly_politics();
        assert_eq!(world.province_effective_autonomy_milli(2), Some(400));
        world.make_peace("AAA", "CCC", &[], date()).unwrap();
        world.settle_monthly_politics();
        assert_eq!(world.province_effective_autonomy_milli(2), Some(300));
        assert_eq!(world.province_effective_autonomy_milli(3), Some(75_000));
    }

    #[test]
    fn autonomy_command_changes_unrest_and_expires_on_the_thirtieth_anniversary() {
        let mut world = sample();
        world
            .execute(
                Command::ChangeAutonomy {
                    country: "AAA".into(),
                    province: 2,
                    action: AutonomyAction::Raise,
                },
                date(),
            )
            .unwrap();
        assert_eq!(world.province_effective_autonomy_milli(2), Some(25_000));
        assert_eq!(world.province_unrest(2, date()), Some(Money::from(-5)));
        let until = GameDate::new(1474, 11, 11).unwrap();
        assert_eq!(
            world.change_autonomy(
                "AAA",
                2,
                AutonomyAction::Lower,
                GameDate::new(1474, 11, 10).unwrap()
            ),
            Err(PoliticsError::AutonomyOnCooldown { until })
        );
        assert_eq!(world.province_unrest(2, until), Some(Money::from(5)));
        world
            .change_autonomy("AAA", 2, AutonomyAction::Lower, until)
            .unwrap();
        assert_eq!(world.province_effective_autonomy_milli(2), Some(0));
        assert_eq!(world.province_unrest(2, until), Some(Money::from(15)));
    }

    #[test]
    fn autonomy_clamps_at_both_ends_and_uncored_land_cannot_lower_below_75_percent() {
        let mut world = sample();
        assert_eq!(
            world.change_autonomy("AAA", 3, AutonomyAction::Lower, date()),
            Err(PoliticsError::AutonomyAtLimit)
        );
        world
            .change_autonomy("AAA", 3, AutonomyAction::Raise, date())
            .unwrap();
        assert_eq!(world.province_effective_autonomy_milli(3), Some(100_000));
        assert_eq!(
            world.change_autonomy(
                "AAA",
                3,
                AutonomyAction::Raise,
                date().checked_add_months(360).unwrap()
            ),
            Err(PoliticsError::AutonomyAtLimit)
        );
        assert_eq!(
            world.change_autonomy("AAA", 2, AutonomyAction::Lower, date()),
            Err(PoliticsError::AutonomyAtLimit)
        );
    }

    #[test]
    fn autonomy_scales_tax_and_local_manpower_with_full_precision() {
        let mut world = sample();
        world.provinces.get_mut(&2).unwrap().local_autonomy_milli = 25_123;
        assert_eq!(world.province_annual_tax(2), Some(Money::new(898524, 5)));
        assert_eq!(world.province_annual_tax(3), Some(Money::from(3)));
        assert_eq!(world.country_manpower("AAA").unwrap().capacity, 16_990);
        let breakdown = world
            .province_modifier_breakdown(3, ModifierKey::LocalAutonomyEffect)
            .unwrap();
        assert!(
            breakdown
                .entries
                .iter()
                .any(|entry| entry.source == ModifierSource::NonCorePenalty)
        );
    }

    #[test]
    fn saved_state_rejects_out_of_range_stability_and_autonomy() {
        let world = sample();
        let simulation = Simulation::new(date());
        for stability in [-4, 4] {
            let mut changed = world.clone();
            changed.countries.get_mut("AAA").unwrap().stability = stability;
            let game = SavedGame::capture(&changed, &simulation, "AAA");
            assert!(matches!(
                game.restore(&world),
                Err(SaveError::InvalidWorld(WorldError::InvalidStability(_)))
            ));
        }
        let mut changed = world.clone();
        changed.provinces.get_mut(&1).unwrap().local_autonomy_milli = 100_001;
        let game = SavedGame::capture(&changed, &simulation, "AAA");
        assert!(matches!(
            game.restore(&world),
            Err(SaveError::InvalidWorld(WorldError::InvalidAutonomy(1)))
        ));
    }

    #[test]
    fn saved_state_rejects_coring_by_the_wrong_owner() {
        let world = sample();
        let mut changed = world.clone();
        changed.start_coring("AAA", 3, date()).unwrap();
        changed
            .provinces
            .get_mut(&3)
            .unwrap()
            .coring
            .as_mut()
            .unwrap()
            .country = "BBB".into();
        let game = SavedGame::capture(&changed, &Simulation::new(date()), "AAA");
        assert!(matches!(
            game.restore(&world),
            Err(SaveError::InvalidWorld(WorldError::InvalidCoring(3)))
        ));
    }

    #[test]
    fn legacy_save_defaults_to_saved_owner_cores_but_preserves_an_explicitly_empty_set() {
        let template = sample();
        let simulation = Simulation::new(date());
        let mut world = template.clone();
        world.provinces.get_mut(&2).unwrap().cores.clear();
        let mut value =
            serde_json::to_value(SavedGame::capture(&world, &simulation, "AAA")).unwrap();
        value["provinces"]["1"]
            .as_object_mut()
            .unwrap()
            .remove("cores");
        value["provinces"]["3"]
            .as_object_mut()
            .unwrap()
            .remove("cores");
        value["countries"][0]
            .as_object_mut()
            .unwrap()
            .remove("monarch_power");
        value["countries"][0]
            .as_object_mut()
            .unwrap()
            .remove("stability");
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "module_id": "fixture",
            "content_root": "fixture",
            "opening_date": date(),
            "game": value,
        }))
        .unwrap();
        let restored = crate::SaveCodec::decode_json(&bytes)
            .unwrap()
            .game
            .restore(&template)
            .unwrap()
            .world;
        assert_eq!(
            restored.province(1).unwrap().cores,
            BTreeSet::from(["AAA".into()])
        );
        assert!(restored.province(2).unwrap().cores.is_empty());
        assert_eq!(
            restored.province(3).unwrap().cores,
            BTreeSet::from(["AAA".into()])
        );
        assert_eq!(pool(&restored), &crate::MonarchPowerPool::default());
        assert_eq!(restored.country("AAA").unwrap().stability, 0);
    }

    #[test]
    fn saved_state_round_trips_points_coring_and_autonomy_cooldown() {
        let mut world = sample();
        world.start_coring("AAA", 3, date()).unwrap();
        world
            .change_autonomy("AAA", 2, AutonomyAction::Raise, date())
            .unwrap();
        let game = SavedGame::capture(&world, &Simulation::new(date()), "AAA");
        let json = serde_json::to_vec(&game).unwrap();
        let restored = serde_json::from_slice::<SavedGame>(&json)
            .unwrap()
            .restore(&world)
            .unwrap()
            .world;
        assert_eq!(pool(&restored), pool(&world));
        assert_eq!(restored.province(3), world.province(3));
        assert_eq!(
            restored.province_unrest(2, date()),
            world.province_unrest(2, date())
        );
    }
}
