// SPDX-License-Identifier: GPL-3.0-only
use super::World;
use super::prosperity::administration::LandStatus;
use crate::{
    DirtyDomains as D, ModifierAccumulator, ModifierEntry, ModifierKey as K, ModifierScope,
    ModifierSource, ModifierValue, MonarchPowerKind, Money, PoliticsError as E,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default)]
pub struct TradeCenter {
    pub name: String,
    pub development: u64,
    pub cost: u32,
    pub province: BTreeMap<K, ModifierValue>,
    pub state: BTreeMap<K, ModifierValue>,
    pub global: BTreeMap<K, ModifierValue>,
}
#[derive(Debug, Clone)]
pub struct CapitalRules {
    pub base: u32,
    pub extra: u32,
    pub distance: u32,
    pub distance_cap: u32,
    pub port: u32,
    pub centers: BTreeMap<(bool, u8), TradeCenter>,
}
impl Default for CapitalRules {
    fn default() -> Self {
        Self {
            base: 200,
            extra: 20,
            distance: 10,
            distance_cap: 300,
            port: 200,
            centers: Default::default(),
        }
    }
}
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeCentersAndPorts {
    pub levels: BTreeMap<u32, u8>,
    pub independent_trade_ports: BTreeMap<String, u32>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapitalAction {
    MoveCapital,
    MoveTradePort,
    UpgradeTradeCenter,
}
impl World {
    pub fn with_capital_rules(mut self, rules: CapitalRules) -> Self {
        self.capital_rules = rules.into();
        self
    }
    pub fn capture_trade_centers_and_ports(&self) -> TradeCentersAndPorts {
        let mut saved = self.trade_sites.clone();
        saved.levels.extend(&self.institutions.trade_center_levels);
        saved
    }
    pub fn restore_trade_centers_and_ports(
        &mut self,
        saved: TradeCentersAndPorts,
    ) -> Result<(), String> {
        if saved
            .levels
            .iter()
            .any(|(&id, &l)| !self.valid_center_level(id, l) || l == self.historical_level(id))
            || saved.independent_trade_ports.iter().any(|(tag, &id)| {
                !self.valid_trade_port(tag, id)
                    || self.country(tag).is_none_or(|c| c.capital == Some(id))
            })
        {
            return Err("invalid trade center or independent trade port".into());
        }
        self.trade_sites.independent_trade_ports = saved.independent_trade_ports;
        self.trade_sites.levels.clear();
        self.institutions.trade_center_levels.clear();
        for (id, level) in saved.levels {
            self.store_center_level(id, level);
        }
        Ok(())
    }
    fn historical_level(&self, id: u32) -> u8 {
        self.institution_rules
            .trade_centers
            .get(&id)
            .copied()
            .unwrap_or_default()
    }
    pub fn trade_center_ids(&self) -> impl Iterator<Item = &u32> {
        self.institution_rules
            .trade_centers
            .keys()
            .chain(
                self.trade_sites
                    .levels
                    .keys()
                    .filter(|id| !self.institution_rules.trade_centers.contains_key(id)),
            )
            .filter(|&&id| self.trade_center_level(id) > 0)
    }
    pub fn trade_center(&self, id: u32) -> Option<&TradeCenter> {
        self.center(id, self.trade_center_level(id))
    }
    fn center(&self, id: u32, level: u8) -> Option<&TradeCenter> {
        if level == 0 {
            return None;
        }
        self.capital_rules
            .centers
            .get(&(self.port_sea(id).is_some(), level))
    }
    fn add_center(
        &self,
        id: u32,
        key: K,
        scope: ModifierScope,
        select: impl FnOnce(&TradeCenter) -> &BTreeMap<K, ModifierValue>,
        m: &mut ModifierAccumulator,
    ) {
        if let Some(center) = self.trade_center(id)
            && let Some(&value) = select(center).get(&key)
        {
            m.push(ModifierEntry {
                scope,
                source: ModifierSource::TradeCenter {
                    id: center.name.clone(),
                },
                value,
            });
        }
    }
    pub(super) fn collect_center_modifiers(&self, id: u32, key: K, m: &mut ModifierAccumulator) {
        if !self.institution_rules.trade_center_tiers.is_empty()
            || self.capital_rules.centers.is_empty()
        {
            return;
        }
        if matches!(
            key,
            K::ProvinceTradePowerValue | K::LocalDevelopmentCost | K::LocalInstitutionSpread
        ) {
            self.add_center(id, key, ModifierScope::Province, |c| &c.province, m);
        }
        if matches!(
            key,
            K::LocalDevelopmentCost
                | K::LocalManpowerModifier
                | K::LocalSailorsModifier
                | K::AllowedNumOfBuildings
        ) && let Some(owner) = self.provinces[&id].owner.as_deref()
            && let Some(area) = self.area_of(id)
            && self.is_state(owner, area)
        {
            for &source in self.region_provinces(crate::script::GeoKind::Area, area) {
                if self.provinces[&source].owner.as_deref() == Some(owner) {
                    self.add_center(source, key, ModifierScope::Province, |c| &c.state, m);
                }
            }
        }
    }
    pub(super) fn collect_center_global(&self, tag: &str, key: K, m: &mut ModifierAccumulator) {
        if key == K::NavyTraditionDecay && self.institution_rules.trade_center_tiers.is_empty() {
            for id in self.owned_land_provinces(tag) {
                self.add_center(id, key, ModifierScope::Country, |c| &c.global, m);
            }
        }
    }
    fn valid_center_level(&self, id: u32, level: u8) -> bool {
        self.is_active_land(id)
            && (level <= 3
                || (self.institution_rules.trade_centers.contains_key(&id)
                    && self.trade_center_tier(id, level).is_some()))
    }
    pub fn set_trade_center_level(&mut self, id: u32, level: u8) -> Result<(), E> {
        if !self.valid_center_level(id, level) {
            return Err(E::InvalidCapitalAction);
        }
        if level == self.trade_center_level(id) {
            return Ok(());
        }
        if let Some(owner) = self.provinces[&id].owner.clone() {
            self.change_sailor_capacity(&owner, |world| world.write_trade_center(id, level));
        } else {
            self.write_trade_center(id, level);
        }
        Ok(())
    }
    fn store_center_level(&mut self, id: u32, level: u8) {
        self.institutions.trade_center_levels.remove(&id);
        self.trade_sites.levels.remove(&id);
        if level != self.historical_level(id) {
            if self.institution_rules.trade_centers.contains_key(&id)
                && self.trade_center_tier(id, level).is_some()
            {
                self.institutions.trade_center_levels.insert(id, level);
            } else {
                // 脚本可移除中心或在没有历史中心的省份新增中心。
                self.trade_sites.levels.insert(id, level);
            }
        }
    }
    fn write_trade_center(&mut self, id: u32, level: u8) {
        self.store_center_level(id, level);
        let owner = self.provinces[&id].owner.as_deref();
        let domains = D::TRADE
            | D::PROVINCE_ECO
            | D::MODIFIERS
            | D::SCRIPT
            | D::MANPOWER
            | D::CONSTRUCTION
            | D::INSTITUTIONS
            | D::MISSIONS
            | D::MAP_CONTROL;
        self.change_log.province(domains, id, owner);
        if let Some((_, area)) = self.area_of(id).and_then(|a| self.script_regions.get(a)) {
            for &other in area {
                if other != id && self.provinces[&other].owner.as_deref() == owner {
                    self.change_log.provinces.insert(other);
                }
            }
        }
    }
    pub(super) fn lose_trade_site(&mut self, tag: &str, id: u32) {
        if self.trade_sites.independent_trade_ports.get(tag) == Some(&id) {
            self.trade_sites.independent_trade_ports.remove(tag);
        }
        let level = self.trade_center_level(id);
        if level > 1 && self.capital_action_enabled(CapitalAction::UpgradeTradeCenter) {
            self.set_trade_center_level(id, level - 1)
                .expect("transferred land");
        }
    }
    pub fn capital_action_enabled(&self, action: CapitalAction) -> bool {
        let dlc = match action {
            CapitalAction::MoveCapital => return true,
            CapitalAction::MoveTradePort => "Wealth of Nations",
            CapitalAction::UpgradeTradeCenter => "Dharma",
        };
        self.script_catalog.enabled_dlcs.contains(dlc)
    }
    fn valid_trade_port(&self, tag: &str, id: u32) -> bool {
        self.capital_action_enabled(CapitalAction::MoveTradePort)
            && self
                .province(id)
                .is_some_and(|p| p.owner.as_deref() == Some(tag) && p.cores.contains(tag))
            && self.is_city(id)
            && self.trade_graph.province_node(id).is_some()
    }
    pub fn independent_trade_port(&self, tag: &str) -> Option<u32> {
        self.trade_sites
            .independent_trade_ports
            .get(tag)
            .copied()
            .filter(|&id| self.valid_trade_port(tag, id))
    }
    pub fn main_trade_port(&self, tag: &str) -> Option<u32> {
        self.independent_trade_port(tag)
            .or(self.country(tag)?.capital)
    }
    pub fn home_node(&self, tag: &str) -> Option<&str> {
        self.trade_graph.province_node(self.main_trade_port(tag)?)
    }
    // Steering is illegal at home. Preserve the merchant and use the normal
    // assignment path so active trading policies follow the new mission.
    pub(super) fn reconcile_home_merchant(&mut self, tag: &str) {
        use crate::MerchantAssignment::{Collect, Steer};
        if let Some(node) = self.home_node(tag)
            && matches!(self.countries[tag].merchants.get(node), Some(Steer { .. }))
        {
            self.set_merchant(tag, node.to_owned(), Some(Collect))
                .expect("existing home merchant can collect");
        }
    }
    pub fn set_capital(&mut self, tag: &str, id: u32) -> Result<(), E> {
        if !self.is_active_land(id) || self.provinces[&id].owner.as_deref() != Some(tag) {
            return Err(E::InvalidCapitalAction);
        }
        let old = self
            .countries
            .get_mut(tag)
            .ok_or(E::UnknownCountry)?
            .capital
            .replace(id);
        if self.trade_sites.independent_trade_ports.get(tag) == Some(&id) {
            self.trade_sites.independent_trade_ports.remove(tag);
        }
        self.reconcile_home_merchant(tag);
        self.ensure_capital_states();
        self.reset_capital_autonomy(tag);
        for province in old.into_iter().chain([id]) {
            self.sync_province_fort(province);
            self.change_log.province(
                D::TRADE
                    | D::MAP_CONTROL
                    | D::PROVINCE_ECO
                    | D::MODIFIERS
                    | D::MISSIONS
                    | D::SCRIPT
                    | D::MILITARY
                    | D::TREASURY
                    | D::TRADE_COMPANIES,
                province,
                Some(tag),
            );
        }
        self.clean_company_land();
        Ok(())
    }
    fn capital_destination(&self, tag: &str, old: u32, id: u32) -> bool {
        if old == id
            || self.land_status(tag, id) != LandStatus::State
            || (!self.hre.dissolved && self.provinces[&old].hre != self.provinces[&id].hre)
        {
            return false;
        }
        if self
            .owned_land_provinces(tag)
            .any(|p| self.provinces[&p].controller.as_deref() == Some(crate::REBEL_TAG))
        {
            return false;
        }
        if self.colonial_region_of(id).is_some() && self.colonial_region_of(old).is_none() {
            let Some(continent) = self.revolution_continent(old) else {
                return false;
            };
            if self.revolution_continent(id).is_none_or(|c| c == continent)
                || self
                    .owned_state_provinces(tag)
                    .any(|p| p != old && self.revolution_continent(p) == Some(continent))
                || self.land_neighbors(old).is_some_and(|n| {
                    n.keys()
                        .any(|p| self.provinces[p].owner.as_deref() == Some(tag))
                })
            {
                return false;
            }
        }
        true
    }
    pub fn quote_capital_action(&self, tag: &str, id: u32, action: CapitalAction) -> Option<u32> {
        let p = self.province(id)?;
        if !self.capital_action_enabled(action)
            || p.owner.as_deref() != Some(tag)
            || p.controller.as_deref().is_some_and(|c| c != tag)
            || !p.cores.contains(tag)
            || !self.is_city(id)
            || self.province_siege(id).is_some()
            || self.wars_of(tag).next().is_some()
        {
            return None;
        }
        let r = &self.capital_rules;
        let country = self.country(tag)?;
        let cost = match action {
            CapitalAction::MoveCapital => {
                let old = country.capital?;
                if !self.capital_destination(tag, old, id) {
                    return None;
                }
                let distance = self
                    .state_maintenance
                    .as_ref()
                    .map_or(0, |map| map.distance(old, id));
                let development: u64 = self
                    .owned_land_provinces(tag)
                    .filter_map(|p| self.provinces[&p].development.total())
                    .sum();
                // PS_MOVE_CAPITAL_EXTRA applies only when moving to a less developed city.
                let extra = if self.provinces[&old].development.total()? > p.development.total()? {
                    development * u64::from(r.extra) / 100
                } else {
                    0
                };
                let travel =
                    (distance.checked_div(u64::from(r.distance))?).min(u64::from(r.distance_cap));
                u32::try_from(u64::from(r.base) + extra + travel).ok()?
            }
            CapitalAction::MoveTradePort => {
                if !self.valid_trade_port(tag, id)
                    || self.home_node(tag) == self.trade_graph.province_node(id)
                {
                    return None;
                }
                r.port
            }
            CapitalAction::UpgradeTradeCenter => {
                if !self.institution_rules.trade_center_tiers.is_empty() {
                    let cost = self
                        .quote_trade_center(tag, id, true, self.modifier_date?)
                        .ok()?
                        .cost;
                    // 首都命令只接受整金币报价，小数报价由贸易中心命令处理。
                    if !cost.fract().is_zero() {
                        return None;
                    }
                    return u32::try_from(cost).ok();
                }
                let level = self.trade_center_level(id);
                if !(1..3).contains(&level)
                    || !(self.land_status(tag, id) == LandStatus::State
                        || self.is_in_trade_company(id))
                {
                    return None;
                }
                let next = self.center(id, level + 1)?;
                if p.development.total()? < next.development {
                    return None;
                }
                if level == 2 {
                    let top = self
                        .owned_land_provinces(tag)
                        .filter(|&p| self.trade_center_level(p) == 3);
                    let limit = self.merchant_capacity(tag)?;
                    if limit == 0 {
                        return None;
                    }
                    for (index, p) in top.enumerate() {
                        if self.area_of(p) == self.area_of(id) || index + 1 >= limit {
                            return None;
                        }
                    }
                }
                return Some(next.cost);
            }
        };
        Some(self.country_points(
            tag,
            if action == CapitalAction::MoveCapital {
                K::MoveCapitalCostModifier
            } else {
                K::AllPowerCost
            },
            cost,
        ))
    }
    pub(crate) fn apply_capital_action(
        &mut self,
        tag: &str,
        id: u32,
        action: CapitalAction,
        quoted: u32,
    ) -> Result<(), E> {
        let cost = self
            .quote_capital_action(tag, id, action)
            .ok_or(E::InvalidCapitalAction)?;
        if cost != quoted {
            return Err(E::StaleAdministrationQuote);
        }
        let country = self.countries.get_mut(tag).unwrap();
        match action {
            CapitalAction::MoveCapital => {
                country.monarch_power.spend(MonarchPowerKind::Adm, cost)?;
                self.set_capital(tag, id)?;
            }
            CapitalAction::MoveTradePort => {
                country.monarch_power.spend(MonarchPowerKind::Dip, cost)?;
                if let Some(old) = self
                    .trade_sites
                    .independent_trade_ports
                    .get(tag)
                    .copied()
                    .or(country.capital)
                {
                    self.change_log.provinces.insert(old);
                }
                if country.capital == Some(id) {
                    self.trade_sites.independent_trade_ports.remove(tag);
                } else {
                    self.trade_sites
                        .independent_trade_ports
                        .insert(tag.into(), id);
                }
                self.reconcile_home_merchant(tag);
                self.change_log.province(
                    D::TRADE | D::MAP_CONTROL | D::SCRIPT | D::MISSIONS,
                    id,
                    Some(tag),
                );
            }
            CapitalAction::UpgradeTradeCenter => {
                if country.finances.treasury() < Money::from(cost) {
                    return Err(E::InvalidCapitalAction);
                }
                country.finances.spend(Money::from(cost));
                self.set_trade_center_level(id, self.trade_center_level(id) + 1)?;
                self.change_log.country(D::TREASURY, tag);
                return Ok(());
            }
        }
        self.change_log.country(D::MONARCH_PWR, tag);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/capital.rs"]
mod tests;
