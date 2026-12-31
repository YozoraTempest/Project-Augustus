// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{Army, CountryMilitary, Leader, REGIMENT_STRENGTH, UnitKind};
use pathfinding::prelude::dijkstra_all;

impl RebelFaction {
    fn hostile_to_state(&self, tag: &str) -> bool {
        self.friend.as_deref() != Some(tag)
            && (self.target_tag.as_deref() != Some(tag) || self.owner_country == tag)
    }
}

impl World {
    pub(super) fn rebel_army(&self, id: u32) -> Option<&RebelFaction> {
        self.rebels
            .factions
            .get(self.rebels.army_factions.get(&id)?)
    }
    pub fn hostile_to_state(&self, id: u32, tag: &str) -> bool {
        let Some(a) = self.army_rows().get(&id) else {
            return false;
        };
        self.rebel_army(id)
            .map_or_else(|| self.at_war(&a.country, tag), |f| f.hostile_to_state(tag))
    }
    pub fn armies_hostile(&self, left: u32, right: u32) -> bool {
        let Some((a, b)) = self
            .army_rows()
            .get(&left)
            .zip(self.army_rows().get(&right))
        else {
            return false;
        };
        match (a.country == REBEL_TAG, b.country == REBEL_TAG) {
            (true, true) => {
                self.rebels.army_factions.get(&left) != self.rebels.army_factions.get(&right)
            }
            (false, true) => self.hostile_to_state(right, &a.country),
            _ => self.hostile_to_state(left, &b.country),
        }
    }
    pub fn same_battle_side(&self, left: u32, right: u32) -> bool {
        let Some((a, b)) = self
            .army_rows()
            .get(&left)
            .zip(self.army_rows().get(&right))
        else {
            return false;
        };
        match (a.country == REBEL_TAG, b.country == REBEL_TAG) {
            (true, true) => {
                self.rebels.army_factions.get(&left) == self.rebels.army_factions.get(&right)
            }
            (false, false) => self.same_war_side(&a.country, &b.country),
            _ => false,
        }
    }
    pub fn army_hostile_to_controller(&self, id: u32, p: u32) -> bool {
        let Some(controller) = self.province(p).and_then(|p| p.controller.as_deref()) else {
            return false;
        };
        if controller == REBEL_TAG {
            let occupier = self.rebels.province_occupiers.get(&p);
            return self.army_rows().get(&id).is_some_and(|a| {
                if a.country == REBEL_TAG {
                    return self.rebels.army_factions.get(&id) != occupier;
                }
                occupier
                    .and_then(|f| self.rebels.factions.get(f))
                    .is_none_or(|f| f.hostile_to_state(&a.country))
            });
        }
        self.hostile_to_state(id, controller)
    }
    pub(crate) fn military_tag(&self, id: u32) -> &str {
        self.rebel_army(id).map_or_else(
            || self.army_rows()[&id].country.as_str(),
            |f| &f.owner_country,
        )
    }
    pub fn army_military_stats(&self, id: u32) -> Option<&CountryMilitary> {
        self.army_rows().get(&id)?;
        self.country_military(self.military_tag(id))
    }
    fn revolt_morale(&self, f: &RebelFaction) -> u32 {
        let stats = self.country_military(&f.owner_country);
        let base = stats
            .and_then(CountryMilitary::morale_milli)
            .or_else(|| self.military_rules.combat.morale_milli())
            .unwrap();
        let tech = self.countries[&f.owner_country]
            .mil_tech
            .or_else(|| stats.map(|s| s.level))
            .unwrap_or_default();
        (u64::from(base)
            * u64::from(self.rebel_rules.types[&f.kind].morale_permille)
            * u64::from(1000 + tech * self.rebel_rules.morale_per_tech)
            / 1000000) as u32
    }
    pub fn army_morale_milli(&self, id: u32) -> u32 {
        if let Some(f) = self.rebel_army(id) {
            return self.revolt_morale(f);
        }
        self.army_rows().get(&id).map_or_else(
            || self.military_rules.combat.morale_milli().unwrap(),
            |a| {
                (i64::from(self.country_morale_milli(&a.country))
                    * (1000 + self.leader_rate(a.general, "land_morale"))
                    / 1000)
                    .clamp(1, i64::from(u32::MAX)) as u32
            },
        )
    }
    pub fn rebel_regiments(&self, id: u32, scale: u32) -> Option<u32> {
        let f = self.rebels.factions.get(&id)?;
        let count = ((self.rebel_rules.revolt_base as u64
            + self.development(f) * u64::from(self.rebel_rules.development_multiplier) / 1000)
            .clamp(3, 60) as u32
            * scale
            / 1000)
            .max(1);
        Some(count)
    }
    pub(super) fn spawn_stack(&mut self, id: u32, p: u32, scale: u32, date: GameDate) {
        let count = self.rebel_regiments(id, scale).unwrap();
        self.spawn_regiments(id, p, count, date);
    }
    pub(super) fn spawn_regiments(&mut self, id: u32, p: u32, count: u32, date: GameDate) {
        let f = &self.rebels.factions[&id];
        let def = &self.rebel_rules.types[&f.kind];
        let cav = count * u32::from(def.cavalry_pct) / 100;
        let art = if self
            .country_military(&f.owner_country)
            .and_then(|m| m.unit(UnitKind::Artillery))
            .is_some()
        {
            count * u32::from(def.artillery_pct) / 100
        } else {
            0
        };
        let morale = self.revolt_morale(f);
        let regiments = (0..count)
            .map(|n| {
                let kind = if n < cav {
                    UnitKind::Cavalry
                } else if n < cav + art {
                    UnitKind::Artillery
                } else {
                    UnitKind::Infantry
                };
                self.fresh_regiment(&f.owner_country, kind, REGIMENT_STRENGTH, morale)
            })
            .collect();
        let general = (def.general || f.leader.is_some()).then(|| {
            let gid = self.military.next_general_id;
            self.military.next_general_id += 1;
            let max_pips = self.military_rules.leader_max_pips;
            let mut pip = || self.rebels.rng.next_bounded(4) as u8;
            self.military.generals.insert(
                gid,
                Leader {
                    is_admiral: false,
                    personality: None,
                    commissioned: None,
                    country: REBEL_TAG.into(),
                    fire: pip().min(max_pips),
                    shock: pip().min(max_pips),
                    maneuver: pip().min(max_pips),
                    siege: (pip() / 2).min(max_pips),
                    history: None,
                },
            );
            gid
        });
        let aid = self.military.next_army_id;
        self.military.next_army_id += 1;
        let country_number = self.available_army_numbers(REBEL_TAG).next().unwrap();
        self.military.armies.insert(
            aid,
            Army {
                id: aid,
                country: REBEL_TAG.into(),
                country_number,
                home_province: p,
                province: p,
                regiments,
                movement: None,
                battle_id: None,
                retreating: false,
                landing: None,
                retreat_shattered: Some(false),
                exiled: false,
                retreat_previous: None,
                retreat_return: None,
                general,
            },
        );
        let rebels = &mut *self.rebels;
        rebels.army_factions.insert(aid, id);
        let faction = rebels.factions.get_mut(&id).unwrap();
        self.change_log
            .army(D::MILITARY | D::REBELS, aid, &faction.owner_country);
        faction.progress = 0;
        self.engage_province(p, date, aid, None, None);
    }
    pub(crate) fn forget_rebel_army(&mut self, a: &Army) {
        if let Some(id) = self.rebels.army_factions.remove(&a.id()) {
            if let Some(g) = a.general_id() {
                self.military.generals.remove(&g);
            }
            self.change_log.army(
                D::MILITARY | D::REBELS,
                a.id(),
                &self.rebels.factions[&id].owner_country,
            );
        }
    }
    pub(crate) fn rebel_retreat(&self, id: u32) -> Option<u32> {
        let f = self.rebel_army(id)?;
        if !self.rebel_rules.types[&f.kind].resilient {
            return None;
        }
        self.land_neighbors(self.army_rows()[&id].province)?
            .keys()
            .copied()
            .find(|p| {
                self.provinces[p].owner.as_ref() == Some(&f.owner_country)
                    && !self
                        .army_rows()
                        .values()
                        .any(|a| a.province == *p && self.armies_hostile(id, a.id()))
            })
    }
    fn rebel_step(&self, aid: u32, id: u32) -> Option<u32> {
        let army = &self.army_rows()[&aid];
        let start = army.province;
        if self.rebels.factions[&id].kind == NATIVE_RAID_KIND {
            return None;
        }
        let tag = &self.rebels.factions[&id].owner_country;
        if army.is_retreating()
            || army.battle_id().is_some()
            || army.movement.is_some()
            || self.army_hostile_to_controller(aid, start)
        {
            return None;
        }
        let capital = self.countries[tag].capital;
        let held = |p: &u32| self.rebels.province_occupiers.get(p) == Some(&id);
        let paths = dijkstra_all(&start, |p| {
            self.land_neighbors(*p)
                .into_iter()
                .flatten()
                .filter(|(n, _)| {
                    (*p == start || held(p)) && self.provinces[n].owner.as_ref() == Some(tag)
                })
                .map(|(&n, &cost)| (n, cost))
                .collect::<Vec<_>>()
        });
        let mut next = *paths
            .iter()
            .filter(|(p, _)| !held(p))
            .min_by_key(|(p, (_, cost))| {
                (
                    *cost,
                    Some(**p) != capital,
                    self.province_is_fortified(**p),
                    **p,
                )
            })?
            .0;
        while paths[&next].0 != start {
            next = paths[&next].0;
        }
        Some(next)
    }
    pub(super) fn direct_rebels(&mut self, date: GameDate) {
        let orders: Vec<_> = self
            .rebels
            .army_factions
            .iter()
            .filter_map(|(&a, &id)| Some((a, self.rebel_step(a, id)?)))
            .collect();
        for (a, p) in orders {
            if self.move_army(REBEL_TAG, a, p, date).is_ok() {
                self.change_log.army(D::MILITARY, a, REBEL_TAG);
            }
        }
    }
}
