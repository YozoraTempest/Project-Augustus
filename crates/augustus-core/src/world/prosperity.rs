// SPDX-License-Identifier: GPL-3.0-only

#[path = "administration.rs"]
pub(crate) mod administration;

use super::World;
use crate::{
    CelestialSeat, CelestialSource, Money, ProvinceKind, SaveError, unique_map::UniqueMap,
};
use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct LandConditions {
    // 以十二分之一点储存，年变化无需逐月舍入。
    #[serde(deserialize_with = "crate::unique_map::deserialize")]
    pub(super) devastation: BTreeMap<u32, Money>,
    // 存在即为直属州。相同地区内各国进度独立，零进度也要保留。
    #[serde(deserialize_with = "deserialize_states")]
    pub(super) states: BTreeMap<String, BTreeMap<String, Money>>,
    #[serde(deserialize_with = "RandomStream::deserialize_complete")]
    rng: RandomStream,
    // 私有旧账覆盖范围，仅供查询鉴权，不写入来源明细或影子世界。
    last_mandate_land: Vec<u32>,
}

fn deserialize_states<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, BTreeMap<String, Money>>, D::Error> {
    let UniqueMap(rows) = UniqueMap::<UniqueMap<Money>>::deserialize(d)?;
    Ok(rows
        .into_iter()
        .map(|(tag, UniqueMap(states))| (tag, states))
        .collect())
}

impl World {
    pub(super) fn siege_domains(&self, changed: bool) -> crate::DirtyDomains {
        use crate::DirtyDomains as D;
        if changed && self.economy_rules.siege_goods_permille.is_some() {
            D::MILITARY | D::MODIFIERS | D::PROVINCE_ECO | D::TRADE | D::TREASURY
        } else {
            D::MILITARY
        }
    }

    pub(super) fn collect_land_goods(
        &self,
        id: u32,
        province: &crate::Province,
        modifiers: &mut crate::ModifierAccumulator,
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
            && (province.siege.is_some() || province.occupation.is_some())
        {
            add(ModifierSource::UnderSiege, rate);
        }
        if let Some(rate) = self.devastation_goods(id) {
            add(ModifierSource::Devastation, rate);
        }
        if let Some(rate) = rules.prosperity_goods_permille
            && self.prosperous_goods(id)
        {
            add(ModifierSource::Prosperity, rate);
        }
    }

    // 权威端只在折算为修正千分点时舍入。席位直接使用此结果，不从港口显示值回算。
    pub(super) fn devastation_goods(&self, id: u32) -> Option<i64> {
        let rate = self.economy_rules.devastation_goods_permille?;
        if self.shadow_target.is_some() {
            return self.shadow_forces.devastation_goods.get(&id).copied();
        }
        let units = self.land_conditions.devastation.get(&id)?;
        let scaled = (Money::from(rate) * *units / Money::from(1200)).round();
        Some(i64::try_from(scaled).expect("bounded devastation"))
    }

    pub(super) fn prosperous_goods(&self, id: u32) -> bool {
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
        self.land_conditions.states.get(tag)?.get(area).copied()
    }

    pub(super) fn restore_land_conditions(
        &mut self,
        opening: &World,
        saved: Option<LandConditions>,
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
        let Some(saved) = saved else {
            if has_land_sources {
                return Err(SaveError::InvalidScript);
            }
            self.land_conditions = opening.land_conditions.clone();
            self.reconcile_states();
            self.classify_legacy_cores();
            return Ok(());
        };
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
                    || states.iter().any(|(area, value)| {
                        !(Money::ZERO..=Money::from(100)).contains(value)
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
        self.land_conditions = saved.into();
        self.classify_legacy_cores();
        Ok(())
    }

    pub(super) fn mandate_land_units(&self, tag: &str) -> (Money, Money) {
        let Some(states) = self.land_conditions.states.get(tag) else {
            return (Money::ZERO, Money::ZERO);
        };
        let count = states.values().filter(|&&v| v == Money::from(100)).count();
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

    pub(crate) fn settle_land_conditions(&mut self) {
        if self.shadow_target.is_some() {
            return;
        }
        if let Some(holder) = self.celestial_emperor() {
            let ids = self.owned_land_provinces(holder).collect();
            self.land_conditions.last_mandate_land = ids;
        }
        let rules = &self.script_catalog.land_rules;
        let coverage = self.recompute_blockades(|id| self.fleet_siege(id));
        // National contributions are shared by all provinces of an owner.
        let mut national = BTreeMap::new();
        let local: BTreeMap<_, _> = self
            .active_provinces
            .iter()
            .filter_map(|&id| {
                if self.provinces[&id].kind != ProvinceKind::Land {
                    return None;
                }
                let p = &self.provinces[&id];
                let mut flat = |key| {
                    let owner = p
                        .owner
                        .as_deref()
                        .map(|tag| {
                            *national
                                .entry((tag, key))
                                .or_insert_with(|| self.country_flat(tag, key))
                        })
                        .unwrap_or_default();
                    owner
                        + self
                            .add_province_modifiers(
                                id,
                                p,
                                key,
                                crate::ModifierAccumulator::new(key),
                                || self.intolerance_tax(id),
                            )
                            .finish()
                            .flat_total
                };
                let devastation = flat(crate::ModifierKey::LocalMonthlyDevastation);
                let prosperity = flat(crate::ModifierKey::LocalProsperityGrowth);
                (!devastation.is_zero() || !prosperity.is_zero())
                    .then_some((id, (devastation, prosperity)))
            })
            .collect();
        let LandConditions {
            devastation,
            states,
            rng,
            ..
        } = &mut *self.land_conditions;
        for &id in self.active_provinces.iter() {
            let p = &self.provinces[&id];
            if p.kind != ProvinceKind::Land {
                continue;
            }
            let occupied = p.owner.is_some() && p.controller.is_some() && p.owner != p.controller;
            let siege = p.siege.is_some() || p.occupation.is_some();
            let blockade = coverage.get(&id).copied().unwrap_or_default();
            if !local.contains_key(&id)
                && !occupied
                && !siege
                && blockade.is_zero()
                && !devastation.contains_key(&id)
            {
                continue;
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
            delta += local.get(&id).copied().unwrap_or_default().0 * Money::from(12);
            delta += blockade * Money::from(3);
            let old = devastation.get(&id).copied().unwrap_or_default();
            let value = (old + delta).clamp(Money::ZERO, Money::from(1200));
            if value != old && self.economy_rules.devastation_goods_permille.is_some() {
                use crate::DirtyDomains as D;
                self.change_log.province(
                    D::MODIFIERS | D::PROVINCE_ECO | D::TRADE | D::TREASURY | D::BLOCKADES,
                    id,
                    p.owner.as_deref(),
                );
            } else if !blockade.is_zero()
                || local.contains_key(&id)
                || devastation.contains_key(&id)
            {
                self.change_log.province(
                    crate::DirtyDomains::BLOCKADES | crate::DirtyDomains::PROVINCE_ECO,
                    id,
                    p.owner.as_deref(),
                );
            }
            if value <= Money::ZERO {
                devastation.remove(&id);
            } else {
                devastation.insert(id, value);
            }
        }
        if !self.script_catalog.celestial_rules.enabled {
            return;
        }
        for (tag, areas) in states {
            let country = &self.countries[tag];
            let skill = country.monarch.as_ref().map_or(0, |m| {
                u64::from(m.adm) + u64::from(m.dip) + u64::from(m.mil)
            });
            for (area, progress) in areas {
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
                let growth: Money = self.script_regions[area]
                    .1
                    .iter()
                    .filter(|id| self.provinces[id].owner.as_ref() == Some(tag))
                    .filter_map(|id| local.get(id).map(|m| m.1))
                    .sum();
                let delta = change.unwrap_or_default() + growth;
                if !delta.is_zero() {
                    let full = Money::from(100);
                    let next = (*progress + delta).clamp(Money::ZERO, full);
                    if self.economy_rules.prosperity_goods_permille.is_some()
                        && (*progress == full) != (next == full)
                    {
                        use crate::DirtyDomains as D;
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
