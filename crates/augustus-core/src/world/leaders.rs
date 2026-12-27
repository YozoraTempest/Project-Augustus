// SPDX-License-Identifier: GPL-3.0-only

mod traits;
use crate::combat::CombatDice;
use crate::{DirtyDomains as D, Leader, LeaderError, MonarchPowerKind, PoliticsError, World};
pub use traits::*;

pub const LEADER_COST: u32 = 50;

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
                .filter(|&(&id, leader)| {
                    leader.country == country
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
                    (fit, l.fire + l.shock, l.maneuver, std::cmp::Reverse(id))
                })
                .map(|(&id, _)| id)
        };
        if available(self).is_none()
            && !self.generals().iter().any(|(&id, leader)| {
                !leader.is_admiral && leader.country == country && !self.is_mercenary_general(id)
            })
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
    pub(super) fn national_leader_upkeep(&self, tag: &str) -> u32 {
        let count = self
            .generals()
            .iter()
            .filter(|&(&id, g)| g.country == tag && !self.is_mercenary_general(id))
            .count() as u32;
        if count == 0 {
            0
        } else {
            count.saturating_sub(self.free_leader_pool(tag))
        }
    }
    pub fn quote_general(&self, country: &str) -> Result<u32, LeaderError> {
        self.quote_leader(country, MonarchPowerKind::Mil)
    }
    pub fn quote_admiral(&self, country: &str) -> Result<u32, LeaderError> {
        self.quote_leader(country, MonarchPowerKind::Dip)
    }
    fn quote_leader(
        &self,
        country: &str,
        power_kind: MonarchPowerKind,
    ) -> Result<u32, LeaderError> {
        let power = &self
            .country(country)
            .ok_or(PoliticsError::UnknownCountry)?
            .monarch_power;
        let mut power = power.clone();
        power.spend(power_kind, LEADER_COST)?;
        self.military
            .next_general_id
            .checked_add(1)
            .ok_or(LeaderError::Limit)?;
        Ok(LEADER_COST)
    }

    pub(crate) fn recruit_leader(
        &mut self,
        country: &str,
        admiral: bool,
        date: crate::GameDate,
    ) -> Result<(), LeaderError> {
        let kind = if admiral {
            MonarchPowerKind::Dip
        } else {
            MonarchPowerKind::Mil
        };
        let cost = self.quote_leader(country, kind)?;
        self.country_mut(country)
            .unwrap()
            .monarch_power
            .spend(kind, cost)?;
        let tradition = self.traditions(country).map_or(0, |s| {
            ((if admiral { s.navy } else { s.army }).balance_micro
                / crate::tradition::MICRO_PER_POINT) as u8
        });
        self.roll_leader(country, tradition, admiral.then_some(date));
        self.military_hook(
            crate::script::OnAction::LeaderRecruited,
            country,
            None,
            date,
        );
        Ok(())
    }

    pub(super) fn create_general(&mut self, country: &str, tradition: u8) {
        self.roll_leader(country, tradition, None)
    }
    fn roll_leader(
        &mut self,
        country: &str,
        tradition: u8,
        admiral_commission: Option<crate::GameDate>,
    ) {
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
                is_admiral: admiral_commission.is_some(),
                personality: None,
                commissioned: admiral_commission,
                country: country.to_owned(),
                fire: pips[0],
                shock: pips[1],
                maneuver: pips[2],
                siege: pips[3],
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
                .filter(|leader| !leader.is_admiral && leader.country == country)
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

use crate::{Command, GameDate, Money};
use std::collections::{BTreeMap, BTreeSet};

impl World {
    pub fn quote_admiral_assignment(
        &self,
        country: &str,
        id: u32,
        admiral: Option<u32>,
    ) -> Result<(), LeaderError> {
        let fleet = self
            .fleets()
            .get(&id)
            .filter(|f| f.country == country)
            .ok_or(LeaderError::Army)?;
        if fleet.retreating || fleet.movement.is_some() || self.fleet_engaged(id) {
            return Err(LeaderError::Unavailable);
        }
        if let Some(key) = admiral {
            self.generals()
                .get(&key)
                .filter(|l| l.country == country && l.is_admiral)
                .ok_or(LeaderError::General)?;
            if self
                .fleets()
                .iter()
                .any(|(&other, f)| other != id && f.admiral == Some(key))
            {
                return Err(LeaderError::Assigned);
            }
        }
        Ok(())
    }

    pub(crate) fn assign_admiral(
        &mut self,
        country: &str,
        id: u32,
        admiral: Option<u32>,
    ) -> Result<(), LeaderError> {
        self.quote_admiral_assignment(country, id, admiral)?;
        self.naval.fleets.get_mut(&id).unwrap().admiral = admiral;
        self.change_log
            .country(D::MILITARY | D::LEADERS | D::BLOCKADES | D::TRADE, country);
        Ok(())
    }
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
            }
            self.change_log.country(
                D::MILITARY | D::LEADERS | D::BLOCKADES | D::TRADE,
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
        let tags: BTreeSet<_> = self
            .fleets()
            .values()
            .filter(|f| !humans.contains(&f.country.as_str()) && f.admiral.is_none())
            .map(|f| f.country.clone())
            .collect();
        for country in tags {
            let Some((&fleet_id, _)) = self
                .fleets()
                .iter()
                .filter(|&(&id, f)| {
                    f.country == country
                        && f.admiral.is_none()
                        && self.quote_admiral_assignment(&country, id, None).is_ok()
                })
                .max_by_key(|(_, f)| f.ships.len())
            else {
                continue;
            };
            if !self
                .generals()
                .values()
                .any(|l| l.country == country && l.is_admiral)
                && self.wars_of(&country).next().is_some()
            {
                let _ = self.execute(
                    Command::RecruitAdmiral {
                        country: country.clone(),
                    },
                    date,
                );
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
                    (fit, l.fire + l.shock, l.maneuver)
                })
                .map(|(&id, _)| id);
            if best.is_some() {
                let _ = self.execute(
                    Command::AssignAdmiral {
                        country,
                        fleet_id,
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
                    || id == 0
                    || id >= saved.next
                    || self.country(&l.country).is_none()
                    || [l.fire, l.shock, l.maneuver, l.siege]
                        .iter()
                        .any(|&v| v > 6)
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
        }
        Ok(())
    }
}
