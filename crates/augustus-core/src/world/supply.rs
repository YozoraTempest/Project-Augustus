// SPDX-License-Identifier: GPL-3.0-only

//! 省份补给与月初损耗。同省军队合计负载，补给站按受益国计入上限，按团数而不是当前兵力计算。

use std::collections::BTreeMap;

use crate::DirtyDomains as D;
use crate::{Army, Development, GameDate, Money, ProvinceKind};

use super::World;

/// 补给的静态内容规则。省份修正用千分比；军科表保留每一档声明的原始数值。
#[derive(Debug, Clone)]
pub struct LandSupplyRules {
    pub max_attrition: Money,
    pub scorch_cost: Option<u32>,
    pub scorch_months: Option<u32>,
    pub scorch_impact: Option<Money>,
    pub scorch_speed: Option<i64>,
    pub scorch_monthly: Option<Money>,
    pub depot_cost: Option<u32>,
    pub depot_months: Option<u32>,
    pub depot_supply: Option<i64>,
    pub depot_professionalism: Option<Money>,
    pub coastal_permille: i64,
    pub non_coastal_permille: i64,
    pub development_permille: i64,
    pub military_technology: BTreeMap<u32, Money>,
}

impl Default for LandSupplyRules {
    fn default() -> Self {
        Self {
            max_attrition: Money::from(5),
            scorch_cost: None,
            scorch_months: None,
            scorch_impact: None,
            scorch_speed: None,
            scorch_monthly: None,
            depot_cost: None,
            depot_months: None,
            depot_supply: None,
            depot_professionalism: None,
            coastal_permille: 0,
            non_coastal_permille: 0,
            development_permille: 20,
            military_technology: BTreeMap::new(),
        }
    }
}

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
    /// 安装当前内容的陆军补给规则；没有对应脚本的场景沿用默认规则。
    pub fn install_land_supply_rules(&mut self, rules: LandSupplyRules) {
        self.land_supply_rules = rules.into();
    }

    /// 返回该军事科技档位声明的 `supply_limit` 原值；未声明时返回 `None`。
    pub fn declared_technology_supply(&self, level: u32) -> Option<Money> {
        self.land_supply_rules
            .military_technology
            .get(&level)
            .copied()
    }

    /// 按国家已取得的军科累计补给加成，折算为千分比；未取得军科时不加成。
    pub(super) fn technology_supply_permille(&self, tag: &str) -> i64 {
        let Some(level) = self.country(tag).and_then(|country| country.mil_tech) else {
            return 0;
        };
        self.land_supply_rules
            .military_technology
            .range(..=level)
            .fold(0_i64, |sum, (_, amount)| {
                let per_mille = amount.saturating_mul(Money::from(1000)).round();
                sum.saturating_add(i64::try_from(per_mille).unwrap_or_else(|_| {
                    if per_mille.is_sign_negative() {
                        i64::MIN
                    } else {
                        i64::MAX
                    }
                }))
            })
    }

    /// 预览严格晚于今天的下一个 1 日。当天若已是 1 日，则看下个月。
    pub fn supply_forecast(&self, army_id: u32, date: GameDate) -> Option<SupplyForecast> {
        let on = next_supply_date(date)?;
        let army = self.army_rows().get(&army_id)?;
        let province = province_at(army, on);
        let supply_limit = self.land_supply_limit(province, Some(on), Some(&army.country))?;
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
                self.attrition_rates(army, province, Some(on)),
            ),
        })
    }

    pub(super) fn attrition_rates(
        &self,
        army: &Army,
        province: u32,
        on: Option<GameDate>,
    ) -> (i64, Money, i64, Money) {
        let tag = &army.country;
        let local = self.leader_rate(army.general, "land_attrition")
            + self.country_rate(tag, crate::ModifierKey::LandAttrition);
        let hostile = self.provinces[&province]
            .owner
            .as_deref()
            .filter(|owner| self.at_war(tag, owner))
            .map(|owner| {
                let key = crate::ModifierKey::HostileAttrition;
                self.economy_rules.weather.values(province, key, on).fold(
                    self.country_flat(owner, key),
                    |total, (_, value)| match value {
                        crate::ModifierValue::Flat(amount) => total + amount,
                        _ => total,
                    },
                )
            })
            .unwrap_or_default();
        (
            local,
            hostile,
            self.regiment_effects(super::revolution::guard::RegimentClass::Cawa)
                .attrition,
            self.land_supply_rules.max_attrition,
        )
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
            for id in ids {
                let Some(limit) = self.land_supply_limit(
                    province,
                    Some(date),
                    Some(&self.army_rows()[&id].country),
                ) else {
                    continue;
                };
                let modifier = self
                    .guard_modifiers(&self.army_rows()[&id].country)
                    .attrition;
                let local = self.attrition_rates(&self.army_rows()[&id], province, Some(date));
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
        tag: &str,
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
                let limit = self.land_supply_limit(province, Some(on), Some(tag))?;
                Some((province, (total, limit)))
            })
            .collect()
    }

    pub fn province_supply_limit(&self, province: u32) -> Option<u32> {
        self.land_supply_limit(province, self.modifier_date, None)
    }

    pub(super) fn land_supply_limit(
        &self,
        id: u32,
        on: Option<GameDate>,
        tag: Option<&str>,
    ) -> Option<u32> {
        let province = self.province(id)?;
        (province.kind == ProvinceKind::Land).then(|| {
            let rules = &self.land_supply_rules;
            let coast = if self.port_sea(id).is_some() {
                rules.coastal_permille
            } else {
                rules.non_coastal_permille
            };
            supply_limit_value(
                self.military_rules.supply_base,
                province.terrain_supply,
                1250 + i128::from(coast)
                    + i128::from(
                        rules
                            .depot_supply
                            .filter(|_| tag.is_some_and(|t| self.supplied_by_depot(id, t, on)))
                            .unwrap_or_default(),
                    )
                    + i128::from(
                        province
                            .owner
                            .as_deref()
                            .map_or(0, |tag| self.technology_supply_permille(tag)),
                    )
                    + i128::from(
                        self.province_modifiers_on(
                            id,
                            province,
                            crate::ModifierKey::SupplyLimitModifier,
                            on,
                        )
                        .finish()
                        .permille_total,
                    )
                    + i128::from(development_sum(province.development))
                        * i128::from(rules.development_permille),
            )
        })
    }
}

/// 基础和地形补给乘以千分比后向下取整；负修正最多把补给降至零。
fn supply_limit_value(base: u32, terrain: u32, factor: i128) -> u32 {
    let weight = i128::from(base) + i128::from(terrain);
    u32::try_from(weight.saturating_mul(factor.max(0)) / 1000).unwrap_or(u32::MAX)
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
    local: (i64, Money, i64, Money),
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
    local: (i64, Money, i64, Money),
) -> u32 {
    let (local, hostile, cawa, cap) = local;
    let local = if regiment.class == super::revolution::guard::RegimentClass::Cawa {
        local + cawa
    } else {
        local
    };
    let extra = i64::try_from(
        (crate::Money::from(regiment.strength) * hostile / crate::Money::from(100)).floor(),
    )
    .unwrap_or_default();
    let base = i64::from(regiment_loss(regiment, occupation, limit, guard, cap)) + extra;
    (base * (1000 + local) / 1000).clamp(0, i64::from(regiment.strength)) as u32
}

/// 超出上限时百分比为 min(陆地上限, 超出团数 × 10 / 上限)，每人损失按这个比例向下取整。
fn regiment_loss(
    regiment: &crate::Regiment,
    occupation: u32,
    limit: u32,
    modifier: Money,
    cap: Money,
) -> u32 {
    let strength = regiment.strength;
    if occupation <= limit {
        return 0;
    }
    let strength = u128::from(strength);
    let excess = u128::from(occupation - limit);
    let limit = u128::from(limit);
    let ceiling = u128::try_from(
        (Money::from(regiment.strength) * cap.clamp(Money::ZERO, Money::from(100))
            / Money::from(100))
        .floor(),
    )
    .unwrap_or_default();
    let loss = if limit == 0 {
        ceiling
    } else {
        ceiling.min(strength * excess * 10 / (limit * 100))
    };
    let loss = u32::try_from(loss).unwrap_or(u32::MAX);
    if regiment.class != super::revolution::guard::RegimentClass::RevolutionaryGuard {
        return loss;
    }
    u32::try_from(
        (crate::Money::from(loss) * (crate::Money::ONE + modifier).max(crate::Money::ZERO)).floor(),
    )
    .unwrap_or(regiment.strength)
    .min(regiment.strength)
}
