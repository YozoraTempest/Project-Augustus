// SPDX-License-Identifier: GPL-3.0-only

#[path = "administration.rs"]
pub(crate) mod administration;

use super::World;
use crate::{
    CelestialSeat, CelestialSource, Money, ProvinceKind, SaveError, unique_map::UniqueMap,
};
use administration::actions::State;
use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct LandConditions {
    // 以十二分之一点储存，年变化无需逐月舍入。
    #[serde(deserialize_with = "crate::unique_map::deserialize")]
    pub(super) devastation: BTreeMap<u32, Money>,
    // 存在即为直属州。相同地区内各国进度独立，零进度也要保留。
    #[serde(deserialize_with = "deserialize_states")]
    pub(super) states: BTreeMap<String, BTreeMap<String, State>>,
    #[serde(skip)]
    next_completion: Option<crate::GameDate>,
    #[serde(deserialize_with = "RandomStream::deserialize_complete")]
    rng: RandomStream,
    // 私有旧账覆盖范围，仅供查询鉴权，不写入来源明细或影子世界。
    last_mandate_land: Vec<u32>,
}

fn deserialize_states<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, BTreeMap<String, State>>, D::Error> {
    let UniqueMap(rows) = UniqueMap::<UniqueMap<State>>::deserialize(d)?;
    Ok(rows
        .into_iter()
        .map(|(tag, UniqueMap(states))| (tag, states))
        .collect())
}

/// 本次预算和政府阶段共用，不写入世界、存档或跨日缓存。
#[derive(Default)]
pub(crate) struct LandMonth {
    // Keep the opening value too, so an intervening scripted change survives.
    devastation: BTreeMap<u32, (Money, Money)>,
    damaged_states: BTreeMap<String, BTreeMap<String, Money>>,
}

impl LandMonth {
    fn progress(&self, tag: &str, area: &str) -> Option<Money> {
        self.damaged_states.get(tag)?.get(area).copied()
    }
}

impl World {
    pub(super) fn production_month(&self, recipient: Option<&str>) -> Option<LandMonth> {
        let rules = &self.economy_rules;
        (self.shadow_target.is_none()
            && (rules.devastation_goods_permille.is_some()
                || (rules.prosperity_goods_permille.is_some()
                    && self.script_catalog.celestial_rules.enabled)))
            .then(|| self.prepare_land_month(recipient))
    }

    pub(super) fn siege_domains(&self, changed: bool) -> crate::DirtyDomains {
        use crate::DirtyDomains as D;
        let mut domains = D::MILITARY;
        if changed
            && self
                .economy_rules
                .siege_institution_spread_permille
                .is_some()
        {
            domains.insert(D::MODIFIERS | D::INSTITUTIONS);
        }
        if changed
            && (self.economy_rules.siege_goods_permille.is_some()
                || self.economy_rules.siege_trade_power_permille.is_some())
        {
            domains.insert(D::MODIFIERS | D::PROVINCE_ECO | D::TRADE | D::TREASURY);
        }
        domains
    }

    pub(super) fn collect_land_goods(
        &self,
        id: u32,
        province: &crate::Province,
        modifiers: &mut crate::ModifierAccumulator,
        month: Option<&LandMonth>,
    ) {
        use crate::ModifierSource;
        let rules = &self.economy_rules;
        let mut add = |source, rate| {
            modifiers.push(crate::ModifierEntry {
                scope: crate::ModifierScope::Province,
                source,
                value: crate::ModifierValue::Permille(rate),
            })
        };
        if let Some(rate) = rules.siege_goods_permille
            && province.under_siege()
        {
            add(ModifierSource::UnderSiege, rate);
        }
        if let Some(rate) = self.devastation_goods(id, month) {
            add(ModifierSource::Devastation, rate);
        }
        if let Some(rate) = rules.prosperity_goods_permille
            && self.province_is_prosperous(id)
            && month
                .and_then(|m| m.progress(province.owner.as_deref()?, self.area_of(id)?))
                .is_none_or(|v| v == Money::from(100))
        {
            add(ModifierSource::Prosperity, rate);
        }
    }

    // 权威端只在折算为修正千分点时舍入。席位直接使用此结果，不从港口显示值回算。
    pub(super) fn devastation_goods(&self, id: u32, month: Option<&LandMonth>) -> Option<i64> {
        let rate = self.economy_rules.devastation_goods_permille?;
        if self.shadow_target.is_some() {
            return self.shadow_forces.devastation_goods.get(&id).copied();
        }
        self.scaled_devastation(id, rate, month)
    }

    pub(super) fn scaled_devastation(
        &self,
        id: u32,
        rate: i64,
        month: Option<&LandMonth>,
    ) -> Option<i64> {
        self.scaled_devastation_by(id, month, || Some(rate))
    }

    // 寻路只需在确有荒废时查询军队与控制方的关系。
    pub(super) fn scaled_devastation_by(
        &self,
        id: u32,
        month: Option<&LandMonth>,
        rate: impl FnOnce() -> Option<i64>,
    ) -> Option<i64> {
        let units = if self.shadow_target.is_some() {
            self.shadow_forces.devastation_units.get(&id)?
        } else {
            month
                .and_then(|m| m.devastation.get(&id).map(|(_, next)| next))
                .or_else(|| self.land_conditions.devastation.get(&id))?
        };
        if units.is_zero() {
            return None;
        }
        let scaled = (Money::from(rate()?) * *units / Money::from(1200)).round();
        Some(i64::try_from(scaled).expect("bounded devastation"))
    }

    pub(super) fn province_is_prosperous(&self, id: u32) -> bool {
        if self.shadow_target.is_some() {
            return self.shadow_forces.prosperous_goods.contains_key(&id);
        }
        self.province_prosperity(id) == Some(Money::from(100))
    }

    pub(super) fn clear_mandate_land(&mut self) {
        self.land_conditions.last_mandate_land.clear();
    }

    pub(crate) fn last_mandate_land(&self) -> &[u32] {
        &self.land_conditions.last_mandate_land
    }

    pub fn province_devastation(&self, id: u32) -> Option<Money> {
        if self.shadow_target.is_some() {
            return self
                .shadow_forces
                .port_devastation
                .get(&id)
                .map(|&n| Money::new(i64::from(n), 2));
        }
        self.is_active_land(id).then(|| {
            self.land_conditions
                .devastation
                .get(&id)
                .copied()
                .unwrap_or_default()
                / Money::from(12)
        })
    }

    pub fn province_prosperity(&self, id: u32) -> Option<Money> {
        let owner = self.province(id)?.owner.as_deref()?;
        let area = self.area_of(id)?;
        self.state_prosperity(owner, area)
    }

    pub fn state_prosperity(&self, tag: &str, area: &str) -> Option<Money> {
        if !self.script_catalog.celestial_rules.enabled {
            return None;
        }
        Some(self.land_conditions.states.get(tag)?.get(area)?.prosperity)
    }

    pub(super) fn restore_land_conditions(
        &mut self,
        mut saved: LandConditions,
        opening: crate::GameDate,
    ) -> Result<(), SaveError> {
        let last = match &self.celestial.seat {
            CelestialSeat::Held { mandate, .. } => mandate.last_month.as_ref(),
            _ => None,
        };
        let has_land_sources = last.is_some_and(|m| {
            m.sources.iter().any(|row| {
                matches!(
                    row.source,
                    CelestialSource::ProsperousStates | CelestialSource::DevastatedDevelopment
                )
            })
        });
        // 旧账可能来自易主前的领土。不能用现任领土覆盖，也不能让空表绕过探索检查。
        if (has_land_sources && saved.last_mandate_land.is_empty())
            || (last.is_none() && !saved.last_mandate_land.is_empty())
            || saved
                .last_mandate_land
                .windows(2)
                .any(|ids| ids[0] >= ids[1])
            || saved.devastation.iter().any(|(&id, &value)| {
                !self.is_active_land(id) || value <= Money::ZERO || value > Money::from(1200)
            })
            || saved
                .last_mandate_land
                .iter()
                .any(|&id| !self.is_active_land(id))
            || saved.states.iter().any(|(tag, states)| {
                states.is_empty()
                    || states.iter().any(|(area, state)| {
                        let value = &state.prosperity;
                        !self.valid_state_action(tag, area, state, opening)
                            || !(Money::ZERO..=Money::from(100)).contains(value)
                            || (!self.script_catalog.celestial_rules.enabled && !value.is_zero())
                            || !self.owned_land_provinces(tag).any(|id| {
                                self.script_geography.get(&id).and_then(|g| g.area.as_ref())
                                    == Some(area)
                            })
                    })
            })
        {
            return Err(SaveError::InvalidScript);
        }
        if self.owned_land.iter().any(|(tag, ids)| {
            self.countries[tag]
                .capital
                .filter(|id| ids.contains(id))
                .and_then(|id| self.script_geography.get(&id)?.area.as_ref())
                .is_some_and(|area| {
                    !saved
                        .states
                        .get(tag)
                        .is_some_and(|states| states.contains_key(area))
                })
        }) {
            return Err(SaveError::InvalidScript);
        }
        saved.schedule_completion();
        self.land_conditions = saved.into();
        self.classify_legacy_cores();
        Ok(())
    }

    pub(super) fn mandate_land_units(&self, tag: &str) -> (Money, Money) {
        let Some(states) = self.land_conditions.states.get(tag) else {
            return (Money::ZERO, Money::ZERO);
        };
        let count = states
            .values()
            .filter(|v| v.prosperity == Money::from(100))
            .count();
        let mut weighted = Money::ZERO;
        if !self.land_conditions.devastation.is_empty() {
            for id in self.owned_land_provinces(tag) {
                if let Some(value) = self.land_conditions.devastation.get(&id)
                    && let Some(area) = self.script_geography.get(&id).and_then(|g| g.area.as_ref())
                    && states.contains_key(area)
                {
                    weighted += Money::from(
                        self.provinces[&id]
                            .development
                            .total()
                            .expect("owned land has development"),
                    ) * *value;
                }
            }
        }
        // 十二分之一点 → 荒废比例 → 每百发展度。
        (Money::from(count), weighted / Money::from(12 * 100 * 100))
    }

    // Budget preparation freezes only the deterministic part. A single-country
    // quote visits its income provinces and any full states they depend on.
    fn prepare_land_month(&self, recipient: Option<&str>) -> LandMonth {
        use crate::ModifierKey::LocalMonthlyDevastation;
        let mut month = LandMonth::default();
        if self.shadow_target.is_some() {
            return month;
        }
        let rules = &self.script_catalog.land_rules;
        let mut national = BTreeMap::new();
        let mut damaged = BTreeSet::new();
        let full = Money::from(100);
        let visit = |id| {
            let p = &self.provinces[&id];
            if p.kind != ProvinceKind::Land {
                return;
            }
            let mut local = self.land_flat(id, LocalMonthlyDevastation, &mut national);
            if self.scorched(id) {
                local += self.land_supply_rules.scorch_monthly.unwrap_or_default();
            }
            let occupied = p.owner.is_some() && p.controller.is_some() && p.owner != p.controller;
            let siege = p.siege.is_some() || p.occupation.is_some();
            let old = self
                .land_conditions
                .devastation
                .get(&id)
                .copied()
                .unwrap_or_default();
            if local.is_zero() && !occupied && !siege && old.is_zero() {
                return;
            }
            let mut delta = match (&p.owner, &p.controller) {
                (None, _) => rules.passive_yearly.unwrap_or_default(),
                (Some(owner), Some(controller)) if owner == controller => {
                    rules.control_yearly.unwrap_or_default()
                }
                _ if occupied => rules.occupied_monthly.unwrap_or_default() * Money::from(12),
                _ => Money::ZERO,
            };
            if siege {
                delta += rules.siege_monthly.unwrap_or_default() * Money::from(12);
            }
            delta += local * Money::from(12);
            let value = (old + delta).clamp(Money::ZERO, Money::from(1200));
            if value != old || !local.is_zero() || !old.is_zero() {
                month.devastation.insert(id, (old, value));
            }
            if value > Money::ZERO
                && self.economy_rules.prosperity_goods_permille.is_some()
                && let Some(owner) = p.owner.as_deref()
                && let Some(area) = self.area_of(id)
                && self.state_prosperity(owner, area) == Some(full)
            {
                damaged.insert((owner, area));
            }
        };
        if let Some(tag) = recipient {
            let mut ids = BTreeSet::new();
            let mut areas = BTreeSet::new();
            for id in self.territory_ids(tag) {
                if self.province_tax_country(id) != Some(tag) {
                    continue;
                }
                ids.insert(id);
                if self.economy_rules.prosperity_goods_permille.is_some()
                    && self.province_prosperity(id) == Some(full)
                    && let Some(area) = self.area_of(id)
                    && areas.insert(area)
                {
                    ids.extend(self.script_regions[area].1.iter().copied());
                }
            }
            ids.into_iter().for_each(visit);
        } else {
            self.active_provinces.iter().copied().for_each(visit);
        }
        let mut growth = BTreeMap::new();
        // A damaged full state cannot roll for growth. All other state changes
        // still use the ruler and stability at the government stage.
        for (owner, area) in damaged {
            let bonus = self.area_growth(owner, area, &mut growth);
            let next = (full + (rules.decline_monthly.unwrap_or_default() + bonus))
                .clamp(Money::ZERO, full);
            month
                .damaged_states
                .entry(owner.into())
                .or_default()
                .insert(area.into(), next);
        }
        month
    }

    fn land_flat<'a>(
        &'a self,
        id: u32,
        key: crate::ModifierKey,
        national: &mut BTreeMap<&'a str, Money>,
    ) -> Money {
        let p = &self.provinces[&id];
        let base = p.owner.as_deref().map_or(Money::ZERO, |tag| {
            *national
                .entry(tag)
                .or_insert_with(|| self.country_flat(tag, key))
        });
        base + self
            .add_province_modifiers(id, p, key, crate::ModifierAccumulator::new(key))
            .finish()
            .flat_total
    }

    fn area_growth<'a>(
        &'a self,
        tag: &str,
        area: &str,
        national: &mut BTreeMap<&'a str, Money>,
    ) -> Money {
        self.script_regions[area]
            .1
            .iter()
            .filter(|id| self.provinces[id].owner.as_deref() == Some(tag))
            .map(|&id| self.land_flat(id, crate::ModifierKey::LocalProsperityGrowth, national))
            .sum::<Money>()
            + self.country_flat(tag, crate::ModifierKey::GlobalProsperityGrowth)
            + match self.centralized_effect(tag, area, crate::ModifierKey::LocalProsperityGrowth) {
                Some(crate::ModifierValue::Flat(amount)) => amount,
                _ => Money::ZERO,
            }
    }

    pub(super) fn sailors_before_devastation(
        &self,
        ids: impl IntoIterator<Item = u32>,
    ) -> Vec<(String, u32)> {
        if !self
            .economy_rules
            .devastation_permille
            .contains_key(&crate::ModifierKey::LocalSailorsModifier)
        {
            return Vec::new();
        }
        self.sailors_before_ports(
            ids.into_iter()
                .filter(|&id| self.port_sea(id).is_some())
                .filter_map(|id| self.provinces[&id].owner.as_deref()),
        )
    }

    pub(crate) fn settle_land_conditions(&mut self, prepared: Option<LandMonth>) {
        use crate::DirtyDomains as D;
        if self.shadow_target.is_some() {
            return;
        }
        if let Some(holder) = self.celestial_emperor() {
            let ids = self.owned_land_provinces(holder).collect();
            self.land_conditions.last_mandate_land = ids;
        }
        let month = prepared.unwrap_or_else(|| self.prepare_land_month(None));
        let mut growth = BTreeMap::new();
        let mut national = BTreeMap::new();
        if self.script_catalog.celestial_rules.enabled {
            for (tag, areas) in &self.land_conditions.states {
                for area in areas.keys() {
                    if month.progress(tag, area).is_none() {
                        let value = self.area_growth(tag, area, &mut national);
                        if !value.is_zero() {
                            growth
                                .entry(tag.clone())
                                .or_insert_with(BTreeMap::new)
                                .insert(area.clone(), value);
                        }
                    }
                }
            }
        }
        let stocks = self.sailors_before_devastation(
            month
                .devastation
                .iter()
                .filter_map(|(&id, (old, next))| (old != next).then_some(id)),
        );
        let devastation = &mut self.land_conditions.devastation;
        for (&id, &(opening, next)) in &month.devastation {
            let old = devastation.get(&id).copied().unwrap_or_default();
            let value = if old == opening {
                next
            } else {
                (old + (next - opening)).clamp(Money::ZERO, Money::from(1200))
            };
            let mut domains = D::BLOCKADES | D::PROVINCE_ECO;
            if value != old && !self.economy_rules.devastation_permille.is_empty() {
                domains.insert(D::MODIFIERS | D::MANPOWER | D::MILITARY);
                if self
                    .economy_rules
                    .devastation_permille
                    .contains_key(&crate::ModifierKey::LocalInstitutionSpread)
                {
                    domains.insert(D::INSTITUTIONS);
                }
            }
            if value != old && self.economy_rules.devastation_goods_permille.is_some() {
                domains.insert(D::MODIFIERS | D::TRADE | D::TREASURY);
            }
            self.change_log
                .province(domains, id, self.provinces[&id].owner.as_deref());
            if value.is_zero() {
                devastation.remove(&id);
            } else {
                devastation.insert(id, value);
            }
        }
        self.settle_port_stocks(stocks);
        if !self.script_catalog.celestial_rules.enabled {
            return;
        }
        let rules = &self.script_catalog.land_rules;
        let LandConditions {
            devastation,
            states,
            rng,
            ..
        } = &mut *self.land_conditions;
        for (tag, areas) in states {
            let country = &self.countries[tag];
            let skill = country.monarch.as_ref().map_or(0, |m| {
                u64::from(m.adm) + u64::from(m.dip) + u64::from(m.mil)
            });
            for (area, state) in areas {
                let progress = &mut state.prosperity;
                let full = Money::from(100);
                let next = month.progress(tag, area).unwrap_or_else(|| {
                    let damaged = !devastation.is_empty()
                        && self.script_regions[area].1.iter().any(|id| {
                            devastation.contains_key(id)
                                && self.provinces[id].owner.as_ref() == Some(tag)
                        });
                    let change = if damaged || country.stability < 0 {
                        rules.decline_monthly
                    } else if country.stability > 0
                        && *progress < Money::from(100)
                        && skill > 0
                        && rules.increase_size.is_some()
                        && rng.next_bounded(20) < skill
                    {
                        rules.increase_size
                    } else {
                        None
                    };
                    let bonus = growth
                        .get(tag)
                        .and_then(|row| row.get(area))
                        .copied()
                        .unwrap_or_default();
                    (*progress + (change.unwrap_or_default() + bonus)).clamp(Money::ZERO, full)
                });
                if next != *progress {
                    if self.economy_rules.has_prosperity_modifiers()
                        && (*progress == full) != (next == full)
                    {
                        for &id in &self.script_regions[area].1 {
                            if self.provinces[&id].owner.as_ref() == Some(tag) {
                                self.change_log.province(
                                    D::MODIFIERS | D::PROVINCE_ECO | D::TRADE | D::TREASURY,
                                    id,
                                    Some(tag),
                                );
                            }
                        }
                    }
                    *progress = next;
                }
            }
        }
    }
}
