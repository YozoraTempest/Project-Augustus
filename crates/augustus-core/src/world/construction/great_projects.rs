// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ConstructionError, ConstructionRules, DirtyDomains as D, GameDate, ModifierKey as K, Money,
    ProvinceKind, TimedTask,
    building::{GreatProjectDefinition, GreatProjectState},
    script::{Evaluator, ScopeContext, ScopeTarget, TriBool, TriggerExpr},
};

use super::World;

impl World {
    pub(super) fn initialize_great_projects(&mut self, rules: &ConstructionRules) {
        for (&id, definitions) in &rules.great_projects {
            if let Some(province) = self.provinces.get_mut(&id) {
                province
                    .great_projects
                    .extend(definitions.iter().map(|(key, def)| {
                        (
                            key.clone(),
                            GreatProjectState {
                                tier: def.built_at_opening.then_some(def.starting_tier),
                                task: None,
                            },
                        )
                    }));
            }
        }
    }

    /// 返回省份 `id` 中 `key` 对应的内容声明。
    pub fn great_project_definition(&self, id: u32, key: &str) -> Option<&GreatProjectDefinition> {
        self.buildings.rules.great_projects.get(&id)?.get(key)
    }

    /// 返回国家在指定日期开工的实际金币支出和工期。预览和扣款使用同一个裁决。
    pub fn quote_great_project(
        &self,
        country: &str,
        id: u32,
        project: &str,
        date: GameDate,
    ) -> Result<(Money, TimedTask), ConstructionError> {
        let estimate = self.great_project_estimate(country, id, project, date)?;
        estimate.validate()?;
        Ok((estimate.cost, estimate.task))
    }

    pub fn great_project_estimate(
        &self,
        country: &str,
        id: u32,
        project: &str,
        date: GameDate,
    ) -> Result<crate::GreatProjectEstimate, ConstructionError> {
        let country_state = self
            .country(country)
            .ok_or(ConstructionError::UnknownCountry)?;
        let province = self
            .province(id)
            .filter(|p| p.kind == ProvinceKind::Land && self.is_city(id))
            .ok_or(ConstructionError::InvalidProvince)?;
        if province.owner.as_deref() != Some(country)
            || province.controller.as_deref() != Some(country)
        {
            return Err(ConstructionError::NotOwnedAndControlled);
        }
        let definition = self
            .great_project_definition(id, project)
            .ok_or(ConstructionError::UnavailableGreatProject)?;
        let state = province
            .great_projects
            .get(project)
            .ok_or(ConstructionError::UnavailableGreatProject)?;
        if state.task.is_some() {
            return Err(ConstructionError::AlreadyConstructing);
        }
        let (terms, trigger) = if let Some(tier) = state.tier {
            let next = tier
                .checked_add(1)
                .and_then(|next| definition.tiers.get(&next))
                .ok_or(ConstructionError::AlreadyBuilt)?;
            (next.upgrade.as_ref(), &definition.upgrade_trigger)
        } else {
            (definition.build.as_ref(), &definition.build_trigger)
        };
        let terms = terms.ok_or(ConstructionError::UnavailableGreatProject)?;
        let mut context = ScopeContext::new(ScopeTarget::Province(id));
        context.from = ScopeTarget::Country(country.to_owned());
        let humans = [country];
        let evaluator = Evaluator::new(self, date, Some(&humans));
        let requirements_met = evaluator.eval_bool(&context, trigger);
        let apply_factors = |base, factors: &[(Money, TriggerExpr)]| {
            factors.iter().try_fold(base, |value, (factor, trigger)| {
                match evaluator.eval_tri(&context, trigger) {
                    TriBool::True => Ok(value * *factor),
                    TriBool::False => Ok(value),
                    TriBool::Unknown => Err(ConstructionError::GreatProjectRequirements),
                }
            })
        };
        let rate = |key| {
            self.province_modifier_breakdown(id, key)
                .map_or(Money::ZERO, |modifier| {
                    modifier.flat_total + Money::new(modifier.permille_total, 3)
                })
        };
        let rules = &self.buildings.rules;
        let bankrupt = country_state
            .finances
            .bankrupt_until()
            .is_some_and(|until| date < until);
        let cost_rate = rate(K::GreatProjectUpgradeCost)
            + rate(K::LocalGreatProjectUpgradeCost)
            + rules.great_project_cost_per_inflation * country_state.finances.inflation
            + if bankrupt {
                rules.bankrupt_great_project_cost
            } else {
                Money::ZERO
            };
        let cost = (apply_factors(terms.cost, &terms.cost_factors)? * (Money::ONE + cost_rate))
            .max(Money::ZERO)
            .trunc_with_scale(3);
        let available = country_state.finances.treasury();
        let time_rate = rate(K::GreatProjectUpgradeTime)
            + rate(K::LocalGreatProjectUpgradeTime)
            + rules.great_project_time_per_tax
                * Money::from(province.development.tax.unwrap_or_default());
        let days = (apply_factors(Money::from(terms.days), &terms.time_factors)?
            * (Money::ONE + time_rate))
            .ceil()
            .max(Money::ONE);
        let task = u32::try_from(days)
            .ok()
            .and_then(|days| date.checked_add_days(days))
            .and_then(|end| TimedTask::new(date, end))
            .ok_or(ConstructionError::DateOutOfRange)?;
        Ok(crate::GreatProjectEstimate {
            cost,
            task,
            available,
            requirements_met,
        })
    }

    /// 由拥有并控制省份的国家为指定奇观付费开工。工程完成后才改变等级。
    pub fn upgrade_great_project(
        &mut self,
        country: &str,
        province: u32,
        project: &str,
        date: GameDate,
    ) -> Result<(), ConstructionError> {
        let (cost, task) = self.quote_great_project(country, province, project, date)?;
        self.countries
            .get_mut(country)
            .expect("quoted country")
            .finances
            .spend(cost);
        self.provinces
            .get_mut(&province)
            .expect("quoted province")
            .great_projects
            .get_mut(project)
            .expect("quoted project")
            .task = Some(task);
        self.change_log
            .province(D::CONSTRUCTION | D::TREASURY, province, Some(country));
        Ok(())
    }

    pub(super) fn complete_great_projects(&mut self, date: GameDate) {
        let mut changed = Vec::new();
        for (&id, defs) in &self.buildings.rules.great_projects {
            if !self.provinces.get(&id).is_some_and(|p| {
                p.great_projects
                    .values()
                    .any(|s| s.task.is_some_and(|t| t.is_complete(date)))
            }) {
                continue;
            }
            let province = self.provinces.get_mut(&id).expect("active project");
            for (key, state) in &mut province.great_projects {
                if state.task.is_some_and(|task| task.is_complete(date)) {
                    state.tier = Some(state.tier.map_or(defs[key].starting_tier, |tier| tier + 1));
                    state.task = None;
                }
            }
            self.change_log.province(
                D::CONSTRUCTION | D::MODIFIERS,
                id,
                province.owner.as_deref(),
            );
            changed.push(id);
        }
        for id in changed {
            self.refresh_great_project_garrison(id);
        }
    }

    /// 用当前等级重算保留的国家驻军来源；读档与完工走同一路径。
    pub(in crate::world) fn refresh_great_project_garrison(&mut self, id: u32) {
        let Some(province) = self.province(id) else {
            return;
        };
        let Some(definitions) = self.buildings.rules.great_projects.get(&id) else {
            return;
        };
        let permille = province
            .great_projects
            .iter()
            .filter_map(|(key, state)| definitions.get(key)?.tiers.get(&state.tier?))
            .map(|tier| tier.garrison_permille)
            .fold(0_i32, i32::saturating_add);
        if permille == 0 {
            self.monument_garrison_permille.remove(&id);
        } else {
            self.monument_garrison_permille.insert(id, permille);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/construction/great_projects.rs"]
mod tests;
