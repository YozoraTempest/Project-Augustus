// SPDX-License-Identifier: GPL-3.0-only

//! 省份补给与月初损耗。同一省份的全部军队共用一个上限，按团数而不是当前兵力计算。

use std::collections::BTreeMap;

use crate::DirtyDomains as D;
use crate::{Army, Development, GameDate, ProvinceKind};

use super::World;

/// 下一次月初结算时，这支军队所在省份的补给与预计减员。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SupplyForecast {
    pub province: u32,
    pub on: GameDate,
    /// 结算日该省的补给上限。
    pub supply_limit: u32,
    /// 结算日预计留在该省的团数，包含其他军队。
    pub regiment_count: u32,
    /// 这支军队自己预计减少的人数。
    pub loss: u32,
}

impl World {
    /// 预览严格晚于今天的下一个 1 日。当天若已是 1 日，则看下个月。
    pub fn supply_forecast(&self, army_id: u32, date: GameDate) -> Option<SupplyForecast> {
        let on = next_supply_date(date)?;
        let army = self.army_rows().get(&army_id)?;
        let province = province_at(army, on);
        let supply_limit = self.land_supply_limit(province)?;
        let mut regiment_count = 0u32;
        for other in self.army_rows().values() {
            if province_at(other, on) == province {
                regiment_count = regiment_count.saturating_add(regiment_count_of(other));
            }
        }
        Some(SupplyForecast {
            province,
            on,
            supply_limit,
            regiment_count,
            loss: army_loss(
                army,
                regiment_count,
                supply_limit,
                self.guard_modifiers(&army.country).attrition,
                self.attrition_rates(army, province),
            ),
        })
    }

    pub(super) fn attrition_rates(&self, army: &Army, province: u32) -> (i64, crate::Money) {
        let tag = &army.country;
        let local = self.leader_rate(army.general, "land_attrition")
            + self.country_rate(tag, crate::ModifierKey::LandAttrition);
        let hostile = self.provinces[&province]
            .owner
            .as_deref()
            .filter(|owner| self.at_war(tag, owner))
            .map(|owner| self.country_flat(owner, crate::ModifierKey::HostileAttrition))
            .unwrap_or_default();
        (local, hostile)
    }

    /// 只在进入 1 日时调用。先完成当天抵达，再按抵达后的省份结算；不从人力池扣人。
    pub(crate) fn settle_attrition(&mut self, date: GameDate) {
        if date.day() != 1 {
            return;
        }
        self.settle_army_drill(date);
        let mut groups: BTreeMap<u32, (u32, Vec<u32>)> = BTreeMap::new();
        for (&id, army) in self.military.armies.iter() {
            let entry = groups.entry(army.province).or_default();
            entry.0 = entry.0.saturating_add(regiment_count_of(army));
            entry.1.push(id);
        }
        let mut empty = Vec::new();
        for (province, (occupation, ids)) in groups {
            let Some(limit) = self.land_supply_limit(province) else {
                continue;
            };

            for id in ids {
                let modifier = self
                    .guard_modifiers(&self.army_rows()[&id].country)
                    .attrition;
                let local = self.attrition_rates(&self.army_rows()[&id], province);
                let army = self.military.armies.get_mut(&id).expect("core_text");
                let mut losses = [0_u64; 3];
                army.regiments.retain_mut(|regiment| {
                    let loss = scoped_regiment_loss(regiment, occupation, limit, modifier, local);
                    losses[regiment.kind as usize] += u64::from(loss);
                    regiment.strength = regiment.strength.saturating_sub(loss);
                    regiment.strength > 0
                });
                if losses.iter().any(|&loss| loss != 0) {
                    let enemies =
                        self.provinces[&province]
                            .controller
                            .as_deref()
                            .filter(|&controller| {
                                controller != army.country
                                    && self.war_state.by_country.get(controller).is_some_and(
                                        |ids| {
                                            ids.iter().any(|id| {
                                                self.war_state.active[id]
                                                    .binds(&army.country, controller)
                                            })
                                        },
                                    )
                            })
                            .map(|controller| [controller]);
                    self.war_state.record_losses(
                        &army.country,
                        enemies.as_ref().map(|tags| tags.as_slice()),
                        |war| {
                            for (total, amount) in war.attrition.iter_mut().zip(losses) {
                                *total += amount;
                            }
                        },
                    );
                    self.change_log
                        .army(D::MILITARY | D::TREASURY, id, &army.country);
                }
                if army.regiments.is_empty() {
                    empty.push(id);
                }
            }
        }
        for id in empty {
            if let Some(a) = self.military.armies.remove(&id) {
                self.end_mercenary(id);
                self.forget_rebel_army(&a);
            }
        }
    }

    /// 统计 `targets` 在 `on` 抵达后的驻地，返回所有目标省份及其（团数，补给上限）。
    /// 同一驻地的其他国家军队也计入团数。
    pub(super) fn reinforcement_supply_load(
        &self,
        targets: &[&Army],
        on: GameDate,
    ) -> BTreeMap<u32, (u32, u32)> {
        if targets.is_empty() {
            return BTreeMap::new();
        }
        let mut occupation: BTreeMap<_, _> = targets
            .iter()
            .map(|army| (province_at(army, on), 0_u32))
            .collect();
        for army in self.army_rows().values() {
            if let Some(total) = occupation.get_mut(&province_at(army, on)) {
                *total = total.saturating_add(regiment_count_of(army));
            }
        }
        occupation
            .into_iter()
            .filter_map(|(province, total)| {
                let limit = self.land_supply_limit(province)?;
                Some((province, (total, limit)))
            })
            .collect()
    }

    pub fn province_supply_limit(&self, province: u32) -> Option<u32> {
        self.land_supply_limit(province)
    }

    fn land_supply_limit(&self, id: u32) -> Option<u32> {
        let province = self.province(id)?;
        (province.kind == ProvinceKind::Land).then(|| {
            supply_limit_value(
                self.military_rules.supply_base,
                province.terrain_supply,
                development_sum(province.development),
                self.province_modifiers(id, province, crate::ModifierKey::SupplyLimitModifier)
                    .finish()
                    .permille_total,
            )
        })
    }
}

/// 发展度与省份修正同属乘率，合并后只取整一次。
fn supply_limit_value(base: u32, terrain: u32, development: u32, modifier: i64) -> u32 {
    let weight = i128::from(base) + i128::from(terrain);
    let factor = 1250 + i128::from(development) * 20 + i128::from(modifier);
    u32::try_from(weight * factor.max(0) / 1000).unwrap_or(u32::MAX)
}

/// 未填写的发展度不记入，也不改写成 0。
fn development_sum(development: Development) -> u32 {
    let total = u64::from(development.tax.unwrap_or(0))
        + u64::from(development.production.unwrap_or(0))
        + u64::from(development.manpower.unwrap_or(0));
    u32::try_from(total).unwrap_or(u32::MAX)
}

pub(super) fn next_supply_date(date: GameDate) -> Option<GameDate> {
    let (year, month) = if date.month() == 12 {
        (date.year().checked_add(1)?, 1)
    } else {
        (date.year(), date.month() + 1)
    };
    GameDate::new(year, month, 1)
}

/// 与行军完成使用同一规则：抵达日当天已经算在目标省份。
pub(super) fn province_at(army: &Army, date: GameDate) -> u32 {
    let mut province = army.province;
    let Some(movement) = &army.movement else {
        return province;
    };
    for leg in &movement.legs()[movement.leg_index()..] {
        if leg.arrives_on > date {
            break;
        }
        province = leg.to;
    }
    province
}

fn regiment_count_of(army: &Army) -> u32 {
    u32::try_from(army.regiments.len()).unwrap_or(u32::MAX)
}

fn army_loss(
    army: &Army,
    occupation: u32,
    limit: u32,
    modifier: crate::Money,
    local: (i64, crate::Money),
) -> u32 {
    army.regiments.iter().fold(0u32, |total, regiment| {
        total.saturating_add(scoped_regiment_loss(
            regiment, occupation, limit, modifier, local,
        ))
    })
}

pub(super) fn scoped_regiment_loss(
    regiment: &crate::Regiment,
    occupation: u32,
    limit: u32,
    guard: crate::Money,
    local: (i64, crate::Money),
) -> u32 {
    let (local, hostile) = local;
    let extra = i64::try_from(
        (crate::Money::from(regiment.strength) * hostile / crate::Money::from(100)).floor(),
    )
    .unwrap_or_default();
    let base = i64::from(regiment_loss(regiment, occupation, limit, guard)) + extra;
    (base * (1000 + local) / 1000).clamp(0, i64::from(regiment.strength)) as u32
}

/// 超出上限时百分比为 min(5, 超出团数 × 10 / 上限)，每人损失按这个比例向下取整。
pub(super) fn regiment_loss(
    regiment: &crate::Regiment,
    occupation: u32,
    limit: u32,
    modifier: crate::Money,
) -> u32 {
    let strength = regiment.strength;
    if occupation <= limit {
        return 0;
    }
    let strength = u128::from(strength);
    let excess = u128::from(occupation - limit);
    let limit = u128::from(limit);
    let loss = if limit == 0 || excess.saturating_mul(2) >= limit {
        strength * 5 / 100
    } else {
        strength * excess * 10 / (limit * 100)
    };
    let loss = u32::try_from(loss).unwrap_or(u32::MAX);
    if regiment.class == super::revolution::guard::RegimentClass::Regular {
        return loss;
    }
    u32::try_from(
        (crate::Money::from(loss) * (crate::Money::ONE + modifier).max(crate::Money::ZERO)).floor(),
    )
    .unwrap_or(regiment.strength)
    .min(regiment.strength)
}
