// SPDX-License-Identifier: GPL-3.0-only

use crate::combat::CombatDice;
use crate::{
    DirtyDomains as D, GameDate, Leader, LeaderError, LeaderKind, MonarchPowerKind, PoliticsError,
    World,
};
use std::cmp::Reverse;
use std::collections::BTreeSet;

mod officers;

impl World {
    pub(super) fn valid_leader(&self, leader: &Leader, date: GameDate) -> bool {
        self.country(&leader.country).is_some()
            && [leader.fire, leader.shock, leader.maneuver, leader.siege]
                .into_iter()
                .all(|pip| pip <= self.military_rules.leader_max_pips)
            && leader.history.as_ref().is_none_or(|history| {
                !history.name.trim().is_empty()
                    && matches!(history.court_role.as_deref(), None | Some("ruler" | "heir"))
                    && history.since.is_none_or(|start| start <= date)
                    && history.until.is_none_or(|end| date < end)
            })
    }

    /// 按 `leaders` 的输入顺序为开局日 `date` 在役的将领编号，空缺不足时保留待命将领。
    /// 在陆军与舰队生成后调用一次；任期含起始日，不含离任日。
    pub fn install_opening_leaders(&mut self, leaders: Vec<Leader>, date: GameDate) {
        let mut naval = Vec::new();
        for leader in leaders {
            if !self.valid_leader(&leader, date) {
                continue;
            }
            let id = self.military.next_general_id;
            let Some(next) = id.checked_add(1) else {
                break;
            };
            self.military.next_general_id = next;
            let tag = &leader.country;
            if leader.is_naval() {
                naval.push(id);
            } else if let Some(army) = self.largest_uncommanded_army(tag) {
                self.military.armies.get_mut(&army).unwrap().general = Some(id);
                self.change_log.army(D::MILITARY, army, tag);
            }
            self.change_log.country(D::MILITARY | D::MONARCH_PWR, tag);
            self.military.generals.insert(id, leader);
        }
        // 先让探险家挑选符合探索编制的舰队，同类将领仍按入册顺序任职。
        naval.sort_by_key(|id| self.generals()[id].kind() != LeaderKind::Explorer);
        for id in naval {
            let leader = &self.generals()[&id];
            let explorer = leader.kind() == LeaderKind::Explorer;
            let fleet = self
                .fleets()
                .iter()
                .filter(|&(&key, f)| {
                    f.country == leader.country
                        && f.admiral.is_none()
                        && !f.explorer
                        && !f.ships.is_empty()
                        && f.movement.is_none()
                        && !f.retreating
                        && !self.fleet_engaged(key)
                })
                .min_by_key(|&(&key, f)| (explorer && !self.exploration_ready(f), key))
                .map(|(&key, _)| key);
            if let Some(key) = fleet {
                let row = self.naval.fleets.get_mut(&key).unwrap();
                row.admiral = Some(id);
                row.explorer = explorer;
                if explorer {
                    self.remember_fleet_arrival(key);
                }
            }
        }
    }

    pub(crate) fn expire_leaders(&mut self, date: GameDate) {
        let expired: BTreeSet<_> = self
            .generals()
            .iter()
            .filter_map(|(&id, leader)| {
                let history = leader.history.as_ref()?;
                let absent = match history.court_role.as_deref() {
                    Some("heir") => self.country(&leader.country)?.heir.is_none(),
                    Some("ruler") => self.country(&leader.country)?.monarch.is_none(),
                    _ => false,
                };
                (absent || history.until.is_some_and(|end| end <= date)).then_some(id)
            })
            .collect();
        self.retire_officers(expired);
    }

    /// 在国家 `tag` 完成换君后调用；前君卸任，已离开储位并继位的将领保留原部队。
    pub(crate) fn succeed_court_officers(&mut self, tag: &str) {
        let mut retired = BTreeSet::new();
        let mut promoted = None;
        for (&id, leader) in self.generals().iter().filter(|(_, leader)| leader.country == tag) {
            match leader.court_role() {
                Some("ruler") => {
                    retired.insert(id);
                }
                Some("heir") if self.country(tag).is_some_and(|c| c.heir.is_none() && c.monarch.is_some()) => {
                    promoted = Some(id);
                }
                _ => {}
            }
        }
        self.retire_officers(retired);
        if let Some(id) = promoted {
            let leader = self.military.generals.get_mut(&id).unwrap();
            leader.history.as_mut().unwrap().court_role = Some("ruler".into());
            self.change_log.country(D::MILITARY, tag);
        }
    }

    fn retire_officers(&mut self, expired: BTreeSet<u32>) {
        if expired.is_empty() {
            return;
        }
        for id in &expired {
            let leader = self.military.generals.remove(id).unwrap();
            self.change_log
                .country(D::MILITARY | D::MONARCH_PWR, &leader.country);
        }
        let retired = |id: Option<u32>| id.is_some_and(|key| expired.contains(&key));
        let armies: Vec<_> = self
            .army_rows()
            .values()
            .filter(|army| retired(army.general))
            .map(|army| army.id())
            .collect();
        for id in armies {
            self.stop_drilling(id);
            let army = self.military.armies.get_mut(&id).unwrap();
            army.general = None;
            self.change_log.army(D::MILITARY, id, &army.country);
        }
        if !self.fleets().values().any(|f| retired(f.admiral))
            && !self.naval.cargo.values().any(|units| units.values().any(|a| retired(a.general)))
        {
            return;
        }
        let naval = &mut *self.naval;
        for fleet in naval.fleets.values_mut().filter(|f| retired(f.admiral)) {
            fleet.admiral = None;
            fleet.explorer = false;
        }
        for army in naval.cargo.values_mut().flat_map(|units| units.values_mut()) {
            if retired(army.general) {
                army.general = None;
                self.change_log.army(D::MILITARY, army.id(), &army.country);
            }
        }
    }

    fn largest_uncommanded_army(&self, country: &str) -> Option<u32> {
        self.army_rows()
            .values()
            .filter(|army| army.country == country && army.general.is_none() && army.strength() > 0)
            .filter(|army| self.quote_general_assignment(country, army.id(), None).is_ok())
            .max_by_key(|army| (army.strength(), Reverse(army.id())))
            .map(|army| army.id())
    }

    pub(super) fn commission_wartime_general(&mut self, country: &str, date: GameDate) {
        let Some(army_id) = self.largest_uncommanded_army(country) else {
            return;
        };
        let available = |world: &World| {
            world
                .generals()
                .iter()
                .find(|&(&id, leader)| {
                    leader.country == country
                        && !leader.is_naval()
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
                .any(|leader| leader.country == country && !leader.is_naval())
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

    pub fn quote_general(&self, country: &str) -> Result<u32, LeaderError> {
        self.quote_recruit_officer(country, LeaderKind::General)
    }

    pub(crate) fn recruit_general(&mut self, country: &str) -> Result<(), LeaderError> {
        self.commission_officer(country, LeaderKind::General, None)
    }

    pub(super) fn create_general(&mut self, country: &str, tradition: u8) {
        self.create_officer(country, tradition, None);
    }

    fn create_officer(
        &mut self,
        country: &str,
        tradition: u8,
        history: Option<crate::LeaderHistory>,
    ) {
        let id = self.military.next_general_id;
        let Some(next) = id.checked_add(1) else {
            return;
        };
        self.military.next_general_id = next;
        let kind = history.as_ref().map_or(LeaderKind::General, |h| h.kind);
        let rules = &self.military_rules.officers;
        let power = match kind {
            LeaderKind::Explorer | LeaderKind::Conquistador => rules.explorer_power,
            _ => rules.regular_power,
        };
        let cap = self.military_rules.leader_max_pips;
        let rolls = crate::Money::from(4 + tradition.min(100) / 25) * power;
        let rolls = u32::try_from(rolls.round()).unwrap_or_default()
            .max(rules.minimum_pips)
            .min(u32::from(cap) * 4);
        let mut pips = [0u8; 4];
        for _ in 0..rolls {
            let roll = self.military.general_random.roll_to(10);
            let mut index = match roll {
                1..=3 => 0,
                4..=6 => 1,
                7..=9 => 2,
                _ => 3,
            };
            while pips[index] == cap {
                index = (index + 1) % 4;
            }
            pips[index] += 1;
        }
        self.military.generals.insert(
            id,
            Leader {
                country: country.to_owned(),
                fire: pips[0],
                shock: pips[1],
                maneuver: pips[2],
                siege: pips[3],
                history,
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
                .filter(|leader| leader.country == country && !leader.is_naval())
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

#[cfg(test)]
#[path = "../../tests/unit/world/leaders.rs"]
mod tests;
