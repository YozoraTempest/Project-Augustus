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
            .is_some_and(|armies| armies.contains_key(&army))
        {
            return Err(E::Army);
        }
        if carrier.movement.is_some() {
            return Err(E::TransportMoving);
        }
        let reachable = if self.port_sea(carrier.province).is_some() {
            destination == carrier.province && self.controls_port(tag, destination)
        } else {
            self.naval_rules
                .landing_coasts
                .get(&destination)
                .map_or_else(
                    || self.port_sea(destination) == Some(carrier.province),
                    |waters| waters.contains(&carrier.province),
                )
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

    pub(crate) fn land_army(
        &mut self,
        tag: &str,
        fleet: u32,
        army: u32,
        destination: u32,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        self.quote_landing(tag, fleet, army, destination)?;
        let cargo = self.naval.cargo.get_mut(&fleet).unwrap();
        let mut unit = cargo.remove(&army).unwrap();
        if cargo.is_empty() {
            self.naval.cargo.remove(&fleet);
        }
        unit.province = destination;
        self.military.armies.insert(army, unit);
        self.remember_player_arrival(tag, destination);
        self.engage_province(destination, date, army, None, sink);
        self.change_log.army(D::MILITARY, army, tag);
        Ok(())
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
