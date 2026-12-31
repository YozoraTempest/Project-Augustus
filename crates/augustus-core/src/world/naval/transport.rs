// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{Army, EventSink, TransportLoad};

impl World {
    pub fn embarked_armies(&self, fleet: u32) -> impl Iterator<Item = &Army> {
        self.naval
            .cargo
            .get(&fleet)
            .into_iter()
            .flat_map(|armies| armies.values())
    }

    pub(crate) fn all_armies(&self) -> impl Iterator<Item = &Army> {
        self.army_rows()
            .values()
            .chain(self.naval.cargo.values().flat_map(|armies| armies.values()))
    }

    pub(super) fn transport_slots<'a>(
        &self,
        models: impl Iterator<Item = (&'a u32, &'a String)>,
        classes: &BTreeMap<u32, crate::SpecialShip>,
    ) -> usize {
        models
            .filter(|(id, model)| {
                self.naval_rules.ships[*model].kind == ShipKind::Transport
                    || self
                        .guard_rules()
                        .unit_effects
                        .ship(classes.get(*id).copied())
                        .transport
            })
            .count()
    }

    pub fn transport_load(&self, fleet: u32) -> Option<TransportLoad> {
        Some(TransportLoad {
            capacity: self.transport_slots(
                self.fleets().get(&fleet)?.ships.iter(),
                &self.naval.special_ships,
            ),
            loaded: self
                .embarked_armies(fleet)
                .map(|army| army.regiments.len())
                .sum(),
        })
    }

    pub fn quote_embark(&self, tag: &str, fleet: u32, army: u32) -> Result<TransportLoad, E> {
        let carrier = self.fleet(tag, fleet)?;
        let unit = self
            .army_rows()
            .get(&army)
            .filter(|army| {
                army.country == tag
                    && army.movement.is_none()
                    && army.battle_id().is_none()
                    && !army.is_retreating()
                    && !army.is_exiled()
                    && army.strength() > 0
            })
            .ok_or(E::Army)?;
        if carrier.movement.is_some() {
            return Err(E::TransportMoving);
        }
        if carrier.province != unit.province
            || !self.controls_port(tag, carrier.province)
            || self.hostile_present(tag, carrier.province)
        {
            return Err(E::EmbarkPort);
        }
        let load = self.transport_load(fleet).unwrap();
        let required = unit.regiments.len();
        let available = load.capacity - load.loaded;
        if required > available {
            return Err(E::Capacity {
                required,
                available,
            });
        }
        Ok(TransportLoad {
            loaded: load.loaded + required,
            ..load
        })
    }

    pub fn quote_landing(
        &self,
        tag: &str,
        fleet: u32,
        army: u32,
        destination: u32,
    ) -> Result<(), E> {
        let carrier = self.fleet(tag, fleet)?;
        if !self
            .naval
            .cargo
            .get(&fleet)
            .is_some_and(|armies| armies.get(&army).is_some_and(|a| a.landing.is_none()))
        {
            return Err(E::Army);
        }
        if carrier.movement.is_some() {
            return Err(E::TransportMoving);
        }
        self.check_landing_route(tag, carrier.province, destination)
    }
    fn check_landing_route(&self, tag: &str, origin: u32, destination: u32) -> Result<(), E> {
        let reachable = if self.port_sea(origin).is_some() {
            destination == origin && self.controls_port(tag, destination)
        } else {
            self.landing_coast(origin, destination)
        };
        if !reachable || !self.can_enter(tag, destination) {
            return Err(E::Landing);
        }
        Ok(())
    }

    pub(crate) fn embark_army(&mut self, tag: &str, fleet: u32, army: u32) -> Result<(), E> {
        self.quote_embark(tag, fleet, army)?;
        self.clear_protection(fleet);
        let mut unit = self.military.armies.remove(&army).unwrap();
        // An embarked Army has no land province. Its sole location is the carrier.
        unit.province = 0;
        unit.retreat_previous = None;
        unit.retreat_return = None;
        self.naval
            .cargo
            .entry(fleet)
            .or_default()
            .insert(army, unit);
        self.change_log.army(D::MILITARY, army, tag);
        Ok(())
    }

    pub(in crate::world) fn landing_coast(&self, sea: u32, destination: u32) -> bool {
        self.port_sea(sea).is_none()
            && self
                .naval_rules
                .landing_coasts
                .get(&destination)
                .map_or_else(
                    || self.port_sea(destination) == Some(sea),
                    |waters| waters.contains(&sea),
                )
    }
    /// 进港卸载不走海滩。海上登陆以仍有兵力的最慢团为准，下令时锁定工期。
    pub fn landing_days(
        &self,
        tag: &str,
        fleet: u32,
        army: u32,
        destination: u32,
    ) -> Result<u32, E> {
        self.quote_landing(tag, fleet, army, destination)?;
        if self.fleets()[&fleet].province == destination {
            return Ok(0);
        }
        let base = if self.provinces[&destination]
            .controller
            .as_deref()
            .is_some_and(|t| self.at_war(tag, t) || t == crate::REBEL_TAG)
        {
            self.naval_rules.unload_enemy.unwrap_or(36)
        } else {
            self.naval_rules.unload_friendly.unwrap_or(12)
        };
        let speed = self.naval.cargo[&fleet][&army]
            .regiments
            .iter()
            .filter(|r| r.strength > 0)
            .map(|r| {
                self.regiment_effects(r.class)
                    .disembark_speed
                    .saturating_add(1000)
            })
            .min()
            .filter(|&x| x > 0)
            .ok_or(E::Landing)?;
        u32::try_from((u64::from(base) * 1000).div_ceil(speed as u64).max(1)).map_err(|_| E::Limit)
    }
    pub(crate) fn cancel_landing(
        &mut self,
        tag: &str,
        fleet: u32,
        army: u32,
        destination: u32,
    ) -> Result<(), E> {
        self.fleet(tag, fleet)?;
        let a = self
            .naval
            .cargo
            .get_mut(&fleet)
            .and_then(|m| m.get_mut(&army))
            .filter(|a| a.landing.is_some_and(|l| l.destination == destination))
            .ok_or(E::Landing)?;
        a.landing = None;
        self.change_log.army(D::MILITARY, army, tag);
        Ok(())
    }
    pub(super) fn abort_landings(&mut self, fleet: u32) {
        if let Some(cargo) = self.naval.cargo.get_mut(&fleet) {
            for (&id, a) in cargo {
                if a.landing.take().is_some() {
                    self.change_log.army(D::MILITARY, id, &a.country);
                }
            }
        }
    }
    pub(crate) fn advance_landings(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        let mut tasks = Vec::new();
        for (&fleet, cargo) in &self.naval.cargo {
            for (&army, a) in cargo {
                if let Some(l) = a.landing {
                    tasks.push((fleet, army, a.country.clone(), l));
                }
            }
        }
        for (fleet, army, tag, l) in tasks {
            let ready = self.fleet(&tag, fleet).is_ok_and(|carrier| {
                carrier.movement.is_none()
                    && self
                        .check_landing_route(&tag, carrier.province, l.destination)
                        .is_ok()
            });
            if !ready {
                self.naval
                    .cargo
                    .get_mut(&fleet)
                    .unwrap()
                    .get_mut(&army)
                    .unwrap()
                    .landing = None;
                self.change_log.army(D::MILITARY, army, &tag);
            } else if l.task.is_complete(date) {
                self.unload(&tag, fleet, army, l.destination, date, sink.as_deref_mut());
            }
        }
    }
    pub(crate) fn land_army(
        &mut self,
        tag: &str,
        fleet: u32,
        army: u32,
        destination: u32,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        let days = self.landing_days(tag, fleet, army, destination)?;
        if days == 0 {
            self.unload(tag, fleet, army, destination, date, sink);
        } else {
            let task = TimedTask::append(date, None, days).ok_or(E::Limit)?;
            self.naval
                .cargo
                .get_mut(&fleet)
                .unwrap()
                .get_mut(&army)
                .unwrap()
                .landing = Some(crate::Landing { destination, task });
            self.change_log.army(D::MILITARY, army, tag);
        }
        Ok(())
    }
    fn unload(
        &mut self,
        tag: &str,
        fleet: u32,
        army: u32,
        destination: u32,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        let cargo = self.naval.cargo.get_mut(&fleet).unwrap();
        let mut unit = cargo.remove(&army).unwrap();
        if cargo.is_empty() {
            self.naval.cargo.remove(&fleet);
        }
        unit.landing = None;
        unit.province = destination;
        self.military.armies.insert(army, unit);
        self.remember_player_arrival(tag, destination);
        self.engage_province(destination, date, army, None, sink);
        self.change_log.army(D::MILITARY, army, tag);
    }

    // Keep the lowest army IDs and earliest regiments first. No survivor has to
    // leave the carrier to settle a loss, even if there is nearby land.
    pub(in crate::world) fn settle_transport_losses(&mut self, fleet: u32) {
        let load = self.transport_load(fleet).unwrap();
        if load.loaded <= load.capacity {
            return;
        }
        let cargo = self.naval.cargo.get_mut(&fleet).unwrap();
        let mut lost = Vec::new();
        let mut available = load.capacity;
        cargo.retain(|&id, army| {
            let keep = available.min(army.regiments.len());
            available -= keep;
            if keep < army.regiments.len() {
                army.landing = None;
                army.regiments.truncate(keep);
                self.change_log
                    .army(D::MILITARY | D::TREASURY, id, &army.country);
            }
            if army.strength() == 0 {
                lost.push(id);
                false
            } else {
                true
            }
        });
        if cargo.is_empty() {
            self.naval.cargo.remove(&fleet);
        }
        for id in lost {
            self.end_mercenary(id);
        }
    }
}
