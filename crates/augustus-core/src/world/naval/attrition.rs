// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl World {
    /// 月初按舰队实际驻地扣船体。海上航段尚未完成时仍按出发海区结算。
    pub(super) fn settle_naval_attrition(&mut self, shortages: &BTreeMap<String, Money>) {
        let coast = self.naval_rules.coastal_supply.as_ref();
        if coast.is_none() && shortages.is_empty() {
            return;
        }
        let mut updates = Vec::new();
        for (&id, fleet) in self.fleets() {
            if self.port_sea(fleet.province).is_some() || self.fleet_engaged(id) {
                continue;
            }
            let coastal = coast.and_then(|seas| seas.get(&fleet.province));
            let supplied = coastal.is_some_and(|ports| {
                ports.iter().any(|port| {
                    self.controls_port(&fleet.country, *port)
                        && self.provinces[port].cores.contains(&fleet.country)
                })
            });
            let months = if coast.is_some() && !supplied {
                self.naval
                    .months_at_sea
                    .get(&id)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1)
            } else {
                0
            };
            let mut damage = 0;
            if months != 0 {
                // 1.37.5 的船体损耗：离开补给范围 1%，远洋再加 5%，每月再加 2%。
                damage += 10 + if coastal.is_none() { 50 } else { 0 };
                if !self
                    .naval_rules
                    .reduced_attrition_tech
                    .is_some_and(|level| {
                        self.country(&fleet.country)
                            .and_then(|c| c.dip_tech)
                            .is_some_and(|tech| tech >= level)
                    })
                {
                    damage += (months - 1).min(50) * 20;
                }
            }
            if let Some(&lack) = shortages.get(&fleet.country) {
                let sailor_damage =
                    (lack * self.naval_rules.sailor_shortage_attrition * Money::from(10)).ceil();
                damage = damage.saturating_add(u32::try_from(sailor_damage).unwrap_or(u32::MAX));
            }
            if damage > 0 || self.naval.months_at_sea.contains_key(&id) {
                updates.push((id, months, damage));
            }
        }
        for (id, months, damage) in updates {
            if months > 0 {
                self.naval.months_at_sea.insert(id, months);
            } else {
                self.naval.months_at_sea.remove(&id);
            }
            if damage == 0 {
                continue;
            }
            let state = &mut *self.naval;
            let fleet = state.fleets.get_mut(&id).unwrap();
            let count = fleet.ships.len();
            let mut lost = Vec::new();
            fleet.ships.retain(|ship, _| {
                let rate = self
                    .military
                    .guard_rules
                    .unit_effects
                    .ship(state.special_ships.get(ship).copied())
                    .attrition;
                let damage = (u64::from(damage) * (1000 + rate).max(0) as u64)
                    .div_ceil(1000)
                    .min(u64::from(
                        self.naval_rules.sea_attrition_cap.unwrap_or(1000),
                    )) as u32;
                if damage == 0 {
                    return true;
                }
                let health = fleet.condition.entry(*ship).or_default();
                health.hull = health.hull.saturating_sub(damage);
                if health.hull == 0 {
                    lost.push(*ship);
                }
                health.hull > 0
            });
            fleet
                .flagships
                .retain(|key, _| fleet.ships.contains_key(key));
            fleet.condition.retain(|_, health| health.hull != 0);
            let country = fleet.country.clone();
            let lost_ships = fleet.ships.len() < count;
            let sunk = fleet.ships.is_empty();
            self.change_log.country(D::MILITARY, &country);
            if lost_ships {
                for ship in lost {
                    self.naval.special_ships.remove(&ship);
                }
                self.settle_transport_losses(id);
                if !self.has_light(id) {
                    self.clear_protection(id);
                }
                self.change_log
                    .country(D::TREASURY | D::TRADE | D::BLOCKADES, &country);
            }
            if sunk {
                self.naval.fleets.remove(&id);
                self.naval.months_at_sea.remove(&id);
            }
        }
        let state = &mut *self.naval;
        state
            .months_at_sea
            .retain(|id, _| state.fleets.contains_key(id));
    }
}
