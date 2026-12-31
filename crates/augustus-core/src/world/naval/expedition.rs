// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::naval::Expedition;

impl World {
    pub(in crate::world) fn expedition_army(&self, tag: &str, army: u32) -> bool {
        self.naval
            .expeditions
            .get(tag)
            .is_some_and(|task| task.army == army)
    }

    pub(super) fn direct_expeditions(&mut self, humans: &[&str], date: GameDate) {
        let active = self.naval.expeditions.clone();
        for (tag, saved) in &active {
            let mut task = saved.clone();
            if !humans.contains(&tag.as_str()) && self.advance_expedition(tag, &mut task, date) {
                if *saved != task {
                    self.naval.expeditions.insert(tag.clone(), task);
                }
            } else {
                self.naval.expeditions.remove(tag);
            }
        }
        // One expedition per country. Finish returning cargo before finding another target.
        let mut carriers = BTreeMap::<String, Vec<u32>>::new();
        for (&id, fleet) in self.fleets() {
            let tag = fleet.country.as_str();
            if humans.contains(&tag)
                || active.contains_key(tag)
                || !self.war_state.by_country.contains_key(tag)
            {
                continue;
            }
            if let Some(ids) = carriers.get_mut(tag) {
                ids.push(id);
            } else {
                carriers.insert(tag.to_owned(), vec![id]);
            }
        }
        // 只索引舰队归属和编号；各国下令前仍从当前局面读取舰队与军队。
        for (tag, ids) in carriers {
            if let Some(mut task) = self.choose_expedition(&tag, &ids, date)
                && self.advance_expedition(&tag, &mut task, date)
            {
                self.naval.expeditions.insert(tag, task);
            }
        }
    }

    fn expedition_ports(&self, tag: &str) -> impl Iterator<Item = u32> {
        self.owned_land
            .get(tag)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&id| self.controls_port(tag, id) && !self.hostile_present(tag, id))
    }

    fn expedition_target(&self, tag: &str, enemy: &str, target: u32, men: u64) -> bool {
        self.at_war(tag, enemy)
            && self.province(target).is_some_and(|p| {
                p.owner.as_deref() == Some(enemy)
                    && p.controller
                        .as_deref()
                        .is_some_and(|holder| self.at_war(tag, holder))
            })
            && self.can_enter(tag, target)
            && !self.hostile_present(tag, target)
            && self
                .siege_required_men(target)
                .is_none_or(|required| men >= required)
    }

    fn choose_expedition(&self, tag: &str, carriers: &[u32], date: GameDate) -> Option<Expedition> {
        let fleets: Vec<_> = carriers
            .iter()
            .filter_map(|&id| {
                let fleet = self.fleets().get(&id)?;
                if fleet.movement.is_some() || fleet.retreating {
                    return None;
                }
                let load = self.transport_load(id)?;
                (load.capacity > 0 && load.loaded == 0 && !self.fleet_engaged(id)).then_some((
                    id,
                    fleet,
                    load.capacity,
                ))
            })
            .collect();
        let max_capacity = fleets.iter().map(|&(_, _, capacity)| capacity).max()?;
        let mut theater = None;
        let mut morale = None;
        let mut crossing_lengths = BTreeMap::new();
        let mut carrier_lengths = BTreeMap::new();
        for (id, army) in self.army_rows().iter() {
            if army.country != tag
                || army.regiments.len() > max_capacity
                || army.movement.is_some()
                || army.battle_id().is_some()
                || army.is_retreating()
                || army.is_exiled()
                || self.military.war_plans.contains_key(id)
            {
                continue;
            }
            let strength = army.strength();
            if strength == 0 {
                continue;
            }
            let max_morale = *morale.get_or_insert_with(|| self.country_morale_milli(tag));
            if u64::from(army.average_morale(max_morale)) * 2 < u64::from(max_morale) {
                continue;
            }
            // 有军队能出征时才查港口、敌军所在海域和战争对手。
            let (ports, threats, enemies) = theater.get_or_insert_with(|| {
                let ports: Vec<_> = self.expedition_ports(tag).collect();
                let threats = self.hostile_fleet_seas(tag);
                let enemies: BTreeSet<_> = self
                    .wars_of(tag)
                    .flat_map(|war| {
                        war.participants(war.side_of(tag).unwrap().opposite())
                            .keys()
                    })
                    .collect();
                (ports, threats, enemies)
            });
            if ports.is_empty() {
                return None;
            }
            let mut best = None;
            let mut land_days = BTreeMap::new();
            for enemy in enemies.iter() {
                for &target in self.owned_land.get(*enemy).into_iter().flatten() {
                    let seas = self.naval_rules.landing_coasts.get(&target);
                    let port_sea = self.port_sea(target);
                    if (seas.is_none() && port_sea.is_none())
                        || !self.expedition_target(tag, enemy, target, strength)
                        || army.province == target
                        || self.quote_movement(tag, *id, target, date).is_ok()
                    {
                        continue;
                    }
                    for &port in ports.iter() {
                        let Some(march) = *land_days.entry(port).or_insert_with(|| {
                            if port == army.province {
                                Some(0)
                            } else {
                                self.quote_movement(tag, *id, port, date)
                                    .ok()
                                    .map(|route| route.days_remaining(date))
                            }
                        }) else {
                            continue;
                        };
                        for sea in seas
                            .into_iter()
                            .flatten()
                            .copied()
                            .chain(port_sea.filter(|_| seas.is_none()))
                        {
                            let Some(crossing) =
                                *crossing_lengths.entry((port, sea)).or_insert_with(|| {
                                    let path = self.naval_path(tag, port, sea).ok()?;
                                    path.iter()
                                        .all(|node| !threats.contains(node))
                                        .then_some(path.len())
                                })
                            else {
                                continue;
                            };
                            for &(carrier, fleet, capacity) in &fleets {
                                if capacity < army.regiments.len() {
                                    continue;
                                }
                                let Some(sail) =
                                    *carrier_lengths.entry((carrier, port)).or_insert_with(|| {
                                        if fleet.province == port {
                                            return Some(0);
                                        }
                                        let voyage =
                                            self.quote_voyage(tag, carrier, port, date).ok()?;
                                        voyage
                                            .path
                                            .iter()
                                            .all(|node| !threats.contains(node))
                                            .then_some(voyage.path.len())
                                    })
                                else {
                                    continue;
                                };
                                let key = (march, sail + crossing, target, port, sea, carrier);
                                if best.as_ref().is_none_or(|(old, _)| key < *old) {
                                    best = Some((key, *enemy));
                                }
                            }
                        }
                    }
                }
            }
            if let Some(((_, _, target, port, sea, carrier), enemy)) = best {
                return Some(Expedition {
                    army: *id,
                    carrier,
                    port,
                    sea,
                    target,
                    enemy: enemy.clone(),
                    regiments: army.regiments.len(),
                    returning: false,
                });
            }
        }
        None
    }

    fn advance_expedition(&mut self, tag: &str, task: &mut Expedition, date: GameDate) -> bool {
        let Some(fleet) = self
            .fleets()
            .get(&task.carrier)
            .filter(|fleet| fleet.country == tag)
        else {
            return false;
        };
        let threats = self.hostile_fleet_seas(tag);
        let cargo = self
            .embarked_armies(task.carrier)
            .find(|army| army.id == task.army);
        if let Some(army) = cargo {
            task.returning |= fleet.retreating
                || self.fleet_engaged(task.carrier)
                || army.regiments.len() < task.regiments
                || !self.expedition_target(tag, &task.enemy, task.target, army.strength())
                || !self.controls_port(tag, task.port)
                || fleet
                    .movement
                    .as_ref()
                    .is_some_and(|voyage| voyage.path.iter().any(|node| threats.contains(node)));
            if fleet.retreating || self.fleet_engaged(task.carrier) {
                return true;
            }
            if let Some(l) = army.landing {
                if !task.returning {
                    return true;
                }
                let _ = self.cancel_landing(tag, task.carrier, task.army, l.destination);
                return true;
            }
            if task.returning {
                return self.return_expedition(tag, task, date, &threats);
            }
            if fleet.movement.is_some() {
                return true;
            }
            if fleet.province == task.sea
                && self
                    .landing_days(tag, task.carrier, task.army, task.target)
                    .is_ok()
            {
                self.expedition_land(tag, task, task.target, date);
                return true;
            }
            self.expedition_sail(tag, task.carrier, task.sea, date, &threats);
            return true;
        }

        let Some(army) = self
            .army_rows()
            .get(&task.army)
            .filter(|army| army.country == tag)
        else {
            return false;
        };
        if army.province == task.target
            || !self.expedition_target(tag, &task.enemy, task.target, army.strength())
            || !self.controls_port(tag, task.port)
            || self.hostile_present(tag, task.port)
            || self
                .transport_load(task.carrier)
                .is_none_or(|load| load.loaded != 0 || load.capacity < army.regiments.len())
            || army.battle_id().is_some()
            || army.is_exiled()
            || army.is_retreating()
            || fleet.retreating
            || self.fleet_engaged(task.carrier)
        {
            return false;
        }
        if army.movement.is_none()
            && self
                .quote_movement(tag, task.army, task.target, date)
                .is_ok()
        {
            // A previously blocked land route has opened. Release both reservations.
            return false;
        }
        if fleet.province == task.port
            && fleet.movement.is_none()
            && army.province == task.port
            && self.quote_embark(tag, task.carrier, task.army).is_ok()
        {
            // Wait in port, not on exposed transports, until the route is clear.
            if self
                .quote_voyage(tag, task.carrier, task.sea, date)
                .is_ok_and(|voyage| voyage.path.iter().all(|node| !threats.contains(node)))
            {
                return self
                    .execute(
                        Command::EmbarkArmy {
                            country: tag.into(),
                            fleet: task.carrier,
                            army: task.army,
                        },
                        date,
                    )
                    .is_ok();
            }
            return true;
        }
        if army.province != task.port
            && army.movement.is_none()
            && self
                .execute(
                    Command::MoveArmy {
                        country: tag.into(),
                        army_id: task.army,
                        destination: task.port,
                    },
                    date,
                )
                .is_err()
        {
            return false;
        }
        let fleet = &self.fleets()[&task.carrier];
        if let Some(voyage) = &fleet.movement {
            if voyage.path.len() > 1 && voyage.path.iter().any(|node| threats.contains(node)) {
                let next = voyage.path[0];
                self.end_voyage_at_next_leg(tag, task.carrier, next, date);
            }
        } else if fleet.province != task.port {
            self.expedition_sail(tag, task.carrier, task.port, date, &threats);
        }
        true
    }

    fn end_voyage_at_next_leg(
        &mut self,
        tag: &str,
        carrier: u32,
        destination: u32,
        date: GameDate,
    ) {
        let _ = self.execute(
            Command::MoveFleet {
                country: tag.into(),
                fleet: carrier,
                destination,
            },
            date,
        );
    }

    fn return_expedition(
        &mut self,
        tag: &str,
        task: &Expedition,
        date: GameDate,
        threats: &BTreeSet<u32>,
    ) -> bool {
        let fleet = &self.fleets()[&task.carrier];
        if self.controls_port(tag, fleet.province)
            && !self.hostile_present(tag, fleet.province)
            && self
                .quote_landing(tag, task.carrier, task.army, fleet.province)
                .is_ok()
        {
            return !self.expedition_land(tag, task, fleet.province, date);
        }
        let best = self
            .expedition_ports(tag)
            .filter_map(|port| {
                let route = self.quote_voyage(tag, task.carrier, port, date).ok()?;
                route
                    .path
                    .iter()
                    .all(|node| !threats.contains(node))
                    .then_some((route.path.len(), port != task.port, port))
            })
            .min();
        if let Some((_, _, port)) = best {
            self.expedition_sail(tag, task.carrier, port, date, threats);
        } else if let Some(voyage) = &fleet.movement
            && voyage.path.len() > 1
        {
            // Finish the irrevocable current leg and wait there if there is no safe port.
            let next = voyage.path[0];
            self.end_voyage_at_next_leg(tag, task.carrier, next, date);
        }
        true
    }

    fn expedition_sail(
        &mut self,
        tag: &str,
        fleet: u32,
        destination: u32,
        date: GameDate,
        threats: &BTreeSet<u32>,
    ) {
        if self.fleets()[&fleet]
            .movement
            .as_ref()
            .is_some_and(|v| v.path.last() == Some(&destination))
        {
            return;
        }
        if self
            .quote_voyage(tag, fleet, destination, date)
            .is_ok_and(|voyage| voyage.path.iter().all(|node| !threats.contains(node)))
        {
            let _ = self.execute(
                Command::MoveFleet {
                    country: tag.into(),
                    fleet,
                    destination,
                },
                date,
            );
        }
    }

    fn expedition_land(
        &mut self,
        tag: &str,
        task: &Expedition,
        destination: u32,
        date: GameDate,
    ) -> bool {
        self.execute(
            Command::LandArmy {
                country: tag.into(),
                fleet: task.carrier,
                army: task.army,
                destination,
            },
            date,
        )
        .is_ok()
    }
}
