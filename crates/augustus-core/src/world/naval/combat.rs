// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::ShipCondition;

impl World {
    pub fn strait_sea(&self, from: u32, to: u32) -> Option<u32> {
        self.naval_rules.straits.get(&from)?.get(&to).copied()
    }

    pub fn straits(&self) -> impl Iterator<Item = (u32, u32, u32)> + '_ {
        self.naval_rules.straits.iter().flat_map(|(&a, ends)| {
            ends.range((std::ops::Bound::Excluded(a), std::ops::Bound::Unbounded))
                .map(move |(&b, &sea)| (a, b, sea))
        })
    }

    /// Until a voyage leg lands, the fleet occupies its source province.
    pub fn strait_blockaded(&self, country: &str, a: u32, b: u32) -> bool {
        let Some(sea) = self.strait_sea(a, b) else {
            return false;
        };
        self.fleets().values().any(|fleet| {
            fleet.province == sea
                && !fleet.retreating
                && self
                    .wars_of(country)
                    .filter(|war| war.binds(country, &fleet.country))
                    .any(|war| !self.controls_both_strait_banks(country, war, a, b))
        })
    }

    pub(super) fn controls_both_strait_banks(
        &self,
        country: &str,
        war: &crate::War,
        a: u32,
        b: u32,
    ) -> bool {
        let side = war.side_of(country);
        [a, b].into_iter().all(|bank| {
            self.province(bank)
                .and_then(|p| p.controller.as_deref())
                .is_some_and(|tag| war.side_of(tag) == side)
        })
    }

    pub(crate) fn hostile_fleet_seas(&self, tag: &str) -> BTreeSet<u32> {
        self.fleets()
            .values()
            .filter(|fleet| {
                self.naval_rules.sea_edges.contains_key(&fleet.province)
                    && !fleet.retreating
                    && self.at_war(tag, &fleet.country)
            })
            .map(|fleet| fleet.province)
            .collect()
    }

    pub fn inland_sea(&self, province: u32) -> bool {
        self.naval_rules.inland_seas.contains(&province)
    }

    pub fn fleet_engaged(&self, id: u32) -> bool {
        let Some(fleet) = self.fleets().get(&id) else {
            return false;
        };
        !fleet.retreating
            && self.naval_rules.sea_edges.contains_key(&fleet.province)
            && self.fleets().values().any(|other| {
                other.province == fleet.province
                    && !other.retreating
                    && self.at_war(&fleet.country, &other.country)
            })
    }

    pub fn naval_battle_at(&self, sea: u32) -> bool {
        self.fleets()
            .iter()
            .any(|(&id, fleet)| fleet.province == sea && self.fleet_engaged(id))
    }

    fn naval_engagements(&self) -> BTreeMap<u32, Vec<(u32, u32)>> {
        let mut present = BTreeMap::<u32, Vec<u32>>::new();
        for (&id, fleet) in self.fleets() {
            if !fleet.retreating && self.naval_rules.sea_edges.contains_key(&fleet.province) {
                present.entry(fleet.province).or_default().push(id);
            }
        }
        present
            .into_iter()
            .filter_map(|(sea, ids)| {
                let mut pairs = Vec::new();
                for (i, &a) in ids.iter().enumerate() {
                    for &b in &ids[i + 1..] {
                        if self.at_war(&self.fleets()[&a].country, &self.fleets()[&b].country) {
                            pairs.push((a, b));
                        }
                    }
                }
                (!pairs.is_empty()).then_some((sea, pairs))
            })
            .collect()
    }

    pub(super) fn resolve_naval_combat(&mut self, date: GameDate) {
        let engagements = self.naval_engagements();
        let mut opponents = BTreeMap::<u32, BTreeSet<u32>>::new();
        for &(a, b) in engagements.values().flatten() {
            opponents.entry(a).or_default().insert(b);
            opponents.entry(b).or_default().insert(a);
        }
        let mut damage = BTreeMap::<(u32, u32), (u32, u32)>::new();
        for (&id, enemies) in &opponents {
            let fleet = &self.fleets()[&id];
            let targets: BTreeMap<_, _> = enemies
                .iter()
                .flat_map(|&enemy| {
                    self.fleets()[&enemy]
                        .ships
                        .keys()
                        .map(move |&ship| (ship, enemy))
                })
                .collect();
            let inland = self.inland_sea(fleet.province);
            for ((&ship, model), (&target, &enemy)) in
                fleet.ships.iter().zip(targets.iter().cycle())
            {
                let health = fleet.ship_condition(ship);
                if health.morale == 0 {
                    continue;
                }
                let attack = &self.naval_rules.ships[model];
                let defense = &self.naval_rules.ships[&self.fleets()[&enemy].ships[&target]];
                let bonus = if inland && attack.kind == ShipKind::Galley {
                    self.naval_rules.galley_inland_bonus
                } else {
                    Money::ZERO
                };
                let power =
                    Money::from(attack.cannons) * Money::from(health.hull) * (Money::ONE + bonus)
                        / (Money::from(defense.hull) * Money::from(20));
                let hull = u32::try_from(power.ceil()).unwrap_or(0);
                let morale = 20u32.saturating_add(hull.saturating_mul(2));
                let total = damage.entry((enemy, target)).or_default();
                total.0 = total.0.saturating_add(hull);
                total.1 = total.1.saturating_add(morale);
            }
        }
        for (id, enemies) in &opponents {
            if !enemies.is_empty() {
                let fleet = self.naval.fleets.get_mut(id).unwrap();
                fleet.movement = None;
                self.change_log.country(D::MILITARY, &fleet.country);
            }
        }
        for ((id, ship), (hull, morale)) in damage {
            let fleet = self.naval.fleets.get_mut(&id).unwrap();
            let health = fleet.condition.entry(ship).or_default();
            health.hull = health.hull.saturating_sub(hull);
            health.morale = health.morale.saturating_sub(morale);
            if health.hull == 0 {
                fleet.condition.remove(&ship);
                fleet.ships.remove(&ship);
            }
        }
        for &id in opponents.keys() {
            self.settle_transport_losses(id);
            let fleet = self.naval.fleets.get_mut(&id).unwrap();
            if fleet.ships.is_empty() {
                self.change_log.country(D::TREASURY, &fleet.country);
                self.naval.fleets.remove(&id);
            } else if fleet
                .ships
                .keys()
                .all(|&ship| fleet.ship_condition(ship).morale == 0)
            {
                fleet.retreating = true;
            }
        }
        let ids: Vec<_> = self.fleets().keys().copied().collect();
        for id in ids {
            if opponents.contains_key(&id) && !self.fleets()[&id].retreating {
                continue;
            }
            self.recover_or_retreat_fleet(id, date);
        }
    }

    fn recover_or_retreat_fleet(&mut self, id: u32, date: GameDate) {
        let fleet = &self.fleets()[&id];
        let port = self.controls_port(&fleet.country, fleet.province);
        if fleet.retreating {
            if fleet.movement.is_some() {
                return;
            }
            let threats = self.hostile_fleet_seas(&fleet.country);
            if !port && threats.contains(&fleet.province) {
                let safe_path = self
                    .naval_rules
                    .ports
                    .iter()
                    .filter_map(|(&port, &sea)| {
                        if sea == fleet.province && self.controls_port(&fleet.country, port) {
                            Some(vec![port])
                        } else {
                            self.naval_path_avoiding(&fleet.country, fleet.province, port, &threats)
                                .ok()
                        }
                    })
                    .min_by_key(|path| (path.len(), *path.last().unwrap()))
                    .or_else(|| {
                        self.naval_rules.sea_edges[&fleet.province]
                            .keys()
                            .find(|sea| !threats.contains(sea))
                            .map(|&sea| vec![sea])
                    });
                if let Some(path) = safe_path
                    && let Ok(leg) = self.naval_leg(fleet, path[0], date)
                {
                    self.start_voyage(id, Voyage { path, leg });
                }
                return;
            }
        }
        let fleet = self.naval.fleets.get_mut(&id).unwrap();
        if fleet.retreating || !fleet.condition.is_empty() {
            fleet.retreating = false;
            for condition in fleet.condition.values_mut() {
                condition.morale = (condition.morale + if port { 80 } else { 20 }).min(1000);
                if port {
                    condition.hull = (condition.hull + 30).min(1000);
                }
            }
            fleet
                .condition
                .retain(|_, condition| *condition != ShipCondition::default());
            self.change_log.country(D::MILITARY, &fleet.country);
        }
    }
}
