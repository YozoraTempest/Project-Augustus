// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

<<<<<<< Updated upstream
use crate::{Country, GameDate, Province, ProvinceKind, SaveError};
=======
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    Country, GameDate, MAX_AUTONOMY_MILLI, MAX_STABILITY, MIN_STABILITY, Money, Province,
    ProvinceKind, SaveError, WorldError,
};
>>>>>>> Stashed changes

use super::World;

impl World {
    pub(crate) fn restore_state(
        &self,
        countries: Vec<Country>,
        provinces: BTreeMap<u32, Province>,
        date: GameDate,
    ) -> Result<Self, SaveError> {
        let tags: BTreeSet<_> = countries.iter().map(Country::tag).collect();
        if tags != self.countries.keys().map(String::as_str).collect()
            || !provinces.keys().eq(self.provinces.keys())
            || provinces
                .iter()
                .any(|(id, province)| province.kind != self.provinces[id].kind)
        {
            return Err(SaveError::IncompatibleContent);
        }
<<<<<<< Updated upstream
        let mut provinces = provinces;
=======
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
            if !(MIN_STABILITY..=MAX_STABILITY).contains(&country.stability) {
                return Err(WorldError::InvalidStability(country.tag().into()).into());
            }
        }
>>>>>>> Stashed changes
        for (id, province) in &mut provinces {
            // 地形是地图内容。旧档没有该字段，也不能让存档里的副本覆盖当前内容。
            province.terrain_supply = self.provinces[id].terrain_supply;
        }
        let restored = Self::with_garrison_monuments(
            countries,
            provinces,
            self.active_provinces.iter().copied(),
            self.buildings.values().cloned(),
            self.military_rules.clone(),
            self.land_connections(),
            self.monument_garrison_permille.clone(),
        )?;
<<<<<<< Updated upstream
=======
        restored.politics_rules = self.politics_rules.clone();
        restored.economy_rules = self.economy_rules.clone();
>>>>>>> Stashed changes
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
