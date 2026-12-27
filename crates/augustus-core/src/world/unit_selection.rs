// SPDX-License-Identifier: GPL-3.0-only

use crate::{Army, CountryMilitary, DirtyDomains, UnitKind, UnitModel, UnitPips, World};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum UnitSelectionError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("land military configuration unavailable")]
    Unavailable,
    #[error("unit model is not unlocked for this country and unit type")]
    NotUnlocked,
    #[error("unit model is already selected")]
    AlreadySelected,
}

impl UnitSelectionError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "unknown_country",
            Self::Unavailable => "military_unavailable",
            Self::NotUnlocked => "unit_model_not_unlocked",
            Self::AlreadySelected => "unit_model_already_selected",
        }
    }
}

impl World {
    pub fn unit_models(&self, tag: &str, kind: UnitKind) -> impl Iterator<Item = &UnitModel> {
        let military = self.country_military(tag);
        self.technology_rules
            .unit_models
            .iter()
            .filter(move |model| military.is_some_and(|military| model.available(military, kind)))
    }

    /// 按军事科技 `enable` 的声明顺序列出 `tag` 所属兵种组的 `kind` 型号及解锁状态。
    /// 国家没有军事配置时，返回空迭代器。
    pub fn unit_model_catalog(
        &self,
        tag: &str,
        kind: UnitKind,
    ) -> impl Iterator<Item = (&UnitModel, bool)> {
        let military = self.country_military(tag);
        self.technology_rules
            .unit_models
            .iter()
            .filter_map(move |model| {
                let military = military?;
                model
                    .matches_group_and_kind(&military.unit_group, kind)
                    .then(|| (model, model.available(military, kind)))
            })
    }

    pub(crate) fn select_land_unit(
        &mut self,
        tag: &str,
        kind: UnitKind,
        name: &str,
    ) -> Result<(), UnitSelectionError> {
        let country = self
            .country(tag)
            .ok_or(UnitSelectionError::UnknownCountry)?;
        let previous = country
            .military
            .as_ref()
            .ok_or(UnitSelectionError::Unavailable)?;
        let model = self
            .unit_models(tag, kind)
            .find(|model| model.name == name)
            .ok_or(UnitSelectionError::NotUnlocked)?;
        if previous.unit_name(kind) == name {
            return Err(UnitSelectionError::AlreadySelected);
        }

        let previous_name = previous.unit_name(kind).to_owned();
        let previous_pips = previous.unit(kind).map(UnitPips::from_unit);
        let mut military = previous.clone();
        military.select_unit(kind, name, model.combat_at(previous));
        self.country_mut(tag).expect("country exists").military = Some(military.clone());
        self.change_log.country(DirtyDomains::MILITARY, tag);
        for army in self
            .military
            .armies
            .values_mut()
            .chain(
                self.naval
                    .cargo
                    .values_mut()
                    .flat_map(|armies| armies.values_mut()),
            )
            .filter(|army| army.country == tag)
        {
            if self.military.mercenaries.contracts.contains_key(&army.id()) {
                continue;
            }
            let in_battle = army.battle_id().is_some();
            for regiment in army
                .regiments
                .iter_mut()
                .filter(|regiment| regiment.kind == kind)
            {
                // Older saves may not have regiment-local pips. Keep the model
                // those participants were already using for this battle.
                if in_battle && regiment.pips.is_none() {
                    regiment.pips = previous_pips;
                    if regiment.unit.is_empty() {
                        regiment.unit.clone_from(&previous_name);
                    }
                }
                regiment.refit_pending = regiment.unit != name;
            }
            if !in_battle && refit_pending(army, &military) {
                self.change_log.army(DirtyDomains::MILITARY, army.id(), tag);
            }
        }
        Ok(())
    }

    pub(super) fn apply_battle_refits(&mut self, army_id: u32) {
        if self.is_mercenary_army(army_id) {
            return;
        }
        let Some(army) = self.army_rows().get(&army_id) else {
            return;
        };
        if !army.regiments.iter().any(|regiment| regiment.refit_pending) {
            return;
        }
        let tag = army.country.clone();
        if let Some(military) = self.country_military(&tag).cloned()
            && refit_pending(self.military.armies.get_mut(&army_id).unwrap(), &military)
        {
            self.change_log.army(DirtyDomains::MILITARY, army_id, &tag);
        }
    }
}

fn refit_pending(army: &mut Army, military: &CountryMilitary) -> bool {
    let mut changed = false;
    for regiment in &mut army.regiments {
        if std::mem::take(&mut regiment.refit_pending) {
            let name = military.unit_name(regiment.kind);
            if regiment.unit != name {
                regiment.unit = name.to_owned();
                regiment.pips = military.unit(regiment.kind).map(UnitPips::from_unit);
                regiment.morale = 0;
                changed = true;
            }
        }
    }
    changed
}
