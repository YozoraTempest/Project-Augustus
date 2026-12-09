// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Country, GameDate, MAX_AUTONOMY_MILLI, MAX_STABILITY, MIN_STABILITY, Money, Province,
    ProvinceKind, SaveError, WorldError,
};

use super::World;

impl World {
    pub(crate) fn restore_state(
        &self,
        countries: Vec<Country>,
        mut provinces: BTreeMap<u32, Province>,
        date: GameDate,
    ) -> Result<Self, SaveError> {
        let pools: BTreeMap<_, _> = countries
            .iter()
            .map(|country| (country.tag(), country.monarch_power.cap))
            .collect();
        if pools.len() != countries.len()
            || !pools
                .keys()
                .copied()
                .eq(self.countries.keys().map(String::as_str))
            || !provinces.keys().eq(self.provinces.keys())
            || provinces
                .iter()
                .any(|(id, province)| province.kind != self.provinces[id].kind)
        {
            return Err(SaveError::IncompatibleContent);
        }
        for country in &countries {
            let finances = &country.finances;
            let mut ids = BTreeSet::new();
            if finances.army_maintenance_permille() > 1_000
                || finances.next_loan_id == 0
                || finances
                    .bankrupt_until()
                    .is_some_and(|until| until <= date || !finances.loans().is_empty())
                || finances.loans().iter().any(|loan| {
                    loan.id == 0
                        || loan.id >= finances.next_loan_id
                        || !ids.insert(loan.id)
                        || loan.principal <= Money::ZERO
                        || loan.annual_interest_permille > 1_000
                        || loan.issued_on > date
                        || loan.due_on <= loan.issued_on
                })
            {
                return Err(WorldError::InvalidFinances(country.tag().into()).into());
            }
            let pool = &country.monarch_power;
            if [pool.adm, pool.dip, pool.mil]
                .into_iter()
                .any(|points| points > pool.cap)
            {
                return Err(WorldError::InvalidMonarchPower(country.tag().into()).into());
            }
            if !(MIN_STABILITY..=MAX_STABILITY).contains(&country.stability) {
                return Err(WorldError::InvalidStability(country.tag().into()).into());
            }
        }
        for (id, province) in &mut provinces {
            if province.local_autonomy_milli > MAX_AUTONOMY_MILLI
                || (province.autonomy_action.is_some() != province.autonomy_changed_until.is_some())
                || (province.local_autonomy_milli > 0
                    && (province.kind != ProvinceKind::Land || province.owner.is_none()))
            {
                return Err(WorldError::InvalidAutonomy(*id).into());
            }
            if let Some(project) = &province.coring
                && (!self.active_provinces.contains(id)
                    || province.kind != ProvinceKind::Land
                    || province.owner.as_deref() != Some(&project.country)
                    || !pools.contains_key(project.country.as_str())
                    || province.cores.contains(&project.country)
                    || project.task.started_on > date
                    || project.task.completes_on <= project.task.started_on
                    || project.paid_adm > pools[project.country.as_str()])
            {
                return Err(WorldError::InvalidCoring(*id).into());
            }
            // 地形是地图内容。旧档没有该字段，也不能让存档里的副本覆盖当前内容。
            province.terrain_supply = self.provinces[id].terrain_supply;
        }
        let mut restored = Self::with_garrison_monuments(
            countries,
            provinces,
            self.active_provinces.iter().copied(),
            self.buildings.values().cloned(),
            self.military_rules.clone(),
            self.land_connections(),
            self.monument_garrison_permille.clone(),
        )?;
        restored.province_regions = self.province_regions.clone();
        restored.politics_rules = self.politics_rules.clone();
        restored.economy_rules = self.economy_rules.clone();
        for (&id, province) in &restored.provinces {
            if let Some(project) = &province.construction {
                // 项目已扣过费用，只恢复状态，不能重新执行建造命令。
                if !restored.active_provinces.contains(&id)
                    || province.kind != ProvinceKind::Land
                    || restored.country(&project.country).is_none()
                    || !restored.buildings.contains_key(&project.building)
                    || province.buildings.contains(&project.building)
                    || project.started_on > date
                    || project.completes_on <= date
                {
                    return Err(SaveError::InvalidConstruction(id));
                }
            }
        }
        Ok(restored)
    }
}
