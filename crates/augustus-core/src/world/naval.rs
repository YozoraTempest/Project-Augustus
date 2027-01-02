// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

use super::{World, economy::ForceLimit};
mod attrition;
pub(super) mod blockade;
mod combat;
mod expedition;
mod flagship;
mod protection;
mod transport;
use crate::{
    Command, DirtyDomains as D, Fleet, GameDate, Money, NavalError as E, NavalRules,
    ShipDefinition, ShipKind, ShipOrder, ShipQuote, TimedTask, Voyage,
    compute::{BatchSize, per_owner},
    naval::NavalState,
};

impl NavalRules {
    /// 每港独立计算，自治与本地水手修正合并后只向下取整一次。
    pub fn port_sailor_capacity(
        &self,
        development: crate::Development,
        autonomy_milli: u32,
        local_permille: i64,
    ) -> u32 {
        let full = crate::MAX_AUTONOMY_MILLI;
        let factor = Money::from(full.saturating_sub(autonomy_milli)) / Money::from(full);
        self.port_sailors_with_factor(development, factor, local_permille)
    }

    fn port_sailors_with_factor(
        &self,
        development: crate::Development,
        autonomy_factor: Money,
        local_permille: i64,
    ) -> u32 {
        let base = Money::from(development.total().unwrap_or_default())
            * Money::from(self.sailors_per_development);
        let local = (Money::ONE + Money::new(local_permille, 3)).max(Money::ZERO);
        let capacity = base.saturating_mul(autonomy_factor).saturating_mul(local);
        u32::try_from(capacity.floor()).unwrap_or(u32::MAX)
    }
}

#[derive(Default)]
struct NavalAiRoutes {
    reserved: BTreeSet<u32>,
    threats: BTreeSet<u32>,
    targets: BTreeSet<u32>,
    safe_lengths: BTreeMap<(u32, u32), Option<usize>>,
}

impl World {
    pub fn with_naval_rules(mut self, rules: NavalRules) -> Self {
        self.naval_rules = rules.into();
        self.blockade_cache = Default::default();
        self
    }

    pub fn fleets(&self) -> &BTreeMap<u32, Fleet> {
        &self.naval.fleets
    }
    pub fn port_sea(&self, port: u32) -> Option<u32> {
        self.naval_rules.ports.get(&port).copied()
    }
    pub fn port_anchor(&self, port: u32) -> Option<[u32; 2]> {
        self.naval_rules.port_anchors.get(&port).copied()
    }
    pub fn ship_definition(&self, model: &str) -> Option<&ShipDefinition> {
        self.naval_rules.ships.get(model)
    }
    pub fn ship_queue(&self, port: u32) -> &[ShipOrder] {
        self.naval.orders.get(&port).map_or(&[], Vec::as_slice)
    }
    /// A port contributes to its owner even when another country collects its taxes.
    pub fn province_sailors(&self, id: u32) -> Option<u32> {
        let p = self.province(id)?;
        p.owner.as_ref()?;
        if self.port_sea(id).is_none() || !self.is_city(id) {
            return Some(0);
        }
        let factor = self.autonomy_factor(id, self.autonomy_curve(id).sailors);
        let rate = self
            .province_modifiers(id, p, crate::ModifierKey::LocalSailorsModifier)
            .finish()
            .permille_total;
        Some(
            self.naval_rules
                .port_sailors_with_factor(p.development, factor, rate),
        )
    }

    pub fn sailors(&self, tag: &str) -> (u32, u32) {
        let ports = self
            .owned_land
            .get(tag)
            .into_iter()
            .flatten()
            .filter_map(|&id| self.province_sailors(id))
            .fold(0u32, u32::saturating_add);
        // 各港先结算本地修正。全国平值按人加入一次，再对总额应用全国比例。
        let flat = self.country_flat(tag, crate::ModifierKey::GlobalSailors);
        let factor = self.country_factor(tag, crate::ModifierKey::GlobalSailorsModifier);
        let adjusted = (Money::from(ports) + flat)
            .max(Money::ZERO)
            .saturating_mul(Money::new(factor, 3));
        let capacity = u32::try_from(adjusted.trunc()).unwrap_or(u32::MAX);
        // 省略行只代表港口原有的满额库存，新增容量靠月度恢复填充。
        let available = self.naval.sailors.get(tag).copied().unwrap_or(ports);
        (available.min(capacity), capacity)
    }

    // An absent stock row denotes a full pool. Read it before the first port changes,
    // then write the capped balance once per owner after the entire batch.
    pub(super) fn sailors_before_ports<'a>(
        &self,
        tags: impl Iterator<Item = &'a str>,
    ) -> Vec<(String, u32)> {
        tags.collect::<BTreeSet<_>>()
            .into_iter()
            .map(|tag| (tag.to_owned(), self.sailors(tag).0))
            .collect()
    }

    pub(super) fn stocks_before_local_changes(
        &self,
        ids: impl IntoIterator<Item = u32>,
    ) -> Vec<(String, u32)> {
        self.sailors_before_ports(ids.into_iter().filter_map(|id| {
            self.port_sea(id)?;
            self.provinces[&id].owner.as_deref()
        }))
    }

    pub(super) fn settle_port_stocks(&mut self, stocks: Vec<(String, u32)>) {
        for (tag, available) in stocks {
            self.preserve_sailors(&tag, available);
            self.change_log
                .country(D::MANPOWER | D::MILITARY | D::BLOCKADES, &tag);
        }
    }

    pub(super) fn sailors_before_occupation<'a>(
        &self,
        tags: impl Iterator<Item = &'a str>,
    ) -> Vec<(String, u32)> {
        if !self
            .economy_rules
            .occupied_modifiers
            .contains_key(&crate::ModifierKey::LocalSailorsModifier)
        {
            return Vec::new();
        }
        self.sailors_before_ports(tags.filter(|tag| {
            self.owned_land_provinces(tag).any(|id| {
                let p = &self.provinces[&id];
                self.port_sea(id).is_some() && p.controller != p.owner
            })
        }))
    }

    fn has_global_sailor_modifier(&self, tag: &str) -> bool {
        !self
            .country_flat(tag, crate::ModifierKey::GlobalSailors)
            .is_zero()
            || self.country_rate(tag, crate::ModifierKey::GlobalSailorsModifier) != 0
    }

    // 规则重装可能同时移除旧修正、引入新修正。旧库存须在替换规则前读取。
    pub(super) fn sailors_before_rule_change(
        &self,
        next: &crate::EconomyRules,
    ) -> Vec<(String, u32)> {
        let keys = [
            crate::ModifierKey::GlobalSailors,
            crate::ModifierKey::GlobalSailorsModifier,
            crate::ModifierKey::LocalSailorsModifier,
        ];
        let mut affected = BTreeSet::new();
        if self.economy_rules.local_yields != next.local_yields {
            affected.extend(
                self.naval_rules
                    .ports
                    .keys()
                    .filter_map(|id| self.provinces.get(id)?.owner.as_ref()),
            );
        }
        for rules in [self.economy_rules(), next] {
            let key = crate::ModifierKey::LocalSailorsModifier;
            if rules
                .infrastructure
                .as_ref()
                .is_some_and(|r| r.effects.contains_key(&key))
            {
                affected.extend(self.naval_rules.ports.keys().filter_map(|id| {
                    let p = self.provinces.get(id)?;
                    p.infrastructure.filter(|s| s.levels > 0)?;
                    p.owner.as_ref()
                }));
            }
            if rules.occupied_modifiers.contains_key(&key)
                || rules.devastation_permille.contains_key(&key)
            {
                affected.extend(self.naval_rules.ports.keys().filter_map(|id| {
                    let p = self.provinces.get(id)?;
                    (p.controller != p.owner || self.land_conditions.devastation.contains_key(id))
                        .then_some(p.owner.as_ref()?)
                }));
            }
            if keys
                .iter()
                .any(|key| rules.base_modifiers.contains_key(key))
            {
                affected.extend(self.landed_country_tags());
            }
            for (tag, entries) in &rules.opening_modifiers {
                if entries.iter().any(|entry| keys.contains(&entry.0)) {
                    affected.insert(tag);
                }
            }
        }
        affected
            .into_iter()
            .map(|tag| (tag.clone(), self.sailors(tag).0))
            .collect()
    }

    /// 供投资等改变上限的事务使用。变更前先展开满额省略行，撤效也只截去溢出。
    pub fn change_sailor_capacity<R>(
        &mut self,
        tag: &str,
        change: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let (available, old_cap) = self.sailors(tag);
        let result = change(self);
        let new_cap = self.sailors(tag).1;
        if old_cap != new_cap {
            self.store_sailors(tag, available.min(new_cap), new_cap);
            self.change_log
                .country(D::MANPOWER | D::MILITARY | D::BLOCKADES, tag);
        }
        result
    }

    // 上限提高时保存变更前余额，降低时截断超额部分。
    pub(super) fn preserve_sailors(&mut self, tag: &str, available: u32) {
        let cap = self.sailors(tag).1;
        self.store_sailors(tag, available.min(cap), cap);
    }

    // 修正撤销当天立即记下截断后的库存，避免同日重新激活时取回已经失去的水手。
    pub(super) fn reconcile_sailors(&mut self, tag: &str) {
        let (available, cap) = self.sailors(tag);
        self.store_sailors(tag, available, cap);
    }

    pub(super) fn store_sailors(&mut self, tag: &str, available: u32, cap: u32) {
        let keep = available < cap || self.has_global_sailor_modifier(tag);
        // 缺行按港口原有满额读取。先比较实际存储的行，避免同值写入分离整份海军状态。
        if self.naval.sailors.get(tag).copied() == keep.then_some(available) {
            return;
        }
        if keep {
            self.naval.sailors.insert(tag.to_owned(), available);
        } else {
            self.naval.sailors.remove(tag);
        }
    }

    pub fn controls_port(&self, tag: &str, id: u32) -> bool {
        self.port_sea(id).is_some()
            && self.province(id).is_some_and(|p| {
                p.owner.as_deref() == Some(tag) && p.controller.as_deref() == Some(tag)
            })
    }

    pub fn ship_model(&self, tag: &str, kind: ShipKind) -> Option<&ShipDefinition> {
        let level = self.country(tag)?.dip_tech?;
        self.naval_rules
            .ships
            .values()
            .filter(|s| s.kind == kind && s.dip_tech <= level)
            .max_by_key(|s| (s.dip_tech, &s.id))
    }

    /// 与船厂展示共用，余额和水手不足时仍能查看现价。
    pub fn ship_build_cost(&self, tag: &str, model: &ShipDefinition) -> Money {
        use crate::ModifierKey::*;
        let key = match model.kind {
            ShipKind::Heavy => HeavyShipCost,
            ShipKind::Light => LightShipCost,
            ShipKind::Galley => GalleyCost,
            ShipKind::Transport => TransportCost,
        };
        let rate = self.country_rate(tag, GlobalShipCost) + self.country_rate(tag, key);
        model.cost * Money::new((1000 + rate).max(0), 3)
    }

    /// 未选港口时仅计国家修正，已选择时叠加封锁延误。工期不含排队等待。
    pub fn ship_build_days(
        &self,
        tag: &str,
        model: &ShipDefinition,
        port: Option<u32>,
    ) -> Option<u32> {
        self.adjusted_ship_days(tag, model.days, port)
    }
    fn adjusted_ship_days(&self, tag: &str, days: u32, port: Option<u32>) -> Option<u32> {
        u32::try_from(
            (Money::from(days)
                * (Money::new(
                    self.country_factor(tag, crate::ModifierKey::GlobalShipRecruitSpeed),
                    3,
                ) + port.map_or(Money::ZERO, |id| {
                    self.local_recruit_time(id, crate::ModifierKey::ShipRecruitSpeed)
                }))
                .max(Money::new(1, 3)))
            .ceil(),
        )
        .ok()
    }

    pub fn quote_ship(
        &self,
        tag: &str,
        port: u32,
        kind: ShipKind,
        date: GameDate,
    ) -> Result<ShipQuote, E> {
        self.quote_ship_with_terms(tag, port, kind, date, None)
    }
    pub(super) fn quote_ship_with_terms(
        &self,
        tag: &str,
        port: u32,
        kind: ShipKind,
        date: GameDate,
        terms: Option<super::revolution::guard::ConstructionTerms>,
    ) -> Result<ShipQuote, E> {
        self.ship_order_quote(tag, port, kind, date, |model| {
            let mut cost = self.ship_build_cost(tag, model);
            let mut sailors = model.sailors;
            if let Some(terms) = terms {
                cost = cost.checked_mul(terms.cost).ok_or(E::Limit)?;
                sailors = Money::from(sailors)
                    .checked_mul(terms.personnel)
                    .and_then(|v| v.ceil().try_into().ok())
                    .ok_or(E::Limit)?;
            }
            Ok((cost, sailors, model.days))
        })
    }
    fn ship_order_quote(
        &self,
        tag: &str,
        port: u32,
        kind: ShipKind,
        date: GameDate,
        terms: impl FnOnce(&ShipDefinition) -> Result<(Money, u32, u32), E>,
    ) -> Result<ShipQuote, E> {
        let country = self.country(tag).ok_or(E::Country)?;
        self.port_sea(port).ok_or(E::Port)?;
        if !self.controls_port(tag, port) {
            return Err(E::Control);
        }
        if self
            .ship_queue(port)
            .first()
            .is_some_and(|order| order.country != tag)
        {
            return Err(E::Queue);
        }
        let model = self.ship_model(tag, kind).ok_or(E::Technology)?;
        let available = country.finances.treasury();
        let (cost, sailors, base_days) = terms(model)?;
        if available < cost {
            return Err(E::Funds { cost, available });
        }
        let (available, _) = self.sailors(tag);
        if available < sailors {
            return Err(E::Sailors {
                cost: sailors,
                available,
            });
        }
        self.naval.last_id.checked_add(1).ok_or(E::Limit)?;
        let tail = self
            .ship_queue(port)
            .last()
            .map(|order| order.task.completes_on);
        let days = self
            .adjusted_ship_days(tag, base_days, Some(port))
            .ok_or(E::Limit)?;
        let task = TimedTask::append(date, tail, days).ok_or(E::Limit)?;
        Ok(ShipQuote {
            model: model.id.clone(),
            cost,
            sailors,
            task,
        })
    }

    pub(crate) fn start_ship(
        &mut self,
        tag: &str,
        port: u32,
        kind: ShipKind,
        date: GameDate,
    ) -> Result<(), E> {
        let quote = self.quote_ship(tag, port, kind, date)?;
        self.commit_ship(tag, port, quote);
        Ok(())
    }

    pub(super) fn commit_ship(&mut self, tag: &str, port: u32, quote: ShipQuote) {
        let site_order = self.next_site_order(port);
        let sailors_left = self.sailors(tag).0 - quote.sailors;
        self.countries
            .get_mut(tag)
            .unwrap()
            .finances
            .spend(quote.cost);
        let state = &mut *self.naval;
        state.sailors.insert(tag.to_owned(), sailors_left);
        state.last_id += 1;
        state.orders.entry(port).or_default().push(ShipOrder {
            flagship_payment: None,
            site_order,
            id: state.last_id,
            country: tag.to_owned(),
            model: quote.model,
            task: quote.task,
        });
        self.change_log.province(
            D::MILITARY | D::BLOCKADES | D::TREASURY | D::MANPOWER,
            port,
            Some(tag),
        );
    }

    fn fleet(&self, tag: &str, id: u32) -> Result<&Fleet, E> {
        self.fleets()
            .get(&id)
            .filter(|fleet| fleet.country == tag)
            .ok_or(E::Fleet)
            .and_then(|fleet| {
                if fleet.retreating || self.fleet_engaged(id) {
                    Err(E::Engaged)
                } else {
                    Ok(fleet)
                }
            })
    }

    pub fn naval_path(&self, tag: &str, source: u32, destination: u32) -> Result<Vec<u32>, E> {
        self.naval_path_avoiding(tag, source, destination, &BTreeSet::new())
    }

    fn naval_path_avoiding(
        &self,
        tag: &str,
        source: u32,
        destination: u32,
        avoid: &BTreeSet<u32>,
    ) -> Result<Vec<u32>, E> {
        let from = self.port_sea(source).unwrap_or(source);
        let to = self.port_sea(destination).unwrap_or(destination);
        if source == destination
            || !self.naval_rules.sea_edges.contains_key(&from)
            || !self.naval_rules.sea_edges.contains_key(&to)
            || avoid.contains(&to)
            || (to != destination && !self.controls_port(tag, destination))
        {
            return Err(E::Route);
        }
        let mut path = self.route_to_sea(source, avoid, |sea| sea == to)?;
        if to != destination {
            path.push(destination);
        }
        Ok(path)
    }

    // A single search returns the closest safe destination, breaking distance ties by sea ID.
    fn route_to_sea(
        &self,
        source: u32,
        avoid: &BTreeSet<u32>,
        destination: impl Fn(u32) -> bool,
    ) -> Result<Vec<u32>, E> {
        let from = self.port_sea(source).unwrap_or(source);
        if !self.naval_rules.sea_edges.contains_key(&from) {
            return Err(E::Route);
        }
        let mut pending = BinaryHeap::from([Reverse((0u64, from))]);
        let mut steps = BTreeMap::from([(from, (0, from))]);
        while let Some(Reverse((cost, current))) = pending.pop() {
            if destination(current) && !avoid.contains(&current) {
                let mut path = vec![current];
                while *path.last().unwrap() != from {
                    path.push(steps[path.last().unwrap()].1);
                }
                path.reverse();
                if from == source {
                    path.remove(0);
                }
                return Ok(path);
            }
            if steps[&current].0 != cost {
                continue;
            }
            for (&next, &distance) in &self.naval_rules.sea_edges[&current] {
                if avoid.contains(&next) {
                    continue;
                }
                let penalty = if self
                    .naval_rules
                    .coastal_supply
                    .as_ref()
                    .is_some_and(|coast| !coast.contains_key(&next))
                {
                    self.naval_rules.open_sea_path_penalty.max(1)
                } else {
                    1
                };
                let next_cost = cost.saturating_add(u64::from(distance) * u64::from(penalty));
                if steps
                    .get(&next)
                    .is_none_or(|&(previous, _)| next_cost < previous)
                {
                    steps.insert(next, (next_cost, current));
                    pending.push(Reverse((next_cost, next)));
                }
            }
        }
        Err(E::Route)
    }

    fn naval_leg(&self, fleet: &Fleet, target: u32, date: GameDate) -> Result<TimedTask, E> {
        let speed = fleet
            .ships
            .iter()
            .map(|(&id, ship)| self.naval_rules.ships[ship].speed + self.ship_effects(id).speed)
            .min()
            .unwrap();
        let speed = ((speed
            + Money::new(
                self.leader_rate(fleet.admiral, "movement_speed_in_fleet_modifier"),
                3,
            ))
            * Money::new(
                1000 + self.leader_rate(fleet.admiral, "movement_speed")
                    + i64::from(
                        fleet
                            .admiral
                            .and_then(|a| self.generals().get(&a))
                            .map_or(0, |l| l.maneuver),
                    ) * 50,
                3,
            ))
        .max(Money::new(1, 3));
        let port = if self.port_sea(fleet.province) == Some(target) {
            Some(fleet.province)
        } else if self.port_sea(target) == Some(fleet.province) {
            Some(target)
        } else {
            None
        };
        let distance = if let Some(port) = port {
            self.naval_rules.port_distances.get(&port).copied()
        } else {
            Some(
                *self
                    .naval_rules
                    .sea_edges
                    .get(&fleet.province)
                    .and_then(|e| e.get(&target))
                    .ok_or(E::Route)?,
            )
        };
        let days = if let Some(distance) = distance {
            u32::try_from((Money::from(distance) / speed).ceil())
                .map_err(|_| E::Limit)?
                .max(1)
        } else {
            1
        };
        let days = if self.charts_new_water(fleet, target) {
            let factor = self.naval_rules.exploration_travel_time.unwrap_or(1).max(1);
            days.checked_mul(factor).ok_or(E::Limit)?
        } else {
            days
        };
        TimedTask::new(date, date.checked_add_days(days).ok_or(E::Limit)?).ok_or(E::Limit)
    }

    pub fn quote_voyage(
        &self,
        tag: &str,
        id: u32,
        destination: u32,
        date: GameDate,
    ) -> Result<Voyage, E> {
        let fleet = self.fleet(tag, id)?;
        let voyage = if let Some(current) = &fleet.movement {
            // Preserve progress on the current leg, even when given a new destination.
            let next = current.path[0];
            if self.port_sea(next).is_some() && next != destination {
                return Err(E::Stationary);
            }
            let mut path = if next == destination {
                Vec::new()
            } else {
                self.naval_path(tag, next, destination)?
            };
            path.insert(0, next);
            Voyage {
                path,
                leg: current.leg,
            }
        } else {
            let path = self.naval_path(tag, fleet.province, destination)?;
            Voyage {
                leg: self.naval_leg(fleet, path[0], date)?,
                path,
            }
        };
        Ok(voyage)
    }

    pub(crate) fn move_fleet(
        &mut self,
        tag: &str,
        id: u32,
        destination: u32,
        date: GameDate,
    ) -> Result<(), E> {
        let voyage = self.quote_voyage(tag, id, destination, date)?;
        self.clear_protection(id);
        self.start_voyage(id, voyage);
        Ok(())
    }

    /// 取消仍在 `origin` 且当前航段尚未前进的手动移动；过期命令不改变航线。
    pub(crate) fn cancel_fleet_movement(
        &mut self,
        tag: &str,
        id: u32,
        origin: u32,
        date: GameDate,
    ) -> Result<(), E> {
        let fleet = self.fleet(tag, id)?;
        if fleet.province == origin
            && fleet.mission.is_none()
            && fleet
                .movement
                .as_ref()
                .is_some_and(|voyage| voyage.leg.started_on == date)
        {
            self.naval.fleets.get_mut(&id).unwrap().movement = None;
            self.change_log.country(D::MILITARY, tag);
        }
        Ok(())
    }

    fn start_voyage(&mut self, id: u32, voyage: Voyage) {
        self.abort_landings(id);
        self.naval.fleets.get_mut(&id).unwrap().movement = Some(voyage);
        self.change_log
            .country(D::MILITARY | D::BLOCKADES, &self.naval.fleets[&id].country);
    }

    pub(crate) fn merge_fleets(&mut self, tag: &str, id: u32, other: u32) -> Result<(), E> {
        let left = self.fleet(tag, id)?;
        let right = self.fleet(tag, other)?;
        if id == other
            || left.movement.is_some()
            || right.movement.is_some()
            || left.province != right.province
        {
            return Err(E::Stationary);
        }
        if left.explorer && right.explorer {
            return Err(E::ExplorerAssigned);
        }
        self.abort_landings(other);
        if let Some(cargo) = self.naval.cargo.remove(&other) {
            self.naval.cargo.entry(id).or_default().extend(cargo);
        }
        if let Some(months) = self.naval.months_at_sea.remove(&other) {
            let elapsed = self.naval.months_at_sea.entry(id).or_default();
            *elapsed = (*elapsed).max(months);
        }
        let other = self.naval.fleets.remove(&other).unwrap();
        let fleet = self.naval.fleets.get_mut(&id).unwrap();
        // 优先保留探险家，其次保留目标舰队的提督。卸任的提督仍在国家名册中。
        if other.explorer || (!fleet.explorer && fleet.admiral.is_none()) {
            fleet.admiral = other.admiral;
            fleet.explorer = other.explorer;
        }
        fleet.flagships.extend(other.flagships);
        fleet.ships.extend(other.ships);
        fleet.condition.extend(other.condition);
        self.remember_fleet_arrival(id);
        if self.naval.cargo.contains_key(&id) || !self.has_light(id) {
            self.clear_protection(id);
        }
        if other.mission.is_some() || self.fleets()[&id].mission.is_some() {
            self.change_log.country(D::TRADE, tag);
        }
        self.change_log.country(D::MILITARY | D::BLOCKADES, tag);
        Ok(())
    }

    pub(crate) fn split_fleet(&mut self, tag: &str, id: u32, ships: Vec<u32>) -> Result<u32, E> {
        let fleet = self.fleet(tag, id)?;
        if fleet.movement.is_some() {
            return Err(E::Stationary);
        }
        let keys = ships.into_iter().collect::<BTreeSet<_>>();
        if keys.is_empty()
            || keys.len() >= fleet.ships.len()
            || !keys.iter().all(|key| fleet.ships.contains_key(key))
        {
            return Err(E::Split);
        }
        let available = self.transport_slots(
            fleet.ships.iter().filter(|(key, _)| !keys.contains(key)),
            &self.naval.special_ships,
        );
        let required = self.transport_load(id).unwrap().loaded;
        if available < required {
            return Err(E::Capacity {
                required,
                available,
            });
        }
        let new_id = self.naval.last_id.checked_add(1).ok_or(E::Limit)?;
        self.naval.last_id = new_id;
        if let Some(&months) = self.naval.months_at_sea.get(&id) {
            self.naval.months_at_sea.insert(new_id, months);
        }
        let fleet = self.naval.fleets.get_mut(&id).unwrap();
        let split = Fleet {
            flagships: keys
                .iter()
                .filter_map(|key| fleet.flagships.remove(key).map(|owner| (*key, owner)))
                .collect(),
            mission: None,
            admiral: None,
            explorer: false,
            country: tag.to_owned(),
            province: fleet.province,
            movement: None,
            retreating: false,
            condition: keys
                .iter()
                .filter_map(|key| {
                    fleet
                        .condition
                        .remove(key)
                        .map(|condition| (*key, condition))
                })
                .collect(),
            ships: keys
                .into_iter()
                .map(|key| (key, fleet.ships.remove(&key).unwrap()))
                .collect(),
        };
        self.naval.fleets.insert(new_id, split);
        if !self.has_light(id) {
            self.clear_protection(id);
        } else if self.fleets()[&id].mission.is_some() {
            self.change_log.country(D::TRADE, tag);
        }
        self.change_log.country(D::MILITARY | D::BLOCKADES, tag);
        Ok(new_id)
    }

    pub fn country_naval_force_limit(&self, tag: &str) -> Option<u64> {
        self.country(tag)?;
        Some(self.force_limit(tag, ForceLimit::Naval))
    }

    pub(super) fn annual_naval_maintenance(&self, tag: &str) -> Money {
        self.annual_naval_maintenance_from(
            tag,
            self.fleets().values().filter(|fleet| fleet.country == tag),
            || self.country_naval_force_limit(tag).unwrap_or_default(),
        )
    }

    pub(super) fn annual_naval_maintenance_from<'a>(
        &self,
        tag: &str,
        fleets: impl Iterator<Item = &'a Fleet>,
        limit: impl FnOnce() -> u64,
    ) -> Money {
        let mut count = 0u64;
        let upkeep: Money = fleets
            .flat_map(|fleet| fleet.ships.values())
            .inspect(|_| count += 1)
            .map(|model| self.naval_rules.ships[model].annual_maintenance)
            .sum();
        let tech = self.country(tag).and_then(|c| c.dip_tech).unwrap_or(0);
        if count == 0 {
            return Money::ZERO;
        }
        let limit = limit().max(1);
        let excess = Money::from(count.saturating_sub(limit))
            * self.military_rules.naval_forcelimit_extra_cost_factor
            / Money::from(limit);
        upkeep
            * Money::new(
                self.country_factor(tag, crate::ModifierKey::NavalMaintenanceModifier),
                3,
            )
            * (Money::ONE + excess)
            * (Money::ONE + self.naval_rules.tech_maintenance * Money::from(tech))
    }

    pub(super) fn monthly_sailors(&self, tag: &str, cap: u32) -> u32 {
        if cap == 0 {
            0
        } else {
            let base = (cap / self.naval_rules.recovery_months.max(1))
                .max(self.naval_rules.min_monthly_sailors);
            let speed = self.country_factor(tag, crate::ModifierKey::SailorsRecoverySpeed);
            u32::try_from(i128::from(base) * i128::from(speed) / 1000).unwrap_or(u32::MAX)
        }
    }
    fn sailor_upkeep(&self, fleet: &Fleet) -> Money {
        fleet
            .ships
            .values()
            .map(|m| {
                Money::from(self.naval_rules.ships[m].sailors) * self.naval_rules.sailor_upkeep
            })
            .sum()
    }

    pub(super) fn sailors_before_reinforcement(&self, tag: &str) -> u32 {
        let (old, cap) = self.sailors(tag);
        let upkeep: Money = self
            .fleets()
            .values()
            .filter(|f| f.country == tag && self.port_sea(f.province).is_none())
            .map(|f| self.sailor_upkeep(f))
            .sum();
        old.saturating_add(self.monthly_sailors(tag, cap))
            .saturating_sub(u32::try_from(upkeep.ceil()).unwrap_or(u32::MAX))
            .min(cap)
    }
    pub(crate) fn recover_sailors(&mut self) {
        let mut at_sea = BTreeMap::<String, Money>::new();
        for fleet in self
            .fleets()
            .values()
            .filter(|f| self.port_sea(f.province).is_none())
        {
            *at_sea.entry(fleet.country.clone()).or_default() += self.sailor_upkeep(fleet);
        }
        // 常驻、政策等来源可能没有触发库存写入。让这些国家从港口余额开始正常恢复。
        let unrecorded = self.landed_country_tags().filter(|tag| {
            !self.naval.sailors.contains_key(*tag) && self.has_global_sailor_modifier(tag)
        });
        let tags: BTreeSet<_> = self
            .naval
            .sailors
            .keys()
            .chain(unrecorded)
            .chain(at_sea.keys())
            .cloned()
            .collect();
        let mut shortages = BTreeMap::new();
        for tag in tags {
            let (old, cap) = self.sailors(&tag);
            let recovery = self.monthly_sailors(&tag, cap);
            let upkeep: u32 = at_sea
                .get(&tag)
                .copied()
                .unwrap_or_default()
                .ceil()
                .try_into()
                .unwrap_or(u32::MAX);
            let stocked = old.saturating_add(recovery);
            let new = stocked.saturating_sub(upkeep).min(cap);
            if upkeep > stocked && self.naval_rules.sailor_shortage_attrition > Money::ZERO {
                let lack = Money::from(upkeep - stocked) / Money::from(upkeep);
                shortages.insert(tag.clone(), lack);
            }
            self.store_sailors(&tag, new, cap);
            if old != new {
                self.change_log.country(D::MANPOWER, &tag);
            }
        }
        self.settle_naval_attrition(&shortages);
    }

    pub(crate) fn advance_navy(&mut self, date: GameDate) {
        let arrivals: Vec<_> = self
            .fleets()
            .iter()
            .filter_map(|(&id, fleet)| {
                let voyage = fleet.movement.as_ref()?;
                voyage.leg.is_complete(date).then_some(id)
            })
            .collect();
        for id in arrivals {
            if self.fleet_engaged(id) {
                continue;
            }
            let fleet = &self.fleets()[&id];
            let arrival = fleet.movement.as_ref().unwrap().path[0];
            let country = fleet.country.clone();
            let landed = self.port_sea(arrival).is_none() || self.controls_port(&country, arrival);
            let fleet = self.naval.fleets.get_mut(&id).unwrap();
            let mut voyage = fleet.movement.take().unwrap();
            voyage.path.remove(0);
            if landed {
                fleet.province = arrival;
            }
            if landed {
                if self.port_sea(arrival).is_some() {
                    self.naval.months_at_sea.remove(&id);
                }
                self.remember_fleet_arrival(id);
            }
            if landed
                && let Some(&next) = voyage.path.first()
                && let Ok(leg) = self.naval_leg(&self.fleets()[&id], next, date)
            {
                voyage.leg = leg;
                self.naval.fleets.get_mut(&id).unwrap().movement = Some(voyage);
            }
            let domains = D::MILITARY | D::BLOCKADES | D::TRADE | D::MODIFIERS;
            self.change_log.country(domains | D::PROVINCE_ECO, &country);
        }
        self.patrol_trade(date);
        let ports: Vec<_> = self.naval.orders.keys().copied().collect();
        for port in ports {
            let orders = &self.naval.orders[&port];
            let tag = &orders[0].country;
            if !self.controls_port(tag, port) {
                let tag = tag.clone();
                for order in self.naval.orders.remove(&port).unwrap() {
                    self.naval.special_ships.remove(&order.id);
                    self.naval.ship_payments.remove(&order.id);
                }
                self.change_log
                    .province(D::MILITARY | D::BLOCKADES, port, Some(&tag));
                continue;
            }
            let count = orders.partition_point(|order| order.task.is_complete(date));
            if count == 0 {
                continue;
            }
            let tag = tag.clone();
            let ready = if count == orders.len() {
                self.naval.orders.remove(&port).unwrap()
            } else {
                self.naval
                    .orders
                    .get_mut(&port)
                    .unwrap()
                    .drain(..count)
                    .collect()
            };
            for order in ready {
                let mut condition = BTreeMap::new();
                if let Some(class) = self.special_ship_class(order.id)
                    && let Some(terms) = self.special_construction_terms(class.id())
                {
                    let points = |v: Money| u32::try_from((Money::from(1000) * v).trunc()).unwrap();
                    let health = crate::ShipCondition {
                        hull: points(terms.strength),
                        morale: points(terms.morale),
                    };
                    if health != crate::ShipCondition::default() {
                        condition.insert(order.id, health);
                    }
                }
                self.naval.ship_payments.remove(&order.id);
                self.naval.fleets.insert(
                    order.id,
                    Fleet {
                        flagships: order
                            .flagship_payment
                            .map(|_| (order.id, order.country.clone()))
                            .into_iter()
                            .collect(),
                        mission: None,
                        admiral: None,
                        explorer: false,
                        country: order.country,
                        province: port,
                        ships: BTreeMap::from([(order.id, order.model)]),
                        movement: None,
                        condition,
                        retreating: false,
                    },
                );
            }
            self.change_log
                .province(D::MILITARY | D::BLOCKADES | D::TREASURY, port, Some(&tag));
        }
        self.resolve_naval_combat(date);
    }

    pub(crate) fn direct_naval_ai(&mut self, humans: &[&str], date: GameDate) {
        if self.naval_rules.ports.is_empty() {
            return;
        }
        let recalled: Vec<_> = self
            .fleets()
            .iter()
            .filter(|(_, f)| {
                f.mission.is_some()
                    && !humans.contains(&f.country.as_str())
                    && self.wars_of(&f.country).next().is_some()
            })
            .map(|(&id, _)| id)
            .collect();
        for id in recalled {
            self.clear_protection(id);
        }
        self.direct_admirals(humans, date);
        self.direct_expeditions(humans, date);
        let mut sail = Vec::new();
        // 命令提交前位置与敌情不变；目的地仍按舰队编号逐一预留。
        let mut routes = BTreeMap::<&str, NavalAiRoutes>::new();
        let mut at_sea = BTreeMap::<&str, Vec<u32>>::new();
        for fleet in self.fleets().values() {
            if !fleet.retreating
                && self.war_state.by_country.contains_key(&fleet.country)
                && self.naval_rules.sea_edges.contains_key(&fleet.province)
            {
                at_sea
                    .entry(fleet.country.as_str())
                    .or_default()
                    .push(fleet.province);
            }
        }
        let mut banks = None;
        for (&id, fleet) in self.fleets() {
            if fleet.mission.is_some()
                || humans.contains(&fleet.country.as_str())
                || self
                    .naval
                    .expeditions
                    .get(&fleet.country)
                    .is_some_and(|task| task.carrier == id)
                || self.naval.cargo.contains_key(&id)
                || fleet.retreating
            {
                continue;
            }
            let country = fleet.country.as_str();
            let destination = if self.war_state.by_country.contains_key(country) {
                let coast = routes.entry(country).or_insert_with(|| {
                    let banks = banks.get_or_insert_with(|| self.straits_by_controller());
                    let mut coast = NavalAiRoutes::default();
                    for war in self.wars_of(country) {
                        let opposing = war.side_of(country).unwrap().opposite();
                        for enemy in war.participants(opposing).keys() {
                            if let Some(seas) = at_sea.get(enemy.as_str()) {
                                coast.threats.extend(seas);
                            }
                            if let Some(straits) = banks.get(enemy.as_str()) {
                                for &(a, b, sea) in straits {
                                    if !self.controls_both_strait_banks(enemy, war, a, b) {
                                        coast.targets.insert(sea);
                                    }
                                }
                            }
                        }
                    }
                    coast
                });
                let threats = &coast.threats;
                if threats.contains(&fleet.province) {
                    continue;
                }
                if let Some(voyage) = &fleet.movement {
                    coast.reserved.insert(*voyage.path.last().unwrap());
                    continue;
                }
                if coast.targets.contains(&fleet.province) {
                    coast.reserved.insert(fleet.province);
                    continue;
                }
                let best = coast
                    .targets
                    .iter()
                    .copied()
                    .filter(|sea| !coast.reserved.contains(sea))
                    .filter_map(|sea| {
                        let length = *coast
                            .safe_lengths
                            .entry((fleet.province, sea))
                            .or_insert_with(|| {
                                let path = self.naval_path(country, fleet.province, sea).ok()?;
                                path.iter()
                                    .all(|sea| !threats.contains(sea))
                                    .then_some(path.len())
                            });
                        length.map(|len| (len, sea))
                    })
                    .min();
                let destination = best.map(|(_, sea)| sea).or_else(|| {
                    self.port_sea(fleet.province)
                        .filter(|&sea| !threats.contains(&sea))
                });
                if let Some(sea) = destination {
                    coast.reserved.insert(sea);
                }
                destination
            } else if fleet.movement.is_none() {
                self.port_sea(fleet.province)
            } else {
                None
            };
            if let Some(destination) = destination {
                sail.push(Command::MoveFleet {
                    country: fleet.country.clone(),
                    fleet: id,
                    destination,
                });
            }
        }
        drop((routes, at_sea, banks));
        for command in sail {
            let _ = self.execute(command, date);
        }
        if date.day() != 1 {
            return;
        }
        self.direct_flagships(humans, date);
        let mut active: BTreeSet<&str> = self
            .fleets()
            .values()
            .map(|fleet| fleet.country.as_str())
            .chain(
                self.naval
                    .orders
                    .values()
                    .flatten()
                    .map(|order| order.country.as_str()),
            )
            .collect();
        // Queueing ships changes the buyer's cash, sailors and queue, not the
        // operating budgets or trade of other countries.
        let mut candidates = Vec::new();
        for &port in self.naval_rules.ports.keys() {
            let Some(tag) = self.provinces[&port].owner.as_ref() else {
                continue;
            };
            if humans.contains(&tag.as_str())
                || active.contains(tag.as_str())
                || !self.controls_port(tag, port)
            {
                continue;
            }
            // All eligible ports use the same class terms. Consider each country
            // once at its first usable port, in stable province order.
            active.insert(tag.as_str());
            let classes: Vec<_> = [
                ShipKind::Light,
                ShipKind::Galley,
                ShipKind::Transport,
                ShipKind::Heavy,
            ]
            .into_iter()
            .filter_map(|kind| {
                let quote = self.quote_ship(tag, port, kind, date).ok()?;
                if self.countries[tag].finances.treasury() < quote.cost * Money::from(2) {
                    return None;
                }
                let upkeep = self
                    .ship_definition(&quote.model)
                    .unwrap()
                    .annual_maintenance;
                Some((kind, upkeep / Money::from(12)))
            })
            .collect();
            if !classes.is_empty() {
                candidates.push((tag, port, classes));
            }
        }
        if candidates.is_empty() {
            return;
        }
        let trade = self.trade_projection();
        let orders = per_owner(
            &candidates,
            4,
            BatchSize::Ordinary,
            |(tag, _, _)| self.owned_land.get(*tag).map_or(1, BTreeSet::len),
            |(tag, port, classes)| {
                let trade = || trade.income.get(*tag).copied().unwrap_or_default();
                let balance = self
                    .monthly_budget_with_trade(tag, trade)
                    .unwrap()
                    .balance();
                let kinds = classes
                    .iter()
                    .filter_map(|&(kind, upkeep)| (balance > upkeep).then_some(kind))
                    .collect::<Vec<_>>();
                ((*tag).clone(), *port, kinds)
            },
        );
        for (country, province, kinds) in orders {
            for kind in kinds {
                if self.special_units_enabled()
                    && crate::SpecialShip::ALL.into_iter().any(|class| {
                        class.kind() == kind
                            && self
                                .execute(
                                    Command::BuildSpecialShip {
                                        country: country.clone(),
                                        province,
                                        class,
                                    },
                                    date,
                                )
                                .is_ok()
                    })
                {
                    break;
                }
                if self
                    .execute(
                        Command::BuildShip {
                            country: country.clone(),
                            province,
                            kind,
                        },
                        date,
                    )
                    .is_ok()
                {
                    break;
                }
            }
        }
    }

    pub(crate) fn restore_navy(
        &mut self,
        state: NavalState,
        date: GameDate,
    ) -> Result<(), crate::SaveError> {
        let valid_location =
            |id| self.port_sea(id).is_some() || self.naval_rules.sea_edges.contains_key(&id);
        let mut ships = BTreeSet::new();
        let valid_id = |id| id > 0 && id <= state.last_id;
        let valid_leg = |from, to| {
            self.port_sea(from) == Some(to)
                || self.port_sea(to) == Some(from)
                || self
                    .naval_rules
                    .sea_edges
                    .get(&from)
                    .is_some_and(|e| e.contains_key(&to))
        };
        if !self.valid_flagships(&state) {
            return Err(crate::SaveError::InvalidNaval);
        }
        for (&id, fleet) in &state.fleets {
            if !valid_id(id)
                || self.country(&fleet.country).is_none()
                || !valid_location(fleet.province)
                || fleet.ships.is_empty()
                || fleet.condition.iter().any(|(id, condition)| {
                    !fleet.ships.contains_key(id)
                        || condition.hull == 0
                        || condition.hull > 1000
                        || condition.morale > 1000
                })
                || !fleet.ships.iter().all(|(&id, model)| {
                    valid_id(id) && ships.insert(id) && self.ship_definition(model).is_some()
                })
            {
                return Err(crate::SaveError::InvalidNaval);
            }
            if !self.valid_fleet_mission(fleet)
                || (fleet.mission.is_some() && state.cargo.contains_key(&id))
            {
                return Err(crate::SaveError::InvalidNaval);
            }
            if let Some(voyage) = &fleet.movement
                && (voyage.path.is_empty()
                    || voyage.leg.started_on > date
                    || voyage.leg.completes_on <= date
                    || !std::iter::once(fleet.province)
                        .chain(voyage.path.iter().copied())
                        .zip(voyage.path.iter().copied())
                        .all(|(from, to)| valid_leg(from, to))
                    || voyage
                        .path
                        .iter()
                        .rev()
                        .skip(1)
                        .any(|&id| self.port_sea(id).is_some()))
            {
                return Err(crate::SaveError::InvalidNaval);
            }
        }
        for (&port, queue) in &state.orders {
            if self.port_sea(port).is_none()
                || queue.is_empty()
                || queue[0].task.started_on > date
                || !queue.iter().enumerate().all(|(i, q)| {
                    valid_id(q.id)
                        && ships.insert(q.id)
                        && !state.fleets.contains_key(&q.id)
                        && self.country(&q.country).is_some()
                        && self.ship_definition(&q.model).is_some()
                        && q.country == queue[0].country
                        && q.task.completes_on > date
                        && q.task.completes_on > q.task.started_on
                        && (i == 0 || queue[i - 1].task.completes_on == q.task.started_on)
                })
            {
                return Err(crate::SaveError::InvalidNaval);
            }
        }
        for (&ship, loss) in &state.pending_ship_losses {
            if !valid_id(ship)
                || !ships.insert(ship)
                || self.country(&loss.owner).is_none()
                || !state.battles.iter().any(|battle| {
                    battle.war == loss.war
                        && battle.sea == loss.sea
                        && battle.sides.iter().any(|side| {
                            side.countries.contains(&loss.owner)
                                && !side.sunk.contains(&ship)
                                && self
                                    .ship_definition(&loss.model)
                                    .is_some_and(|model| side.ships.get(&ship) == Some(&model.kind))
                        })
                })
            {
                return Err(crate::SaveError::InvalidNaval);
            }
        }
        if !state.special_ships.is_empty() || !state.ship_payments.is_empty() {
            let queued = state
                .orders
                .values()
                .flatten()
                .filter(|q| state.special_ships.contains_key(&q.id));
            if queued.clone().count() != state.ship_payments.len()
                || queued.clone().any(|q| {
                    state.ship_payments.get(&q.id).is_none_or(|(cash, crew)| {
                        *cash < Money::ZERO
                            || state
                                .special_ships
                                .get(&q.id)
                                .and_then(|class| self.special_construction_terms(class.id()))
                                .and_then(|terms| {
                                    Money::from(self.naval_rules.ships[&q.model].sailors)
                                        .checked_mul(terms.personnel)
                                })
                                .and_then(|v| u32::try_from(v.ceil()).ok())
                                != Some(*crew)
                    })
                })
            {
                return Err(crate::SaveError::InvalidNaval);
            }
            let models = state
                .fleets
                .values()
                .flat_map(|fleet| fleet.ships.iter().map(|(&id, m)| (id, m)))
                .chain(state.orders.values().flatten().map(|q| (q.id, &q.model)))
                .chain(
                    state
                        .pending_ship_losses
                        .iter()
                        .map(|(&id, l)| (id, &l.model)),
                )
                .collect::<BTreeMap<_, _>>();
            if !self.special_units_enabled()
                || state.special_ships.iter().any(|(id, class)| {
                    models
                        .get(id)
                        .and_then(|model| self.ship_definition(model))
                        .is_none_or(|def| def.kind != class.kind())
                })
            {
                return Err(crate::SaveError::InvalidNaval);
            }
        }
        if state.sailors.keys().any(|tag| self.country(tag).is_none()) {
            return Err(crate::SaveError::InvalidNaval);
        }
        // Commands between days can invalidate a task. Restore the reservation and
        // let the next AI day handle it, just as in an uninterrupted game.
        if state.expeditions.iter().any(|(tag, task)| {
            self.country(tag).is_none()
                || self.country(&task.enemy).is_none()
                || task.army == 0
                || !valid_id(task.carrier)
                || task.regiments == 0
                || self.port_sea(task.port).is_none()
                || !self.naval_rules.sea_edges.contains_key(&task.sea)
                || !self.is_active_land(task.target)
        }) {
            return Err(crate::SaveError::InvalidNaval);
        }
        for (&id, armies) in &state.cargo {
            let Some(fleet) = state.fleets.get(&id) else {
                return Err(crate::SaveError::InvalidNaval);
            };
            if armies.values().any(|a| {
                a.landing.is_some_and(|l| {
                    fleet.movement.is_some()
                        || l.task.started_on > date
                        || l.task.is_complete(date)
                        || !self.landing_coast(fleet.province, l.destination)
                })
            }) || armies.is_empty()
                || armies
                    .values()
                    .map(|army| army.regiments.len())
                    .sum::<usize>()
                    > self.transport_slots(fleet.ships.iter(), &state.special_ships)
                || armies.values().any(|army| army.country != fleet.country)
            {
                return Err(crate::SaveError::InvalidNaval);
            }
        }
        self.naval = state.into();
        self.blockade_cache = Default::default();
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/naval.rs"]
mod tests;
