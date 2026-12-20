// SPDX-License-Identifier: GPL-3.0-only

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
    devastation: BTreeMap<u32, Money>,
    // 存在即为直属州。相同地区内各国进度独立，零进度也要保留。
    #[serde(deserialize_with = "deserialize_states")]
    states: BTreeMap<String, BTreeMap<String, Money>>,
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
    pub(super) fn clear_mandate_land(&mut self) {
        self.land_conditions.last_mandate_land.clear();
    }

    pub(crate) fn last_mandate_land(&self) -> &[u32] {
        &self.land_conditions.last_mandate_land
    }

    pub fn province_devastation(&self, id: u32) -> Option<Money> {
        (self.shadow_target.is_none() && self.is_active_land(id)).then(|| {
            self.land_conditions
                .devastation
                .get(&id)
                .copied()
                .unwrap_or_default()
                / Money::from(12)
        })
    }

    /// 直属州以国家和地区共同标识，与繁荣功能的开关无关。
    pub fn is_state(&self, tag: &str, area: &str) -> bool {
        self.land_conditions
            .states
            .get(tag)
            .is_some_and(|states| states.contains_key(area))
    }

    pub fn state_prosperity(&self, tag: &str, area: &str) -> Option<Money> {
        if !self.script_catalog.celestial_rules.enabled {
            return None;
        }
        self.land_conditions.states.get(tag)?.get(area).copied()
    }

    /// 开局以本国核心所在地区建州。此后获得新地区不自动建州，首都除外。
    pub fn with_opening_states(mut self) -> Self {
        if self.shadow_target.is_some() {
            return self;
        }
        let states = &mut self.land_conditions.states;
        for (tag, ids) in self.owned_land.iter() {
            for id in ids {
                if self.provinces[id].cores.contains(tag)
                    && let Some(area) = self.script_geography.get(id).and_then(|g| g.area.as_ref())
                {
                    states
                        .entry(tag.clone())
                        .or_default()
                        .entry(area.clone())
                        .or_default();
                }
            }
        }
        self.ensure_capital_states();
        self
    }

    pub(super) fn ensure_capital_states(&mut self) {
        for (tag, ids) in self.owned_land.iter() {
            if let Some(id) = self.countries[tag].capital
                && ids.contains(&id)
                && let Some(area) = self.script_geography.get(&id).and_then(|g| g.area.as_ref())
                && !self.is_state(tag, area)
            {
                self.land_conditions
                    .states
                    .entry(tag.clone())
                    .or_default()
                    .insert(area.clone(), Money::ZERO);
            }
        }
    }

    pub(super) fn reconcile_states(&mut self) {
        if self.shadow_target.is_some() || self.script_geography.is_empty() {
            return;
        }
        self.land_conditions.states.retain(|tag, states| {
            let Some(ids) = self.owned_land.get(tag) else {
                return false;
            };
            states.retain(|area, _| {
                self.script_regions
                    .get(area)
                    .is_some_and(|(_, members)| members.iter().any(|id| ids.contains(id)))
            });
            !states.is_empty()
        });
        self.ensure_capital_states();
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
            if !occupied && !siege && !devastation.contains_key(&id) {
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
            let value = devastation.get(&id).copied().unwrap_or_default() + delta;
            if value <= Money::ZERO {
                devastation.remove(&id);
            } else {
                devastation.insert(id, value.min(Money::from(1200)));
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
                if let Some(delta) = change {
                    *progress = (*progress + delta).clamp(Money::ZERO, Money::from(100));
                }
            }
        }
    }
}
