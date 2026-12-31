// SPDX-License-Identifier: GPL-3.0-only
use super::{BTreeMap, BTreeSet, D, E, Fleet, GameDate, Money, ShipKind, Voyage, World};
use crate::{FleetMission, ModifierKey};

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
            .iter()
            .filter_map(|(&id, m)| {
                self.ship_definition(m)
                    .filter(|s| s.kind == ShipKind::Light)
                    .map(|s| {
                        s.trade_power
                            * crate::revolution::guard::ShipEffects::factor(
                                self.ship_effects(id).trade_power,
                            )
                    })
            })
            .sum();
        self.country_modifier_breakdown(&f.country, ModifierKey::GlobalShipTradePower)
            .unwrap()
            .apply(ships, Money::new(1, 1))
            * Money::new(
                1000 + self.leader_rate(f.admiral, "global_ship_trade_power"),
                3,
            )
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
    pub(in crate::world) fn valid_fleet_mission(&self, fleet: &Fleet) -> bool {
        fleet.mission.as_ref().is_none_or(|mission| {
            let node = mission.node_id();
            !fleet.retreating
                && self.fleet_has_light(fleet)
                && self.trade_graph.nodes().contains_key(node)
                && !self.trade_seas(node).is_empty()
                && (!matches!(mission, FleetMission::Privateer { .. })
                    || (self.economy_rules.privateering.is_some()
                        && !self.trade_graph.is_inland(node)))
        })
    }

    pub(in crate::world) fn cancel_prohibited_raids(
        &mut self,
        defeated: &BTreeSet<String>,
        date: GameDate,
    ) {
        let cancelled: Vec<_> = self
            .fleets()
            .iter()
            .filter_map(|(id, fleet)| {
                let FleetMission::Privateer { node_id } = fleet.mission.as_ref()? else {
                    return None;
                };
                (defeated.contains(&fleet.country)
                    && !self.privateering_permitted_by_truce(&fleet.country, node_id, date))
                .then_some(*id)
            })
            .collect();
        for id in cancelled {
            self.clear_protection(id);
        }
    }

    pub(super) fn clear_protection(&mut self, id: u32) {
        if self.fleets()[&id].mission.is_some() {
            let f = self.naval.fleets.get_mut(&id).unwrap();
            f.mission = None;
            f.movement = None;
            self.change_log
                .country(D::TRADE | D::MILITARY | D::BLOCKADES, &f.country);
        }
    }
    pub(crate) fn set_trade_mission(
        &mut self,
        tag: &str,
        id: u32,
        mission: Option<FleetMission>,
        date: GameDate,
    ) -> Result<(), E> {
        let f = self
            .fleet(tag, id)
            .map_err(|e| if e == E::Engaged { E::FleetInCombat } else { e })?;
        let Some(order) = &mission else {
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
        let node = order.node_id();
        let path = self.protection_route(f, node)?;
        if matches!(order, FleetMission::Privateer { .. })
            && !self.privateer_allowed(tag, node, date)
        {
            return Err(E::PrivateeringUnavailable);
        }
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
        f.mission = mission;
        self.change_log
            .country(D::MILITARY | D::TRADE | D::BLOCKADES, tag);
        Ok(())
    }
    pub(super) fn patrol_trade(&mut self, date: GameDate) {
        let mut seas_by_node = BTreeMap::<&str, _>::new();
        let mut threats_by_country = BTreeMap::<&str, _>::new();
        // 下令只更新下一段航程，舰队在抵达前仍占据当前海域。
        let sailing: Vec<_> = self
            .fleets()
            .iter()
            .filter_map(|(&id, f)| {
                let node_id = f.mission.as_ref()?.node_id();
                if f.movement.is_some() || f.retreating || self.fleet_engaged(id) {
                    return None;
                }
                let edges = self.naval_rules.sea_edges.get(&f.province)?;
                let seas = seas_by_node
                    .entry(node_id)
                    .or_insert_with(|| self.trade_seas(node_id));
                let avoid = threats_by_country
                    .entry(&f.country)
                    .or_insert_with(|| self.hostile_fleet_seas(&f.country));
                let next = edges
                    .keys()
                    .copied()
                    .filter(|p| seas.contains(p) && !avoid.contains(p))
                    .min_by_key(|&p| (p <= f.province, p))?;
                let leg = self.naval_leg(f, next, date).ok()?;
                Some((id, next, leg))
            })
            .collect();
        for (id, next, leg) in sailing {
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
