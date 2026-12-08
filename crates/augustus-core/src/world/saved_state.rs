// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    Country, GameDate, MAX_AUTONOMY_MILLI, MAX_STABILITY, MIN_STABILITY, Money, Province,
    ProvinceKind, SaveError, WorldError,
};

use super::World;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(transparent)]
pub(crate) struct SavedProvinces {
    by_id: BTreeMap<u32, Province>,
    #[serde(skip)]
    missing_cores: BTreeSet<u32>,
}

impl SavedProvinces {
    pub(crate) fn capture(world: &World) -> Self {
        Self {
            by_id: world.provinces.clone(),
            missing_cores: BTreeSet::new(),
        }
    }
}

impl<'de> Deserialize<'de> for SavedProvinces {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct ProvinceWithOptionalCores {
            #[serde(default)]
            cores: Option<BTreeSet<String>>,
            #[serde(flatten)]
            province: Province,
        }

        let mut missing_cores = BTreeSet::new();
        let by_id = BTreeMap::<u32, ProvinceWithOptionalCores>::deserialize(deserializer)?
            .into_iter()
            .map(|(id, saved)| {
                let mut province = saved.province;
                if let Some(cores) = saved.cores {
                    province.cores = cores;
                } else {
                    missing_cores.insert(id);
                }
                (id, province)
            })
            .collect();
        Ok(Self {
            by_id,
            missing_cores,
        })
    }
}

impl World {
    pub(crate) fn restore_state(
        &self,
        countries: Vec<Country>,
        saved_provinces: SavedProvinces,
        date: GameDate,
    ) -> Result<Self, SaveError> {
        let SavedProvinces {
            by_id: mut provinces,
            missing_cores,
        } = saved_provinces;
        let tags: BTreeSet<_> = countries.iter().map(Country::tag).collect();
        if tags != self.countries.keys().map(String::as_str).collect()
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
            if !(MIN_STABILITY..=MAX_STABILITY).contains(&country.stability) {
                return Err(WorldError::InvalidStability(country.tag().into()).into());
            }
        }
        for (id, province) in &mut provinces {
            // A pre-politics v1 save has no cores field. An explicitly empty set is meaningful.
            if missing_cores.contains(id) {
                province.cores.clone_from(&self.provinces[id].cores);
            }
            if province.local_autonomy_milli > MAX_AUTONOMY_MILLI
                || (province.autonomy_action.is_some() && province.autonomy_changed_until.is_none())
            {
                return Err(WorldError::InvalidAutonomy(*id).into());
            }
            if let Some(project) = &province.coring
                && (!self.active_provinces.contains(id)
                    || province.kind != ProvinceKind::Land
                    || province.owner.as_deref() != Some(&project.country)
                    || !tags.contains(project.country.as_str())
                    || province.cores.contains(&project.country)
                    || project.task.started_on > date
                    || project.task.completes_on <= project.task.started_on)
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
