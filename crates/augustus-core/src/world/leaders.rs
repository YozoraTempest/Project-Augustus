// SPDX-License-Identifier: GPL-3.0-only

mod traits;
use crate::combat::CombatDice;
use crate::{
    Command, DirtyDomains as D, GameDate, Leader, LeaderError, LeaderKind, MonarchPowerKind, Money,
    PoliticsError, World,
};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

mod officers;
pub use traits::*;

pub const LEADER_COST: u32 = 50;

impl World {
    pub(super) fn valid_leader(&self, leader: &Leader, date: GameDate) -> bool {
        self.country(&leader.country).is_some()
            && leader.is_admiral == leader.is_naval()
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
        for mut leader in leaders {
            leader.is_admiral = leader.is_naval();
            if let Some(personality) = leader.history.as_ref().and_then(|h| h.personality.as_ref())
                && self
                    .script_catalog
                    .leader_traits
                    .entries
                    .contains_key(personality)
            {
                leader.personality = Some(personality.clone());
            }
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
            } else if let Some(army) = self.largest_uncommanded_army(tag, self.army_rows().values())
            {
                self.military.armies.get_mut(&army).unwrap().general = Some(id);
                self.change_log.army(D::MILITARY, army, tag);
            }
            self.change_log
                .country(D::MILITARY | D::LEADERS | D::MONARCH_PWR, tag);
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
        for (&id, leader) in self
            .generals()
            .iter()
            .filter(|(_, leader)| leader.country == tag)
        {
            match leader.court_role() {
                Some("ruler") => {
                    retired.insert(id);
                }
                Some("heir")
                    if self
                        .country(tag)
                        .is_some_and(|c| c.heir.is_none() && c.monarch.is_some()) =>
                {
                    promoted = Some(id);
                }
                _ => {}
            }
        }
        self.retire_officers(retired);
        if let Some(id) = promoted {
            let leader = self.military.generals.get_mut(&id).unwrap();
            leader.history.as_mut().unwrap().court_role = Some("ruler".into());
            self.change_log.country(D::MILITARY | D::LEADERS, tag);
        }
    }

    fn retire_officers(&mut self, expired: BTreeSet<u32>) {
        if expired.is_empty() {
            return;
        }
        for id in &expired {
            let leader = self.military.generals.remove(id).unwrap();
            self.change_log
                .country(D::MILITARY | D::LEADERS | D::MONARCH_PWR, &leader.country);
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
            && !self
                .naval
                .cargo
                .values()
                .any(|units| units.values().any(|a| retired(a.general)))
        {
            return;
        }
        let naval = &mut *self.naval;
        for fleet in naval.fleets.values_mut().filter(|f| retired(f.admiral)) {
            fleet.admiral = None;
            fleet.explorer = false;
            self.change_log
                .country(D::BLOCKADES | D::TRADE, &fleet.country);
        }
        for army in naval
            .cargo
            .values_mut()
            .flat_map(|units| units.values_mut())
        {
            if retired(army.general) {
                army.general = None;
                self.change_log.army(D::MILITARY, army.id(), &army.country);
            }
        }
    }

    fn largest_uncommanded_army<'a>(
        &self,
        country: &str,
        armies: impl Iterator<Item = &'a crate::Army>,
    ) -> Option<u32> {
        armies
            .filter(|army| army.country == country && army.general.is_none() && army.strength() > 0)
            .filter(|army| {
                self.quote_general_assignment(country, army.id(), None)
                    .is_ok()
            })
            .max_by_key(|army| (army.strength(), Reverse(army.id())))
            .map(|army| army.id())
    }

    /// 返回本次征将是否可能运行了跨国脚本。指派已有将领不触发征将钩子。
    pub(super) fn commission_wartime_general(
        &mut self,
        country: &str,
        date: GameDate,
        army_ids: &[u32],
    ) -> bool {
        let armies = army_ids.iter().map(|id| &self.army_rows()[id]);
        let Some(army_id) = self.largest_uncommanded_army(country, armies) else {
            return false;
        };
        let available = |world: &World| {
            world
                .generals()
                .iter()
                .filter(|&(&id, leader)| {
                    leader.country == country
                        && !leader.is_naval()
                        && world
                            .quote_general_assignment(country, army_id, Some(id))
                            .is_ok()
                })
                .max_by_key(|&(&id, l)| {
                    let army = &world.army_rows()[&army_id];
                    let fit: i64 = army
                        .regiments
                        .iter()
                        .map(|r| {
                            world.leader_rate(
                                Some(id),
                                ["infantry_power", "cavalry_power", "artillery_power"]
                                    [r.kind as usize],
                            )
                        })
                        .sum();
                    (
                        fit,
                        u16::from(l.fire) + u16::from(l.shock),
                        l.maneuver,
                        std::cmp::Reverse(id),
                    )
                })
                .map(|(&id, _)| id)
        };
        let mut candidate = available(self);
        let mut scripted = false;
        if candidate.is_none()
            && !self.generals().iter().any(|(&id, leader)| {
                !leader.is_admiral && leader.country == country && !self.is_mercenary_general(id)
            })
        {
            let has_hook = self.has_hook(crate::script::OnAction::LeaderRecruited);
            scripted = self
                .execute(
                    crate::Command::RecruitGeneral {
                        country: country.to_owned(),
                    },
                    date,
                )
                .is_ok()
                && has_hook;
            candidate = available(self);
        }
        if let Some(general) = candidate {
            let _ = self.execute(
                crate::Command::AssignGeneral {
                    country: country.to_owned(),
                    army_id,
                    general: Some(general),
                },
                date,
            );
        }
        scripted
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

    pub fn quote_admiral(&self, country: &str) -> Result<u32, LeaderError> {
        self.quote_recruit_officer(country, LeaderKind::Admiral)
    }

    pub(crate) fn recruit_leader(
        &mut self,
        country: &str,
        admiral: bool,
        date: GameDate,
    ) -> Result<(), LeaderError> {
        let kind = if admiral {
            LeaderKind::Admiral
        } else {
            LeaderKind::General
        };
        self.recruit_officer(country, kind, date)
    }

    #[cfg(test)]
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
        let rolls = u32::try_from(rolls.round())
            .unwrap_or_default()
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
        self.add_officer_pips(country, kind, &mut pips, cap);
        self.military.generals.insert(
            id,
            Leader {
                is_admiral: kind.is_naval(),
                personality: None,
                commissioned: history
                    .as_ref()
                    .filter(|h| h.kind.is_naval())
                    .and_then(|h| h.since),
                country: country.to_owned(),
                fire: pips[0],
                shock: pips[1],
                maneuver: pips[2],
                siege: pips[3],
                history,
            },
        );
        self.change_log
            .country(D::MONARCH_PWR | D::MILITARY | D::LEADERS, country);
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
        if self.is_mercenary_army(army_id)
            || army.movement.is_some()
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
            if self.is_mercenary_general(id) {
                return Err(LeaderError::Assigned);
            }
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
        let max = self.army_morale_milli(army_id);
        for regiment in &mut self.military.armies.get_mut(&army_id).unwrap().regiments {
            regiment.morale = regiment.effective_morale(max).min(max);
        }
        self.change_log
            .army(D::MILITARY | D::LEADERS, army_id, country);
        Ok(())
    }
}

impl World {
    pub(crate) fn dismiss_admiral(&mut self, country: &str, id: u32) -> Result<(), LeaderError> {
        self.generals()
            .get(&id)
            .filter(|l| l.country == country && l.is_admiral)
            .ok_or(LeaderError::General)?;
        if let Some((&fleet, _)) = self.fleets().iter().find(|(_, f)| f.admiral == Some(id)) {
            self.quote_admiral_assignment(country, fleet, None)?;
        }
        self.remove_admiral(id);
        Ok(())
    }
    fn remove_admiral(&mut self, id: u32) {
        if let Some(l) = self.military.generals.remove(&id) {
            for f in self
                .naval
                .fleets
                .values_mut()
                .filter(|f| f.admiral == Some(id))
            {
                f.admiral = None;
                f.explorer = false;
            }
            self.change_log.country(
                D::MILITARY | D::LEADERS | D::BLOCKADES | D::TRADE | D::MONARCH_PWR,
                &l.country,
            );
        }
    }
    pub(super) fn retire_admirals(&mut self, date: GameDate) {
        if date.month() != 1 {
            return;
        }
        // Annual mortality grows with completed service after five years.
        let officers: Vec<_> = self
            .generals()
            .iter()
            .filter(|(_, l)| l.is_admiral)
            .filter_map(|(&id, l)| {
                let years = date.year().saturating_sub(l.commissioned?.year());
                (years > 5).then_some((id, years))
            })
            .collect();
        for (id, years) in officers {
            if self.military.general_random.roll_to(200) <= (years - 5) as u32 {
                self.remove_admiral(id);
            }
        }
    }
    pub(super) fn direct_admirals(&mut self, humans: &[&str], date: GameDate) {
        // 按国归集空缺舰号，国家和舰队均沿用原编号顺序。轮到本国时再检查港口和交战。
        let mut pending = BTreeMap::<String, Vec<u32>>::new();
        for (&id, fleet) in self.fleets() {
            if fleet.admiral.is_none() && !humans.contains(&fleet.country.as_str()) {
                pending.entry(fleet.country.clone()).or_default().push(id);
            }
        }
        while let Some((country, ids)) = pending.pop_first() {
            let Some(fleet_id) = ids
                .into_iter()
                .filter(|&id| self.quote_admiral_assignment(&country, id, None).is_ok())
                .max_by_key(|id| self.fleets()[id].ships.len())
            else {
                continue;
            };
            if !self
                .generals()
                .values()
                .any(|l| l.country == country && l.is_admiral)
                && self.wars_of(&country).next().is_some()
            {
                let recruited = self.execute(
                    Command::RecruitAdmiral {
                        country: country.clone(),
                    },
                    date,
                );
                // 招募可触发跨国脚本。保持本轮国家名单不变，只重取尚未处理国家的空缺。
                // AssignAdmiral 只改变本国舰队的指派和视野，不会改变后续国家的名单。
                if recruited.is_ok() && !pending.is_empty() {
                    for ids in pending.values_mut() {
                        ids.clear();
                    }
                    for (&id, fleet) in self.fleets() {
                        if fleet.admiral.is_none()
                            && let Some(ids) = pending.get_mut(&fleet.country)
                        {
                            ids.push(id);
                        }
                    }
                }
            }
            let fleet = &self.fleets()[&fleet_id];
            let best = self
                .generals()
                .iter()
                .filter(|&(&id, l)| {
                    l.is_admiral
                        && l.country == country
                        && self
                            .quote_admiral_assignment(&country, fleet_id, Some(id))
                            .is_ok()
                })
                .max_by_key(|&(&id, l)| {
                    let fit = if fleet.mission.is_some() {
                        self.leader_rate(Some(id), "global_ship_trade_power")
                    } else {
                        self.leader_rate(Some(id), "ship_durability")
                            + fleet
                                .ships
                                .values()
                                .filter_map(|model| self.ship_definition(model))
                                .map(|s| {
                                    self.leader_rate(
                                        Some(id),
                                        match s.kind {
                                            crate::ShipKind::Heavy => "heavy_ship_power",
                                            crate::ShipKind::Galley => "galley_power",
                                            _ => "number_of_cannons_modifier",
                                        },
                                    )
                                })
                                .sum::<i64>()
                    };
                    (fit, u16::from(l.fire) + u16::from(l.shock), l.maneuver)
                })
                .map(|(&id, _)| id);
            if best.is_some() {
                let _ = self.execute(
                    Command::AssignAdmiral {
                        country,
                        fleet: fleet_id,
                        admiral: best,
                    },
                    date,
                );
            }
        }
    }

    /// Multiplier for one attacking ship against the target fleet. Siege pips belong to blockade.
    pub fn naval_leader_damage_factor(
        &self,
        attacker: u32,
        defender: u32,
        kind: crate::ShipKind,
    ) -> Money {
        let pips = |id| {
            self.fleet_admiral(id).map_or(0, |l| {
                i64::from(l.fire) * 50 + i64::from(l.shock) * 30 + i64::from(l.maneuver) * 20
            })
        };
        let power = match kind {
            crate::ShipKind::Heavy => "heavy_ship_power",
            crate::ShipKind::Galley => "galley_power",
            crate::ShipKind::Light => "light_ship_power",
            crate::ShipKind::Transport => "transport_power",
        };
        Money::from(
            (1000
                + pips(attacker)
                + self.fleet_leader_rate(attacker, power)
                + self.fleet_leader_rate(attacker, "number_of_cannons_modifier"))
            .max(0),
        ) / Money::from(
            (1000
                + pips(defender)
                + self.fleet_leader_rate(defender, "ship_durability")
                + self.fleet_leader_rate(defender, "hull_size_modifier"))
            .max(1),
        )
    }
    pub fn leader_reinforcement_factor(&self, army: &crate::Army) -> Money {
        Money::new(
            (1000 + self.leader_rate(army.general, "reinforce_speed")).max(0),
            3,
        )
    }
    pub fn leader_capture_ship_chance(&self, fleet: u32) -> Money {
        Money::new(self.fleet_leader_rate(fleet, "capture_ship_chance"), 3)
    }
    pub fn admiral_blockade_bonus(&self, fleet: u32) -> Money {
        Money::new(
            self.fleet_leader_rate(fleet, "blockade_efficiency")
                + self
                    .fleet_admiral(fleet)
                    .map_or(0, |l| i64::from(l.siege) * 100),
            3,
        )
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SavedLeaders {
    leaders: BTreeMap<u32, Leader>,
    next: u32,
    #[serde(deserialize_with = "crate::combat::RandomStream::deserialize_complete")]
    random: crate::combat::RandomStream,
    fleets: BTreeMap<u32, u32>,
}
impl World {
    pub fn capture_leader_traits_and_admirals(&self) -> SavedLeaders {
        SavedLeaders {
            leaders: self.generals().clone(),
            next: self.military.next_general_id,
            random: self.military.general_random.clone(),
            fleets: self
                .fleets()
                .iter()
                .filter_map(|(&id, f)| Some((id, f.admiral?)))
                .collect(),
        }
    }
    pub fn restore_leader_traits_and_admirals(
        &mut self,
        saved: SavedLeaders,
    ) -> Result<(), crate::SaveError> {
        let mut seen = BTreeSet::new();
        if saved.next == 0
            || saved.leaders.iter().any(|(&id, l)| {
                l.personality
                    .as_ref()
                    .is_some_and(|k| !self.script_catalog.leader_traits.entries.contains_key(k))
                    || l.is_admiral != l.is_naval()
                    || id == 0
                    || id >= saved.next
                    || self.country(&l.country).is_none()
                    || [l.fire, l.shock, l.maneuver, l.siege]
                        .iter()
                        .any(|&v| v > self.military_rules.leader_max_pips)
            })
            || saved.fleets.iter().any(|(id, a)| {
                !seen.insert(*a)
                    || !self
                        .fleets()
                        .get(id)
                        .zip(saved.leaders.get(a))
                        .is_some_and(|(f, l)| l.is_admiral && l.country == f.country)
            })
            || self.all_armies().any(|army| {
                army.general.is_some_and(|id| {
                    !saved
                        .leaders
                        .get(&id)
                        .is_some_and(|l| !l.is_admiral && l.country == army.country)
                })
            })
        {
            return Err(crate::SaveError::InvalidMilitary);
        }
        self.military.generals = saved.leaders.into();
        self.military.next_general_id = saved.next;
        self.military.general_random = saved.random;
        for (id, f) in &mut self.naval.fleets {
            f.admiral = saved.fleets.get(id).copied();
            f.explorer = f
                .admiral
                .is_some_and(|key| self.military.generals[&key].kind() == LeaderKind::Explorer);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/leaders.rs"]
mod tests;
