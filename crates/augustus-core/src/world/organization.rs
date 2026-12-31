// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use crate::{Army, ArmyDisbandQuote, ArmyOrganizationError, Money};

use super::World;

impl World {
    pub fn quote_disband_army(
        &self,
        country: &str,
        id: u32,
    ) -> Result<ArmyDisbandQuote, ArmyOrganizationError> {
        let army = self.stationary_army(country, id)?;
        let before = self.country_army_cost(country, None);
        let after = self.country_army_cost(country, Some(id));
        Ok(ArmyDisbandQuote {
            regiment_count: army.regiments.len(),
            strength: army.strength(),
            // 超编时减少一团还会降低其余部队的系数，所以按全国年费差额折成月费。
            monthly_maintenance: (before.total_annual() - after.total_annual()) / Money::from(12),
            // 基础规则不返还人力；原版返还能力依赖尚未实现的陆军职业度。
            manpower_returned: 0,
        })
    }

    pub fn disband_army(
        &mut self,
        country: &str,
        id: u32,
    ) -> Result<ArmyDisbandQuote, ArmyOrganizationError> {
        let quote = self.quote_disband_army(country, id)?;
        self.end_mercenary(id);
        // 只移除选定军队；已支付的费用和人力、独立的招募项目均保持原状态。
        self.military.armies.remove(&id).expect("core_text");
        Ok(quote)
    }

    /// 目标军队保留编号；所有参与军队通过检查后才开始转移部队。
    pub fn merge_armies(
        &mut self,
        country: &str,
        target: u32,
        sources: &[u32],
    ) -> Result<(), ArmyOrganizationError> {
        if self.is_mercenary_army(target) || sources.iter().any(|&id| self.is_mercenary_army(id)) {
            return Err(ArmyOrganizationError::Mercenary);
        }
        let province = self.stationary_army(country, target)?.province;
        if sources.is_empty() {
            return Err(ArmyOrganizationError::NothingToMerge);
        }
        let mut ids = BTreeSet::from([target]);
        for &id in sources {
            if !ids.insert(id) {
                return Err(ArmyOrganizationError::DuplicateArmy);
            }
            if self.stationary_army(country, id)?.province != province {
                return Err(ArmyOrganizationError::DifferentProvince);
            }
        }
        self.stop_drilling(target);
        for id in sources {
            let source = self.military.armies.remove(id).expect("core_text");
            let target = self.military.armies.get_mut(&target).expect("core_text");
            target.general = target.general.or(source.general);
            target.regiments.extend(source.regiments);
        }
        Ok(())
    }

    pub fn quote_split_army(
        &self,
        country: &str,
        id: u32,
        count: usize,
    ) -> Result<(), ArmyOrganizationError> {
        let army = self.stationary_army(country, id)?;
        if self.is_mercenary_army(id) {
            return Err(ArmyOrganizationError::Mercenary);
        }
        if count == 0 || count >= army.regiments.len() {
            return Err(ArmyOrganizationError::InvalidRegimentCount);
        }
        if self.military.next_army_id == u32::MAX {
            return Err(ArmyOrganizationError::ArmyLimit);
        }
        Ok(())
    }

    /// Moves `count` whole regiments to a new army and returns its ID.
    /// The source must be stationary, owned by `country`, and keep at least one regiment.
    /// Allocate by unit category at per-mille precision, then fill remaining slots in type order.
    pub fn split_army(
        &mut self,
        country: &str,
        id: u32,
        count: usize,
    ) -> Result<u32, ArmyOrganizationError> {
        self.quote_split_army(country, id, count)?;
        let country_number = self.available_army_numbers(country).next().unwrap();
        self.stop_drilling(id);
        let army = self.military.armies.get_mut(&id).expect("core_text");
        let new_id = self.military.next_army_id;
        let ratio = count * 1_000 / army.regiments.len();
        let mut totals = [0; crate::UnitKind::ALL.len()];
        for regiment in &army.regiments {
            totals[regiment.kind as usize] += 1;
        }
        let mut quotas = totals.map(|total| total * ratio / 1_000);
        let mut remaining = count - quotas.iter().sum::<usize>();
        for (quota, total) in quotas.iter_mut().zip(totals) {
            let extra = remaining.min(total - *quota);
            *quota += extra;
            remaining -= extra;
        }
        let regiments = army
            .regiments
            .extract_if(.., |regiment| {
                let quota = &mut quotas[regiment.kind as usize];
                if *quota == 0 {
                    return false;
                }
                *quota -= 1;
                true
            })
            .collect();
        let new_army = Army {
            id: new_id,
            country: army.country.clone(),
            country_number,
            home_province: army.province,
            province: army.province,
            regiments,
            movement: None,
            battle_id: None,
            retreating: false,
            landing: None,
            retreat_shattered: Some(false),
            exiled: army.exiled,
            retreat_previous: army.retreat_previous,
            retreat_return: army.retreat_return,
            general: None,
        };
        // 招募和拆分共用编号序列，已预留给招募的编号不会被重新分配。
        self.military.next_army_id += 1;
        self.military.armies.insert(new_id, new_army);
        Ok(new_id)
    }

    /// 按源军队、目标军队的顺序合并团索引，再按 `right_indices` 分到右侧。
    ///
    /// `country` 拥有参与编组的同省驻军；团索引从 0 开始，不可重复。
    /// `target_id` 为 0 时从单军拆编。返回左、右军队编号及编制是否变动；
    /// 空侧编号为 0，单军全部划到右侧时沿用原编号。
    pub fn reorganize_army(
        &mut self,
        country: &str,
        source_id: u32,
        target_id: u32,
        right_indices: &[u32],
    ) -> Result<(u32, u32, bool), ArmyOrganizationError> {
        if self.is_mercenary_army(source_id) || self.is_mercenary_army(target_id) {
            return Err(ArmyOrganizationError::Mercenary);
        }
        let source = self.stationary_army(country, source_id)?;
        let source_len = source.regiments.len();
        let target_len = if target_id == 0 {
            0
        } else {
            if target_id == source_id {
                return Err(ArmyOrganizationError::DuplicateArmy);
            }
            let target = self.stationary_army(country, target_id)?;
            if target.province != source.province {
                return Err(ArmyOrganizationError::DifferentProvince);
            }
            target.regiments.len()
        };
        let total = source_len + target_len;
        let mut selected = vec![false; total];
        for &index in right_indices {
            let right = selected
                .get_mut(index as usize)
                .ok_or(ArmyOrganizationError::InvalidRegimentIndices)?;
            if std::mem::replace(right, true) {
                return Err(ArmyOrganizationError::InvalidRegimentIndices);
            }
        }
        if right_indices.len() == target_len && selected[source_len..].iter().all(|&right| right) {
            return Ok((source_id, target_id, false));
        }
        let new_number = if target_id == 0 {
            if right_indices.len() == total {
                return Ok((0, source_id, false));
            }
            if self.military.next_army_id == u32::MAX {
                return Err(ArmyOrganizationError::ArmyLimit);
            }
            self.available_army_numbers(country).next()
        } else {
            None
        };

        self.stop_drilling(source_id);
        self.stop_drilling(target_id);
        let armies = &mut self.military.armies;
        let source_regiments = std::mem::take(&mut armies.get_mut(&source_id).unwrap().regiments);
        let target_regiments = if target_id == 0 {
            Vec::new()
        } else {
            std::mem::take(&mut armies.get_mut(&target_id).unwrap().regiments)
        };
        let mut left = Vec::with_capacity(total - right_indices.len());
        let mut right = Vec::with_capacity(right_indices.len());
        for (regiment, move_right) in source_regiments
            .into_iter()
            .chain(target_regiments)
            .zip(selected)
        {
            if move_right {
                right.push(regiment);
            } else {
                left.push(regiment);
            }
        }
        let left_id = if left.is_empty() {
            armies.remove(&source_id);
            0
        } else {
            armies.get_mut(&source_id).unwrap().regiments = left;
            source_id
        };
        let right_id = if let Some(country_number) = new_number {
            let source = &armies[&source_id];
            let id = self.military.next_army_id;
            let new_army = Army {
                id,
                country: source.country.clone(),
                country_number,
                home_province: source.province,
                regiments: right,
                movement: None,
                general: None,
                ..*source
            };
            self.military.next_army_id += 1;
            armies.insert(id, new_army);
            id
        } else if right.is_empty() {
            armies.remove(&target_id);
            0
        } else {
            armies.get_mut(&target_id).unwrap().regiments = right;
            target_id
        };
        Ok((left_id, right_id, true))
    }

    fn stationary_army(&self, country: &str, id: u32) -> Result<&Army, ArmyOrganizationError> {
        if self.country(country).is_none() {
            return Err(ArmyOrganizationError::UnknownCountry);
        }
        let army = self
            .army_rows()
            .get(&id)
            .ok_or(ArmyOrganizationError::UnknownArmy)?;
        if army.country != country {
            return Err(ArmyOrganizationError::NotPlayerArmy);
        }
        if army.battle_id().is_some() {
            return Err(ArmyOrganizationError::InBattle);
        }
        if army.movement.is_some() || army.is_retreating() {
            return Err(ArmyOrganizationError::ArmyMoving);
        }
        Ok(army)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/organization.rs"]
mod tests;
