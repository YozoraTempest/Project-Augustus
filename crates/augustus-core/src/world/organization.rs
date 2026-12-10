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
        if count == 0 || count >= army.regiments.len() {
            return Err(ArmyOrganizationError::InvalidRegimentCount);
        }
        if self.military.next_army_id == u32::MAX {
            return Err(ArmyOrganizationError::ArmyLimit);
        }
        Ok(())
    }

    /// 按原有顺序拆出末尾的完整团，保留各团的兵种和实际兵力。
    pub fn split_army(
        &mut self,
        country: &str,
        id: u32,
        count: usize,
    ) -> Result<u32, ArmyOrganizationError> {
        self.quote_split_army(country, id, count)?;
        let army = self.military.armies.get_mut(&id).expect("core_text");
        let new_id = self.military.next_army_id;
        let new_army = Army {
            id: new_id,
            country: army.country.clone(),
            province: army.province,
            regiments: army.regiments.split_off(army.regiments.len() - count),
            movement: None,
            battle_id: None,
            retreating: false,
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
        if target_id == 0 {
            if right_indices.len() == total {
                return Ok((0, source_id, false));
            }
            if self.military.next_army_id == u32::MAX {
                return Err(ArmyOrganizationError::ArmyLimit);
            }
        }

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
        let right_id = if target_id == 0 {
            let source = &armies[&source_id];
            let id = self.military.next_army_id;
            let new_army = Army {
                id,
                country: source.country.clone(),
                regiments: right,
                movement: None,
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
            .armies()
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
mod tests {
    use super::*;
    use crate::{
        DirtyDomains, Regiment, Simulation, UnitKind,
        debug::{
            protocol::SessionEvents,
            tests::{date, world},
        },
    };
    use serde_json::json;

    #[test]
    fn split_army_preserves_exile_on_both_armies() {
        let mut world = world();
        world.military_rules.starting_army_size = Money::ONE;
        world.spawn_starting_armies();
        let source = world
            .military
            .armies
            .values_mut()
            .find(|army| army.country == "AAA")
            .unwrap();
        let infantry = Regiment::fresh(UnitKind::Infantry, 700);
        let cavalry = Regiment::fresh(UnitKind::Cavalry, 550);
        source.province = 2;
        source.exiled = true;
        source.regiments = vec![infantry.clone(), cavalry.clone()];
        let source_id = source.id();

        let new_id = world.split_army("AAA", source_id, 1).unwrap();
        let left = &world.armies()[&source_id];
        let right = &world.armies()[&new_id];
        assert!(left.is_exiled());
        assert!(right.is_exiled());
        assert_eq!(left.regiments, [infantry]);
        assert_eq!(right.regiments, [cavalry]);
    }

    #[test]
    fn reorganize_army_preserves_regiments_and_only_creates_nonempty_armies() {
        let mut world = world();
        world.military_rules.starting_army_size = Money::ONE;
        world.spawn_starting_armies();
        let source_id = world
            .armies()
            .values()
            .find(|army| army.country == "AAA")
            .unwrap()
            .id();
        let regiments = [
            Regiment::fresh(UnitKind::Infantry, 700),
            Regiment::fresh(UnitKind::Cavalry, 550),
            Regiment::fresh(UnitKind::Infantry, 800),
            Regiment::fresh(UnitKind::Cavalry, 900),
        ];
        let source = world.military.armies.get_mut(&source_id).unwrap();
        source.regiments = regiments.to_vec();
        let original = world.armies().clone();
        let new_id = world.military.next_army_id;
        let revision = world.change_log().revision;
        let simulation = Simulation::new(date());
        let mut events = SessionEvents::default();
        let mut execute = |world: &mut World, player: &str, indices: &[i64]| {
            let args = json!({"source_id": source_id, "right_indices": indices});
            events
                .execute(
                    world,
                    &simulation,
                    Some(player),
                    "reorganize_army",
                    args.as_object().unwrap(),
                )
                .map(|reply| reply.data)
                .map_err(|error| error.code)
        };

        assert_eq!(
            execute(&mut world, "AAA", &[]),
            Ok(json!({"army_id": 0, "left_army_id": source_id, "changed": false}))
        );
        assert_eq!(
            execute(&mut world, "AAA", &[3, 2, 1, 0]),
            Ok(json!({"army_id": source_id, "left_army_id": 0, "changed": false}))
        );
        for indices in [&[0, 4][..], &[3, 3, 1, 0]] {
            assert_eq!(
                execute(&mut world, "AAA", indices),
                Err("organization.invalid_regiment_indices")
            );
        }
        assert_eq!(
            execute(&mut world, "AAA", &[-1]),
            Err("command.invalid_argument")
        );
        assert_eq!(
            execute(&mut world, "BBB", &[0]),
            Err("organization.not_player_army")
        );
        world
            .military
            .armies
            .get_mut(&source_id)
            .unwrap()
            .retreating = true;
        assert_eq!(
            execute(&mut world, "AAA", &[0]),
            Err("organization.army_moving")
        );
        world
            .military
            .armies
            .get_mut(&source_id)
            .unwrap()
            .retreating = false;
        assert_eq!(world.armies(), &original);
        assert_eq!(world.military.next_army_id, new_id);
        assert_eq!(world.change_log().revision, revision);

        assert_eq!(
            execute(&mut world, "AAA", &[3, 0]),
            Ok(json!({"army_id": new_id, "left_army_id": source_id, "changed": true}))
        );
        let left = &world.armies()[&source_id];
        let right = &world.armies()[&new_id];
        assert_eq!(left.regiments, [regiments[1].clone(), regiments[2].clone()]);
        assert_eq!(
            right.regiments,
            [regiments[0].clone(), regiments[3].clone()]
        );
        assert_eq!(right.province, left.province);
        assert_eq!(right.country, left.country);
        assert_eq!(world.change_log().domains, DirtyDomains::MILITARY);
        assert_eq!(
            world.change_log().armies,
            BTreeSet::from([source_id, new_id])
        );
    }

    #[test]
    fn reorganize_army_transfers_between_existing_armies_and_removes_empty_side() {
        let mut world = world();
        world.military_rules.starting_army_size = Money::ONE;
        world.spawn_starting_armies();
        let source_id = world
            .armies()
            .values()
            .find(|army| army.country == "AAA")
            .unwrap()
            .id();
        let enemy_id = world
            .armies()
            .values()
            .find(|army| army.country == "BBB")
            .unwrap()
            .id();
        let mut regiments = [
            Regiment::fresh(UnitKind::Infantry, 700),
            Regiment::fresh(UnitKind::Cavalry, 550),
            Regiment::fresh(UnitKind::Infantry, 800),
            Regiment::fresh(UnitKind::Infantry, 900),
        ];
        regiments[1].morale = 1234;
        regiments[1].unit = "test_cavalry".into();
        let source = world.military.armies.get_mut(&source_id).unwrap();
        source.regiments = regiments.to_vec();
        source.exiled = true;
        let province = source.province;
        let target_id = world.split_army("AAA", source_id, 2).unwrap();
        world.military.armies.get_mut(&target_id).unwrap().exiled = false;
        let original = world.armies().clone();
        let next_id = world.military.next_army_id;
        let revision = world.change_log().revision;
        let simulation = Simulation::new(date());
        let mut events = SessionEvents::default();
        let mut execute = |world: &mut World, target: u32, indices: &[u32]| {
            let args =
                json!({"source_id": source_id, "target_id": target, "right_indices": indices});
            events
                .execute(
                    world,
                    &simulation,
                    Some("AAA"),
                    "reorganize_army",
                    args.as_object().unwrap(),
                )
                .map(|reply| reply.data)
                .map_err(|error| error.code)
        };

        assert_eq!(
            execute(&mut world, target_id, &[3, 2]),
            Ok(json!({"army_id": target_id, "left_army_id": source_id, "changed": false}))
        );
        for (target, indices, code) in [
            (source_id, &[][..], "organization.duplicate_army"),
            (enemy_id, &[][..], "organization.not_player_army"),
            (
                target_id,
                &[0, 0][..],
                "organization.invalid_regiment_indices",
            ),
            (target_id, &[4][..], "organization.invalid_regiment_indices"),
        ] {
            assert_eq!(execute(&mut world, target, indices), Err(code));
        }
        world.military.armies.get_mut(&target_id).unwrap().province = province + 1;
        assert_eq!(
            execute(&mut world, target_id, &[0]),
            Err("organization.different_province")
        );
        world.military.armies.get_mut(&target_id).unwrap().province = province;
        world
            .military
            .armies
            .get_mut(&target_id)
            .unwrap()
            .retreating = true;
        assert_eq!(
            execute(&mut world, target_id, &[0]),
            Err("organization.army_moving")
        );
        world
            .military
            .armies
            .get_mut(&target_id)
            .unwrap()
            .retreating = false;
        assert_eq!(world.armies(), &original);
        assert_eq!(world.change_log().revision, revision);

        assert_eq!(
            execute(&mut world, target_id, &[3, 1]),
            Ok(json!({"army_id": target_id, "left_army_id": source_id, "changed": true}))
        );
        let left = &world.armies()[&source_id];
        let right = &world.armies()[&target_id];
        assert_eq!(left.regiments, [regiments[0].clone(), regiments[2].clone()]);
        assert_eq!(
            right.regiments,
            [regiments[1].clone(), regiments[3].clone()]
        );
        assert!(left.is_exiled());
        assert!(!right.is_exiled());
        let combined = [left.regiments.clone(), right.regiments.clone()].concat();
        let changed_ids = BTreeSet::from([source_id, target_id]);
        let changes = world.take_change_log();
        assert_eq!(changes.domains, DirtyDomains::MILITARY);
        assert_eq!(changes.armies, changed_ids);

        for (indices, left, right) in [(&[][..], source_id, 0), (&[0, 1, 2, 3][..], 0, target_id)] {
            let mut world = world.clone();
            assert_eq!(
                execute(&mut world, target_id, indices),
                Ok(json!({"army_id": right, "left_army_id": left, "changed": true}))
            );
            let (survivor, removed) = if left == 0 {
                (right, source_id)
            } else {
                (left, target_id)
            };
            assert_eq!(world.armies()[&survivor].regiments, combined);
            assert!(!world.armies().contains_key(&removed));
            assert_eq!(world.change_log().armies, changed_ids);
            assert_eq!(world.military.next_army_id, next_id);
        }
    }
}
