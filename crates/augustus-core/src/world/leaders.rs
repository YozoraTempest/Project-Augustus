// SPDX-License-Identifier: GPL-3.0-only

use crate::combat::CombatDice;
use crate::{DirtyDomains as D, Leader, LeaderError, MonarchPowerKind, PoliticsError, World};

const GENERAL_COST: u32 = 50;

impl World {
    pub(super) fn commission_wartime_general(&mut self, country: &str, date: crate::GameDate) {
        let army = self
            .army_rows()
            .values()
            .filter(|army| army.country == country && army.general.is_none() && army.strength() > 0)
            .filter(|army| {
                self.quote_general_assignment(country, army.id(), None)
                    .is_ok()
            })
            .max_by_key(|army| (army.strength(), std::cmp::Reverse(army.id())))
            .map(|army| army.id());
        let Some(army_id) = army else {
            return;
        };
        let available = |world: &World| {
            world
                .generals()
                .iter()
                .find(|&(&id, leader)| {
                    leader.country == country
                        && world
                            .quote_general_assignment(country, army_id, Some(id))
                            .is_ok()
                })
                .map(|(&id, _)| id)
        };
        if available(self).is_none()
            && !self
                .generals()
                .values()
                .any(|leader| leader.country == country)
        {
            let _ = self.execute(
                crate::Command::RecruitGeneral {
                    country: country.to_owned(),
                },
                date,
            );
        }
        if let Some(general) = available(self) {
            let _ = self.execute(
                crate::Command::AssignGeneral {
                    country: country.to_owned(),
                    army_id,
                    general: Some(general),
                },
                date,
            );
        }
    }

    pub fn generals(&self) -> &std::collections::BTreeMap<u32, Leader> {
        &self.military.generals
    }

    pub fn army_general(&self, id: u32) -> Option<&Leader> {
        self.generals().get(&self.army_rows().get(&id)?.general?)
    }

    pub fn free_leader_pool(&self, tag: &str) -> u32 {
        u32::try_from(self.country_flat(tag, crate::ModifierKey::FreeLeaderPool))
            .unwrap_or_default()
    }
    pub(super) fn leader_upkeep(&self, tag: &str) -> u32 {
        let count = self
            .generals()
            .values()
            .filter(|g| g.country == tag)
            .count() as u32;
        if count == 0 {
            0
        } else {
            count.saturating_sub(self.free_leader_pool(tag))
        }
    }
    pub fn quote_general(&self, country: &str) -> Result<u32, LeaderError> {
        let power = &self
            .country(country)
            .ok_or(PoliticsError::UnknownCountry)?
            .monarch_power;
        let mut power = power.clone();
        power.spend(MonarchPowerKind::Mil, GENERAL_COST)?;
        self.military
            .next_general_id
            .checked_add(1)
            .ok_or(LeaderError::Limit)?;
        Ok(GENERAL_COST)
    }

    pub(crate) fn recruit_general(&mut self, country: &str) -> Result<(), LeaderError> {
        let cost = self.quote_general(country)?;
        self.country_mut(country)
            .unwrap()
            .monarch_power
            .spend(MonarchPowerKind::Mil, cost)?;
        let tradition = self.traditions(country).map_or(0, |s| {
            (s.army.balance_micro / crate::tradition::MICRO_PER_POINT) as u8
        });
        self.create_general(country, tradition);
        Ok(())
    }

    pub(super) fn create_general(&mut self, country: &str, tradition: u8) {
        let id = self.military.next_general_id;
        let Some(next) = id.checked_add(1) else {
            return;
        };
        self.military.next_general_id = next;
        let mut pips = [0; 4];
        for _ in 0..(4 + tradition.min(100) / 25) {
            let roll = self.military.general_random.roll_to(10);
            let index = match roll {
                1..=3 => 0,
                4..=6 => 1,
                7..=9 => 2,
                _ => 3,
            };
            pips[index] = (pips[index] + 1).min(6);
        }
        self.military.generals.insert(
            id,
            Leader {
                country: country.to_owned(),
                fire: pips[0],
                shock: pips[1],
                maneuver: pips[2],
                siege: pips[3],
            },
        );
        self.change_log
            .country(D::MONARCH_PWR | D::MILITARY, country);
    }

    pub fn quote_general_assignment(
        &self,
        country: &str,
        army_id: u32,
        general: Option<u32>,
    ) -> Result<(), LeaderError> {
        let army = self
            .army_rows()
            .get(&army_id)
            .filter(|army| army.country == country)
            .ok_or(LeaderError::Army)?;
        if army.movement.is_some()
            || army.battle_id().is_some()
            || army.is_retreating()
            || army.is_exiled()
            || !self.province(army.province).is_some_and(|province| {
                province
                    .controller
                    .as_deref()
                    .is_some_and(|controller| !self.at_war(country, controller))
            })
        {
            return Err(LeaderError::Unavailable);
        }
        if let Some(id) = general {
            self.generals()
                .get(&id)
                .filter(|leader| leader.country == country)
                .ok_or(LeaderError::General)?;
            if self
                .all_armies()
                .any(|other| other.id() != army_id && other.general == Some(id))
            {
                return Err(LeaderError::Assigned);
            }
        }
        Ok(())
    }

    pub(crate) fn assign_general(
        &mut self,
        country: &str,
        army_id: u32,
        general: Option<u32>,
    ) -> Result<(), LeaderError> {
        self.quote_general_assignment(country, army_id, general)?;
        if self.army_rows()[&army_id].general != general {
            self.stop_drilling(army_id)
        }
        self.military.armies.get_mut(&army_id).unwrap().general = general;
        self.change_log.army(D::MILITARY, army_id, country);
        Ok(())
    }
}
