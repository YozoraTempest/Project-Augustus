// SPDX-License-Identifier: GPL-3.0-only
use super::{BTreeSet, D, E, Fleet, GameDate, Money, ShipKind, Voyage, World};
use crate::{FleetMission::ProtectTrade, ModifierKey};

impl World {
    pub(in crate::world) fn has_light(&self, id: u32) -> bool {
        self.fleet_has_light(&self.fleets()[&id])
    }
    pub(super) fn fleet_has_light(&self, fleet: &Fleet) -> bool {
        fleet.ships.values().any(|m| {
            self.ship_definition(m)
                .is_some_and(|s| s.kind == ShipKind::Light)
        })
    }
    pub(crate) fn protection_power(&self, f: &Fleet) -> Money {
        let ships = f
            .ships
            .values()
            .filter_map(|m| self.ship_definition(m))
            .filter(|s| s.kind == ShipKind::Light)
            .map(|s| s.trade_power)
            .sum();
        self.country_modifier_breakdown(&f.country, ModifierKey::GlobalShipTradePower)
            .unwrap()
            .apply(ships, Money::new(1, 1))
    }
    pub(crate) fn trade_seas(&self, node: &str) -> BTreeSet<u32> {
        self.trade_graph.nodes()[node]
            .members
            .iter()
            .filter_map(|&p| {
                self.port_sea(p)
                    .or_else(|| self.naval_rules.sea_edges.contains_key(&p).then_some(p))
            })
            .collect()
    }
    pub(in crate::world) fn protection_route(&self, f: &Fleet, node: &str) -> Result<Vec<u32>, E> {
        if !self.trade_graph.nodes().contains_key(node) {
            return Err(E::UnknownTradeNode);
        }
        let seas = self.trade_seas(node);
        if seas.is_empty() {
            return Err(E::TradeNodeInland);
        }
        let avoid = self.hostile_fleet_seas(&f.country);
        self.route_to_sea(f.province, &avoid, |sea| seas.contains(&sea))
    }
    pub(super) fn clear_protection(&mut self, id: u32) {
        let f = self.naval.fleets.get_mut(&id).unwrap();
        if f.mission.take().is_some() {
            f.movement = None;
            self.change_log.country(D::TRADE | D::MILITARY, &f.country);
        }
    }
    pub(crate) fn set_protection(
        &mut self,
        tag: &str,
        id: u32,
        node: Option<&str>,
        date: GameDate,
    ) -> Result<(), E> {
        let f = self
            .fleet(tag, id)
            .map_err(|e| if e == E::Engaged { E::FleetInCombat } else { e })?;
        let Some(node) = node else {
            if f.mission.is_none() {
                return Err(E::NoActiveMission);
            }
            self.clear_protection(id);
            return Ok(());
        };
        if self.embarked_armies(id).next().is_some() {
            return Err(E::FleetEmbarked);
        }
        if !self.has_light(id) {
            return Err(E::NoLightShips);
        }
        let path = self.protection_route(f, node)?;
        let movement = if let Some(&first) = path.first() {
            Some(Voyage {
                leg: self.naval_leg(f, first, date)?,
                path,
            })
        } else {
            None
        };
        let f = self.naval.fleets.get_mut(&id).unwrap();
        f.movement = movement;
        f.mission = Some(ProtectTrade {
            node_id: node.into(),
        });
        self.change_log.country(D::MILITARY | D::TRADE, tag);
        Ok(())
    }
    pub(super) fn patrol_trade(&mut self, date: GameDate) {
        let idle: Vec<_> = self
            .fleets()
            .iter()
            .filter_map(|(&id, f)| {
                let ProtectTrade { node_id } = f.mission.as_ref()?;
                (f.movement.is_none() && !f.retreating && !self.fleet_engaged(id))
                    .then(|| (id, node_id.clone()))
            })
            .collect();
        for (id, node) in idle {
            let f = &self.fleets()[&id];
            let seas = self.trade_seas(&node);
            let avoid = self.hostile_fleet_seas(&f.country);
            let Some(edges) = self.naval_rules.sea_edges.get(&f.province) else {
                continue;
            };
            let targets: Vec<_> = edges
                .keys()
                .copied()
                .filter(|p| seas.contains(p) && !avoid.contains(p))
                .collect();
            if let Some(&next) = targets
                .iter()
                .find(|&&p| p > f.province)
                .or(targets.first())
                && let Ok(leg) = self.naval_leg(f, next, date)
            {
                self.start_voyage(
                    id,
                    Voyage {
                        leg,
                        path: vec![next],
                    },
                );
            }
        }
    }
}
