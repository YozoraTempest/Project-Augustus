// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::BTreeMap;

use crate::{
    Army, GameDate, Money, REGIMENT_STRENGTH, UnitKind,
    compute::{BatchSize, per_owner},
};

use super::supply::{next_supply_date, province_at, scoped_regiment_loss};
use super::{World, revolution::guard::RegimentClass};

#[derive(Debug, Clone, PartialEq, Eq)]
/// 月初结算时一支军队得到的补员人数、费用以及资源短缺情况。
pub struct ArmyReinforcement {
    pub men: u64,
    pub cost: Money,
    full: bool,
    pub short_manpower: bool,
    pub short_sailors: bool,
    pub short_treasury: bool,
}

impl ArmyReinforcement {
    fn label(&self) -> String {
        if self.full {
            return "core_text：core_text".to_owned();
        }
        let mut text = format!(
            "core_text：+{} core_text，{:.3} core_text",
            self.men, self.cost
        );
        let mut reasons = Vec::new();
        if self.short_manpower || self.short_sailors {
            reasons.push("core_text");
        }
        if self.short_treasury {
            reasons.push("core_text");
        }
        if !reasons.is_empty() {
            text.push('（');
            text.push_str(&reasons.join("、"));
            text.push('）');
        }
        text
    }
}

#[derive(Debug)]
struct CountryReinforcement {
    manpower: u64,
    sailors: u32,
    cost: Money,
    grants: Vec<(u32, usize, u32)>,
    armies: BTreeMap<u32, ArmyReinforcement>,
}

struct RegimentDemand {
    index: usize,
    kind: UnitKind,
    class: super::revolution::guard::RegimentClass,
    strength: u32,
    wanted: u64,
}

struct ArmyDemand {
    id: u32,
    full: bool,
    regiments: Vec<RegimentDemand>,
}

impl World {
    /// 下一次月初结算军费、恢复人力、抵达并损耗之后，这支军队会得到的补员。
    pub fn army_reinforcement_text(&self, army_id: u32, date: GameDate) -> Option<String> {
        self.army_reinforcement(army_id, date)
            .as_ref()
            .map(ArmyReinforcement::label)
    }

    /// 返回 `army_id` 对应军队在 `date` 后下一次月初结算的补员预测；不参加结算时返回空。
    pub fn army_reinforcement(&self, army_id: u32, date: GameDate) -> Option<ArmyReinforcement> {
        let tag = &self.army_rows().get(&army_id)?.country;
        if tag == crate::REBEL_TAG {
            return None;
        }
        let next = next_supply_date(date)?;
        let mut plan = self.reinforcement_plan(tag, Some(next), || {
            let (budget, annual_income) = self.budget_before_reinforcement(tag);
            (
                self.forecast_settled_treasury(tag, next, annual_income, budget.balance()),
                self.manpower_before_reinforcement(tag),
            )
        });
        plan.armies.remove(&army_id)
    }

    pub(super) fn forecast_reinforcement_cost(
        &self,
        tag: &str,
        date: GameDate,
        annual_income: Money,
        operating_balance: Money,
    ) -> Money {
        let Some(next) = self.reinforcement_forecast_date(tag, date) else {
            return Money::ZERO;
        };
        let treasury = self.forecast_settled_treasury(tag, next, annual_income, operating_balance);
        if treasury <= Money::ZERO {
            return Money::ZERO;
        }
        self.reinforcement_plan(tag, Some(next), || {
            (treasury, self.manpower_before_reinforcement(tag))
        })
        .cost
    }

    /// 使用当前国库和人力给各国不满编团补员。调用方须先完成月初军费、人力恢复和损耗。
    pub(crate) fn reinforce_armies(&mut self) {
        self.recover_mercenaries();
        let tags: Vec<_> = self
            .countries
            .keys()
            .filter(|t| *t != crate::REBEL_TAG)
            .cloned()
            .collect();
        for tag in tags {
            let treasury = self.countries[&tag].finances.treasury();
            let manpower = self.countries[&tag]
                .manpower
                .as_ref()
                .expect("core_text")
                .available;
            let plan = self.reinforcement_plan(&tag, None, || (treasury, manpower));
            for (army_id, index, men) in plan.grants {
                if let Some(pool) = self.military.mercenaries.pool_mut(army_id) {
                    self.change_log.mark(D::MERCENARIES);
                    pool.balance -= Money::from(men);
                }
                self.change_log.army(D::MILITARY, army_id, &tag);
                let regiment = &mut self
                    .military
                    .armies
                    .get_mut(&army_id)
                    .expect("core_text")
                    .regiments[index];
                regiment.drill.reinforce(regiment.strength, men);
                regiment.strength += men;
            }
            let country = self.countries.get_mut(&tag).expect("core_text");
            country.finances.settle_reinforcement(plan.cost);
            country.manpower.as_mut().expect("core_text").available -= plan.manpower;
            if plan.sailors > 0 {
                let (stock, cap) = self.sailors(&tag);
                self.store_sailors(&tag, stock - plan.sailors, cap);
            }
            if plan.manpower > 0 || plan.sailors > 0 || plan.cost > Money::ZERO {
                self.change_log.country(D::TREASURY | D::MANPOWER, &tag);
            }
        }
    }

    /// 下一次补员看到的国库：税额按控制者计入，再扣除维护，允许余额为负。
    /// 本月恢复的人力可以当月补进部队。超过上限的储备不再增长。
    fn manpower_before_reinforcement(&self, tag: &str) -> u64 {
        self.country_manpower(tag)
            .map_or(0, |summary| summary.available + summary.monthly_recovery)
    }

    fn reinforcement_plan(
        &self,
        tag: &str,
        on: Option<GameDate>,
        available: impl FnOnce() -> (Money, u64),
    ) -> CountryReinforcement {
        let demands = self.reinforcement_demands(tag, on);
        let (treasury, manpower) = if demands.iter().any(|army| !army.regiments.is_empty()) {
            available()
        } else {
            (Money::ZERO, 0)
        };
        let sailors = if demands
            .iter()
            .flat_map(|a| &a.regiments)
            .any(|r| r.class == RegimentClass::Marine)
        {
            if on.is_some() {
                self.sailors_before_reinforcement(tag)
            } else {
                self.sailors(tag).0
            }
        } else {
            0
        };
        self.resolve_reinforcement(treasury, manpower, sailors, demands, on.is_some())
    }

    fn reinforcement_forecast_date(&self, tag: &str, date: GameDate) -> Option<GameDate> {
        if tag == crate::REBEL_TAG
            || self.military_rules.extra_land_reinforce_cost.is_zero()
            || self.military_rules.land_maintenance_factor.is_zero()
            || self.monthly_reinforcement_men(tag, Money::ONE) == 0
        {
            return None;
        }
        next_supply_date(date)
    }

    // 逐团补足全部需求的费用上界。沿用预测的移动、战斗、损耗、速度与截断，
    // 不假设有任何收入。兵源、雇佣储备和偿债后的实际国库只能限制分配数量。
    pub(super) fn reinforcement_cost_ceiling(&self, tag: &str, date: GameDate) -> Option<Money> {
        let Some(next) = self.reinforcement_forecast_date(tag, date) else {
            return Some(Money::ZERO);
        };
        let mut total = Money::ZERO;
        for army in self.reinforcement_demands(tag, Some(next)) {
            let company = self.mercenary_pool(army.id).is_some();
            for r in army.regiments {
                let factor = self.reinforcement_factor(r.class, company);
                let extra = self
                    .military_rules
                    .extra_land_reinforce_cost
                    .checked_mul(factor)?;
                let price = self
                    .regiment_cost(r.kind, r.class)
                    .checked_reinforcements(extra)?;
                total = total.checked_add(price.checked_price(r.wanted)?.max(Money::ZERO))?;
            }
        }
        Some(total)
    }

    fn reinforcement_demands(&self, tag: &str, on: Option<GameDate>) -> Vec<ArmyDemand> {
        let targets: Vec<_> = self
            .military
            .armies
            .values()
            .filter(|army| army.country == tag && army.battle_id().is_none() && !army.retreating)
            .collect();
        let supply = on.map(|on| self.reinforcement_supply_load(tag, &targets, on));
        per_owner(
            &targets,
            16,
            BatchSize::Ordinary,
            |army| army.regiments.len(),
            |army| {
                let province = on.map_or(army.province, |on| province_at(army, on));
                let overload = supply
                    .as_ref()
                    .and_then(|loads| loads.get(&province).copied());
                self.reinforcement_demand(tag, army, province, overload.zip(on))
            },
        )
    }

    fn reinforcement_demand(
        &self,
        tag: &str,
        army: &Army,
        province: u32,
        overload: Option<((u32, u32), GameDate)>,
    ) -> ArmyDemand {
        let rate = self.monthly_reinforcement_men(
            tag,
            self.reinforcement_location(
                province,
                tag,
                overload.map(|(_, d)| d).or(self.modifier_date),
            ),
        );
        let speed = self.country_factor(tag, crate::ModifierKey::ReinforceSpeed)
            + self.combat_unit_rate(army.id(), "reinforce_speed");

        let mut has_live_regiment = false;
        let mut all_live_full = true;
        let mut regiments = Vec::new();
        for (index, regiment) in army.regiments.iter().enumerate() {
            let loss = overload.map_or(0, |((total, limit), on)| {
                scoped_regiment_loss(
                    regiment,
                    total,
                    limit,
                    self.guard_modifiers(tag).attrition,
                    self.attrition_rates(army, province, Some(on)),
                )
            });
            let strength = regiment.strength.saturating_sub(loss);
            if strength == 0 {
                continue;
            }
            has_live_regiment = true;
            if strength < REGIMENT_STRENGTH {
                all_live_full = false;
                let speed = (speed + self.regiment_effects(regiment.class).reinforce_speed).max(0);
                let rate = u64::try_from((Money::from(rate) * Money::new(speed, 3)).floor())
                    .unwrap_or_default();
                let wanted = u64::from(REGIMENT_STRENGTH - strength).min(rate);
                if wanted > 0 {
                    regiments.push(RegimentDemand {
                        index,
                        kind: regiment.kind,
                        class: regiment.class,
                        strength,
                        wanted,
                    });
                }
            }
        }
        ArmyDemand {
            id: army.id(),
            full: has_live_regiment && all_live_full,
            regiments,
        }
    }

    fn reinforcement_factor(&self, class: RegimentClass, company: bool) -> Money {
        if company {
            (Money::ONE + self.script_catalog.mercenaries.rules.reinforce).max(Money::ZERO)
        } else {
            Money::new(
                (1000 + self.regiment_effects(class).reinforce_cost).max(0),
                3,
            )
        }
    }

    // 军队按编号、团按表内顺序竞争同一国库和人力；每次分配会改变后续可用额度。
    fn resolve_reinforcement(
        &self,
        mut treasury: Money,
        mut manpower: u64,
        sailors: u32,
        demands: Vec<ArmyDemand>,
        forecast: bool,
    ) -> CountryReinforcement {
        let mut grants = Vec::new();
        let mut armies = BTreeMap::new();
        let initial_manpower = manpower;
        let mut crew = u64::from(sailors);
        let mut total_cost = Money::ZERO;
        let mut blocked: [Option<ReinforcementBlock>; 2] = [None, None];
        for army in demands {
            let rules = &self.script_catalog.mercenaries.rules;
            let mut company = self.mercenary_pool(army.id).map(|pool| {
                if forecast {
                    pool.recovered(rules, true)
                        .floor()
                        .try_into()
                        .unwrap_or_default()
                } else {
                    pool.men()
                }
            });
            let mut report = ArmyReinforcement {
                men: 0,
                cost: Money::ZERO,
                full: army.full,
                short_manpower: false,
                short_sailors: false,
                short_treasury: false,
            };
            for RegimentDemand {
                index,
                kind,
                class,
                strength,
                wanted,
            } in army.regiments
            {
                use super::revolution::guard::orders::Resources;
                let factor = self.reinforcement_factor(class, company.is_some());
                let price = self
                    .regiment_cost(kind, class)
                    .reinforcements(self.military_rules.extra_land_reinforce_cost * factor);
                if let Some(reserve) = company.as_mut() {
                    let grant = price.quote(
                        wanted,
                        strength,
                        Resources {
                            gold: treasury.max(Money::ZERO),
                            manpower: *reserve,
                        },
                    );
                    report.short_manpower |= *reserve < wanted;
                    report.short_treasury |= grant.manpower < wanted.min(*reserve);
                    if grant.manpower > 0 {
                        *reserve -= grant.manpower;
                        report.men += grant.manpower;
                        treasury -= grant.gold;
                        report.cost += grant.gold;
                        total_cost += grant.gold;
                        grants.push((army.id, index, grant.manpower as u32));
                    }
                    continue;
                }
                // 按实际到账人数计价，人力不足时反求可补人数。人力按团向上取整。
                let usage = (1000 + self.regiment_effects(class).manpower_usage).max(0) as u64;
                let marine = class == RegimentClass::Marine;
                let stock = if marine { &mut crew } else { &mut manpower };
                let shortage = if marine {
                    &mut report.short_sailors
                } else {
                    &mut report.short_manpower
                };
                let blocked = &mut blocked[usize::from(marine)];
                let available = stock
                    .saturating_mul(1000)
                    .checked_div(usage)
                    .unwrap_or(wanted);
                let grant = price.quote(
                    wanted,
                    strength,
                    Resources {
                        gold: treasury,
                        manpower: available,
                    },
                );
                let affordable = grant.manpower;
                let by_manpower = wanted.min(available);
                if let Some(reason) = blocked {
                    *shortage |=
                        matches!(reason, ReinforcementBlock::Manpower) || available < wanted;
                    report.short_treasury |= matches!(reason, ReinforcementBlock::Treasury)
                        || price.price(wanted) > treasury;
                    continue;
                }
                if affordable == 0 {
                    *shortage |= available < wanted;
                    report.short_treasury |= price.price(wanted) > treasury;
                    *blocked = Some(if available == 0 {
                        ReinforcementBlock::Manpower
                    } else {
                        ReinforcementBlock::Treasury
                    });
                    continue;
                }
                let cost = grant.gold;
                treasury -= cost;
                let spent = (affordable * usage).div_ceil(1000);
                *stock -= spent;
                total_cost += cost;
                report.men += affordable;
                report.cost += cost;
                grants.push((
                    army.id,
                    index,
                    u32::try_from(affordable).expect("core_text"),
                ));
                if affordable < by_manpower {
                    report.short_treasury = true;
                }
                if by_manpower < wanted {
                    *shortage = true;
                }
            }
            armies.insert(army.id, report);
        }
        CountryReinforcement {
            manpower: initial_manpower - manpower,
            sailors: sailors - crew as u32,
            cost: total_cost,
            grants,
            armies,
        }
    }

    /// 补员人数按维护滑条和地点缩放，再向下取整。
    fn monthly_reinforcement_men(&self, tag: &str, location: Money) -> u64 {
        let maintenance = Money::new(
            i64::from(self.countries[tag].finances.army_maintenance_permille()),
            3,
        );
        let amount = Money::from(REGIMENT_STRENGTH)
            * self.military_rules.monthly_reinforce
            * location
            * maintenance;
        let whole = amount.floor();
        if whole <= Money::ZERO {
            return 0;
        }
        u64::try_from(whole).unwrap_or(u64::MAX)
    }

    /// 本国且控制为 100%，无主陆地为 10%，外国或被占领为 50%。
    fn reinforcement_location(
        &self,
        province_id: u32,
        country: &str,
        on: Option<GameDate>,
    ) -> Money {
        let province = self.province(province_id).expect("core_text");
        if self.supplied_by_depot(province_id, country, on)
            || (province.owner.as_deref() == Some(country)
                && province.controller.as_deref() == Some(country))
        {
            Money::ONE
        } else if province.owner.is_none() {
            Money::new(1, 1)
        } else {
            Money::new(5, 1)
        }
    }
}

#[derive(Clone, Copy)]
enum ReinforcementBlock {
    Manpower,
    Treasury,
}
