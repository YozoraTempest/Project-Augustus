// SPDX-License-Identifier: GPL-3.0-only

use super::{RegimentClass, orders::Resources};
use crate::{Money, REGIMENT_STRENGTH, world::economy::CountryArmyCost};

/// 三项单独取自生效规则。招募只取专属字段，不接受无前缀的第二个倍率。
#[derive(Clone, Copy)]
pub struct GuardFactors {
    pub recruitment: Money,
    pub maintenance: Money,
    pub reinforcement: Money,
}

#[derive(Clone, Copy)]
pub struct RegimentCost {
    pub class: RegimentClass,
    /// MilitaryRules::cost(kind)，不含所在地折扣。
    pub base: Money,
    pub maintenance_rate: i64,
    pub land_maintenance_factor: Money,
    pub guard: GuardFactors,
}

impl RegimentCost {
    fn factor(self, guard_factor: Money) -> Money {
        if self.class == RegimentClass::RevolutionaryGuard {
            guard_factor
        } else {
            Money::ONE
        }
    }

    pub fn recruitment(self, modifier: Money, manpower: u64) -> Resources {
        let base = self.base * self.factor(self.guard.recruitment);
        Resources {
            gold: crate::military::recruitment_price(base, modifier),
            manpower,
        }
    }

    fn annual_base(self) -> Money {
        self.base * self.land_maintenance_factor
    }

    pub fn reinforcements(self, extra_land_reinforce_cost: Money) -> Reinforcement {
        self.checked_reinforcements(extra_land_reinforce_cost)
            .expect("reinforcement cost overflow")
    }

    pub(in crate::world) fn checked_reinforcements(
        self,
        extra_land_reinforce_cost: Money,
    ) -> Option<Reinforcement> {
        Some(Reinforcement {
            full_cost: self
                .base
                .checked_mul(self.land_maintenance_factor)?
                .checked_mul(extra_land_reinforce_cost)?
                .checked_mul(self.factor(self.guard.reinforcement))?,
        })
    }
}

pub struct Maintenance {
    pub country_modifier: Money,
    pub guard_modifier: Money,
    pub slider_permille: u16,
}

pub(in crate::world) struct MaintenanceQuote {
    pub annual: CountryArmyCost,
    pub monthly: Money,
}

impl Maintenance {
    /// 每个现役团输入一次，含运输中的团。超编回调绑定 MilitaryRules::excess_annual_maintenance。
    pub(in crate::world) fn quote(
        &self,
        regiments: impl IntoIterator<Item = (RegimentCost, bool, bool)>,
        limit: u64,
        excess: impl FnOnce(Money, u64, u64) -> Money,
    ) -> MaintenanceQuote {
        let slider = Money::new(500 + i64::from(self.slider_permille / 2), 3);
        let mut base_annual = Money::ZERO;
        let mut count = 0;
        for (cost, drilling, counts) in regiments {
            let modifier = self.country_modifier + cost.class.guard_only(self.guard_modifier);
            let upkeep = cost.annual_base()
                * cost.factor(cost.guard.maintenance)
                * Money::new((1000 + cost.maintenance_rate).max(0), 3)
                * (Money::ONE + modifier).max(Money::ZERO);
            base_annual += if drilling { upkeep } else { upkeep * slider };
            count += u64::from(counts);
        }
        let annual = CountryArmyCost {
            base_annual,
            excess_annual: excess(base_annual, count, limit),
        };
        MaintenanceQuote {
            monthly: annual.total_annual() / Money::from(12),
            annual,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Reinforcement {
    full_cost: Money,
}

impl Reinforcement {
    pub fn price(self, men: u64) -> Money {
        self.checked_price(men)
            .expect("reinforcement price overflow")
    }

    pub(in crate::world) fn checked_price(self, men: u64) -> Option<Money> {
        Some(
            (Money::from(men).checked_mul(self.full_cost)? / Money::from(REGIMENT_STRENGTH))
                .trunc_with_scale(3),
        )
    }

    /// 预测与实结均沿用同一分配次序，以截断后的实际支付判定可负担人数。
    pub fn quote(self, wanted: u64, strength: u32, budget: Resources) -> Resources {
        let missing = u64::from(REGIMENT_STRENGTH.saturating_sub(strength));
        let mut low = 0;
        let mut high = wanted.min(missing).min(budget.manpower);
        while low < high {
            let mid = low + (high - low).div_ceil(2);
            if self.price(mid) <= budget.gold {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        Resources {
            gold: self.price(low),
            manpower: low,
        }
    }

    pub fn apply(self, wanted: u64, strength: &mut u32, budget: &mut Resources) -> Resources {
        let grant = self.quote(wanted, *strength, *budget);
        *strength += grant.manpower as u32;
        budget.gold -= grant.gold;
        budget.manpower -= grant.manpower;
        grant
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/world/revolution/guard/costs/f42_cost.rs"]
mod f42_cost;
