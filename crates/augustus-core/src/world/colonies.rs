// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    ColonistTask as Task, ColonizationQuote, ColonyError as E, ColonyProgress, ColonyRules,
    ColonyState, DirtyDomains as D, GameDate, ModifierKey as K, Money,
};
use pathfinding::prelude::{bfs, dijkstra_all};
use std::collections::BTreeMap;
mod colonial_nations;
mod growth;
mod settlement;

impl World {
    pub fn with_colony_rules(mut self, rules: ColonyRules) -> Self {
        self.colony_rules = rules.into();
        self.modifier_keys.sources.take();
        self
    }
    pub fn colony_rules(&self) -> &ColonyRules {
        &self.colony_rules
    }
    pub(crate) fn restore_colonies(
        &mut self,
        state: ColonyState,
        date: GameDate,
    ) -> Result<(), crate::SaveError> {
        let invalid = state.active_colonies.iter().any(|(&id, c)| {
            !self.is_active_land(id)
                || self.provinces[&id].infrastructure.is_some()
                || self.provinces[&id].owner.as_ref() != Some(&c.owner)
                || !(10..1000).contains(&c.population)
                || c.started_on > date
        }) || state.colonists.iter().any(|(tag, tasks)| {
            let mut assigned = std::collections::BTreeSet::new();
            self.country(tag).is_none()
                || tasks.iter().any(|task| {
                    if let Some(target) = task.target()
                        && !assigned.insert(target)
                    {
                        return true;
                    }
                    match *task {
                        Task::Settling { target } => !state.owned(tag, target),
                        Task::Traveling {
                            target,
                            started_on,
                            arrives_on,
                        }
                        | Task::Returning {
                            from: target,
                            started_on,
                            arrives_on,
                        } => {
                            !self.is_active_land(target) || started_on > date || arrives_on <= date
                        }
                    }
                })
        });
        if invalid || !self.valid_native_modifiers(&state) {
            return Err(crate::SaveError::IncompatibleContent);
        }
        self.colonies = state;
        self.reindex_owned_land();
        Ok(())
    }
    pub fn colonies(&self) -> &ColonyState {
        &self.colonies
    }
    pub fn is_city(&self, id: u32) -> bool {
        self.city_province(id, None).is_some()
    }

    pub(super) fn city_province<'a>(
        &'a self,
        id: u32,
        active_land: Option<&'a crate::Province>,
    ) -> Option<&'a crate::Province> {
        let province = active_land.or_else(|| {
            self.province(id).filter(|p| {
                p.kind == crate::ProvinceKind::Land && self.active_provinces.contains(&id)
            })
        })?;
        (province.owner.is_some() && !self.colonies.active_colonies.contains_key(&id))
            .then_some(province)
    }
    pub fn colonist_capacity(&self, tag: &str) -> u32 {
        u32::try_from(self.country_flat(tag, K::Colonists).trunc()).unwrap_or_default()
    }
    pub fn effective_colonial_range(&self, tag: &str) -> u32 {
        let level = self
            .country(tag)
            .and_then(|c| c.dip_tech)
            .unwrap_or_default();
        let base = self.technology_rules.levels[1]
            .get(level as usize)
            .map_or(0, |l| l.colonial_range);
        (i64::from(base) * self.country_factor(tag, K::ColonialRange) / 1000) as u32
    }
    fn colony_count(&self, tag: &str) -> u32 {
        self.colonies
            .active_colonies
            .values()
            .filter(|c| c.owner == tag)
            .count() as u32
    }
    fn monthly_colony_unit_cost(&self, tag: &str) -> Money {
        Money::from(2) * Money::new(self.country_factor(tag, K::ColonyCostModifier), 3)
    }
    pub fn colony_maintenance(&self, tag: &str) -> Money {
        let count = self.colony_count(tag);
        if count == 0 {
            return Money::ZERO;
        }
        let excess = count.saturating_sub(self.colonist_capacity(tag));
        let surcharge = (1..=excess).map(|n| u64::from(n).pow(2)).sum::<u64>();
        self.monthly_colony_unit_cost(tag) * Money::from(u64::from(count) + surcharge)
    }
    pub(super) fn owned_core(&self, tag: &str, id: u32) -> bool {
        self.is_city(id)
            && self.provinces[&id].owner.as_deref() == Some(tag)
            && self.provinces[&id].cores.contains(tag)
    }
    fn direct_land_neighbors(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        self.land_neighbors(id)
            .into_iter()
            .flat_map(|ns| ns.keys().copied())
            .filter(move |&next| self.strait_sea(id, next).is_none())
    }
    fn capital_connected(&self, tag: &str, id: u32) -> bool {
        let Some(cap) = self.countries[tag].capital else {
            return false;
        };
        let continent = |p| {
            self.script_geography
                .get(&p)
                .and_then(|g| g.continent.as_ref())
        };
        continent(id).is_some()
            && continent(id) == continent(cap)
            && self.land_connected_to_capital(tag, id)
    }
    pub(crate) fn land_connected_to_capital(&self, tag: &str, id: u32) -> bool {
        let Some(cap) = self.countries[tag].capital else {
            return false;
        };
        bfs(
            &id,
            |&p| {
                self.direct_land_neighbors(p)
                    .filter(|n| self.provinces[n].owner.as_deref() == Some(tag))
            },
            |&p| p == cap,
        )
        .is_some()
    }
    // Province zero is the virtual origin shared by all owned core ports.
    pub(super) fn colonial_seas(&self, tag: &str) -> BTreeMap<u32, u32> {
        let routes = dijkstra_all(&0, |&p| -> Vec<(u32, u32)> {
            if p == 0 {
                return self
                    .owned_land_provinces(tag)
                    .filter(|&id| self.owned_core(tag, id))
                    .filter_map(|id| self.port_sea(id).map(|s| (s, 0)))
                    .collect();
            }
            self.naval_rules
                .sea_edges
                .get(&p)
                .into_iter()
                .flatten()
                .map(|(&n, &d)| (n, d))
                .collect()
        });
        routes.into_iter().map(|(id, (_, d))| (id, d)).collect()
    }
    pub(super) fn colonial_distance(
        &self,
        tag: &str,
        id: u32,
        seas: &BTreeMap<u32, u32>,
    ) -> Option<u32> {
        if self
            .direct_land_neighbors(id)
            .any(|n| self.owned_core(tag, n))
        {
            return Some(0);
        }
        self.map_contacts(id)
            .iter()
            .copied()
            .chain(self.port_sea(id))
            .filter_map(|p| seas.get(&p).copied())
            .min()
    }
    fn travel_days(&self, d: u32) -> u32 {
        (d * self.colony_rules.travel_milli / 1000).max(1)
    }
    fn eligible_target(&self, tag: &str, id: u32) -> bool {
        self.is_active_land(id)
            && self.provinces[&id].development.total().is_some()
            && (self.provinces[&id].owner.is_none() || self.colonies.owned(tag, id))
            && !self
                .colonies
                .tasks(tag)
                .iter()
                .any(|t| t.target() == Some(id))
    }
    pub fn quote_colonize(&self, tag: &str, id: u32) -> Result<ColonizationQuote, E> {
        if !self.eligible_target(tag, id) {
            return Err(E::Target);
        }
        if self.colonies.tasks(tag).len() >= self.colonist_capacity(tag) as usize {
            return Err(E::Capacity);
        }
        if self.needs_native_policy(tag) {
            return Err(E::NativePolicy);
        }
        if self
            .visibility_for(Some(tag))
            .get(id as usize)
            .copied()
            .unwrap_or_default()
            == 0
        {
            return Err(E::Undiscovered);
        }
        let range = self.effective_colonial_range(tag);
        let distance = self
            .colonial_distance(tag, id, &self.colonial_seas(tag))
            .filter(|&d| d <= range)
            .ok_or(E::Range)?;
        Ok(ColonizationQuote {
            distance,
            range,
            travel_days: self.travel_days(distance),
        })
    }
    pub fn colonial_targets(&self, tag: &str) -> Vec<(u32, u32)> {
        let visibility = self.visibility_for(Some(tag));
        let seas = self.colonial_seas(tag);
        let range = self.effective_colonial_range(tag);
        self.active_provinces
            .iter()
            .filter_map(|&id| {
                if visibility.get(id as usize).copied().unwrap_or_default() == 0
                    || !self.eligible_target(tag, id)
                {
                    return None;
                }
                let distance = self.colonial_distance(tag, id, &seas)?;
                (distance <= range).then_some((id, distance))
            })
            .collect()
    }
    pub(super) fn ai_colony_target(&self, tag: &str, date: GameDate) -> Option<u32> {
        let capacity = self.colonist_capacity(tag);
        let tasks = self.colonies.tasks(tag);
        if tasks.len() >= capacity as usize {
            return None;
        }
        let pending = tasks
            .iter()
            .filter_map(Task::target)
            .filter(|id| self.provinces[id].owner.is_none())
            .count() as u32;
        if self.colony_count(tag) + pending >= capacity
            || self.forecast_country_monthly_budget(tag, date)?.balance()
                < self.monthly_colony_unit_cost(tag) * Money::from(pending + 1)
        {
            return None;
        }
        self.colonial_targets(tag)
            .into_iter()
            .filter(|(id, _)| self.provinces[id].owner.is_none())
            .max_by_key(|&(id, d)| {
                let growth = self
                    .colony_rules
                    .sites
                    .get(&id)
                    .and_then(|site| site.climate.as_ref())
                    .and_then(|name| self.colony_rules.climate_growth.get(name))
                    .copied()
                    .unwrap_or_default();
                (
                    self.provinces[&id].development.total(),
                    growth + self.isolation_growth(tag, id).unwrap_or_default(),
                    std::cmp::Reverse((d, id)),
                )
            })
            .map(|(id, _)| id)
    }
    pub(crate) fn send_colonist(&mut self, tag: String, id: u32, date: GameDate) -> Result<(), E> {
        let q = self.quote_colonize(&tag, id)?;
        let arrives_on = date.checked_add_days(q.travel_days).ok_or(E::Date)?;
        self.change_log.province(D::COLONIES, id, Some(&tag));
        self.colonies
            .colonists
            .entry(tag)
            .or_default()
            .push(Task::Traveling {
                target: id,
                started_on: date,
                arrives_on,
            });
        Ok(())
    }
    fn returning(&self, tag: &str, id: u32, date: GameDate) -> Task {
        let d = self
            .colonial_distance(tag, id, &self.colonial_seas(tag))
            .unwrap_or_default();
        Task::Returning {
            from: id,
            started_on: date,
            arrives_on: date.checked_add_days(self.travel_days(d)).unwrap_or(date),
        }
    }
    pub(crate) fn recall_colonist(&mut self, tag: &str, id: u32, date: GameDate) -> Result<(), E> {
        let index = self
            .colonies
            .tasks(tag)
            .iter()
            .position(|t| t.target() == Some(id))
            .ok_or(E::Unassigned)?;
        self.colonies.colonists.get_mut(tag).unwrap()[index] = self.returning(tag, id, date);
        self.change_log.province(D::COLONIES, id, Some(tag));
        Ok(())
    }
    pub(crate) fn settle_colonist_tasks(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut crate::events::EventSink>,
    ) {
        for (tag, tasks) in std::mem::take(&mut self.colonies.colonists) {
            for task in tasks {
                let task = match task {
                    Task::Returning {
                        arrives_on, from, ..
                    } if arrives_on <= date => {
                        self.change_log.province(D::COLONIES, from, Some(&tag));
                        continue;
                    }
                    Task::Traveling {
                        target, arrives_on, ..
                    } if arrives_on <= date => {
                        let _ = self.transfer_with_hooks(
                            [target],
                            date,
                            sink.as_deref_mut(),
                            |w, s| {
                                w.create_colony(
                                    &tag,
                                    target,
                                    w.colony_rules.initial_population,
                                    date,
                                    s,
                                )
                            },
                        );
                        self.change_log.province(D::COLONIES, target, Some(&tag));
                        if self.colonies.owned(&tag, target) {
                            Task::Settling { target }
                        } else {
                            self.returning(&tag, target, date)
                        }
                    }
                    Task::Settling { target } if !self.colonies.owned(&tag, target) => {
                        self.returning(&tag, target, date)
                    }
                    _ => task,
                };
                self.colonies
                    .colonists
                    .entry(tag.clone())
                    .or_default()
                    .push(task);
            }
        }
    }
    fn colony_changed(&mut self, tag: &str, id: u32) {
        self.reindex_land_changes(super::prosperity::administration::LandChangeReason::Colony(
            id,
        ));
        self.change_log.map_control_provinces.insert(id);
        self.change_log.map_ownership_changed = true;
        self.change_log.province(
            D::COLONIES | D::PROVINCE_ECO | D::MAP_CONTROL | D::TREASURY | D::MANPOWER | D::TRADE,
            id,
            Some(tag),
        );
    }
    pub(crate) fn create_colony(
        &mut self,
        tag: &str,
        id: u32,
        population: u32,
        date: GameDate,
        mut sink: Option<&mut crate::events::EventSink>,
    ) {
        if !self.is_active_land(id)
            || self.provinces[&id].owner.is_some()
            || self.provinces[&id].development.total().is_none()
            || self.country(tag).is_none()
        {
            return;
        }
        self.set_province_controller(id, tag);
        let p = self.provinces.get_mut(&id).unwrap();
        p.owner = Some(tag.into());
        let revealed = p.trade_good.as_deref().is_some_and(|g| g != "unknown");
        self.colonies.active_colonies.insert(
            id,
            ColonyProgress {
                owner: tag.into(),
                population: population.clamp(10, 1000),
                started_on: date,
                native_uprising_cooldown: None,
                trade_good_revealed: revealed,
            },
        );
        self.colony_changed(tag, id);
        self.reconcile_faith_eligibility(tag, date, sink.as_deref_mut());
        self.change_colony_size(id, 0, date, sink);
    }
    pub(crate) fn abandon_colony(&mut self, tag: &str, id: u32, date: GameDate) -> Result<(), E> {
        if !self.colonies.owned(tag, id) {
            return Err(E::Target);
        }
        self.transfer_with_hooks([id], date, None, |w, _| w.remove_colony(tag, id, date))
            .map_err(|_| E::Target)
    }

    fn remove_colony(&mut self, tag: &str, id: u32, date: GameDate) {
        let _ = self.recall_colonist(tag, id, date);
        self.end_native_raids(id, date);
        self.colonies.active_colonies.remove(&id);
        self.clear_rebel_province(id);
        self.change_log.mark(D::REBELS | D::MODIFIERS);
        self.rebels.besiegers.remove(&id);
        self.rebels.occupied_since.remove(&id);
        self.rebels.province_occupiers.remove(&id);
        let p = self.provinces.get_mut(&id).unwrap();
        p.local_autonomy_milli = 0;
        p.autonomy_changed_until = None;
        p.autonomy_action = None;
        p.owner = None;
        p.controller = None;
        p.occupation = None;
        p.siege = None;
        p.trade_good = self
            .colony_rules
            .sites
            .get(&id)
            .and_then(|s| s.original_good.clone());
        self.control_changed = true;
        self.visibility.invalidate_territory();
        self.colony_changed(tag, id);
        self.reconcile_faith_eligibility(tag, date, None);
    }
}
