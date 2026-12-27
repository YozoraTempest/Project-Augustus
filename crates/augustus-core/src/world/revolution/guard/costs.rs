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
    pub land_maintenance_factor: Money,
    pub guard: GuardFactors,
}

impl RegimentCost {
    fn factor(self, guard_factor: Money) -> Money {
        match self.class {
            RegimentClass::Regular => Money::ONE,
            RegimentClass::RevolutionaryGuard => guard_factor,
        }
    }

    pub fn recruitment(self, modifier: Money, manpower: u64) -> Resources {
        let price = self.base
            * self.factor(self.guard.recruitment)
            * (Money::ONE + modifier).max(Money::new(2, 1));
        Resources {
            gold: price.trunc_with_scale(3),
            manpower,
        }
    }

    fn annual_base(self) -> Money {
        self.base * self.land_maintenance_factor
    }

    pub fn reinforcements(self, extra_land_reinforce_cost: Money) -> Reinforcement {
        Reinforcement {
            full_cost: self.annual_base()
                * extra_land_reinforce_cost
                * self.factor(self.guard.reinforcement),
        }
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
        (Money::from(men) * self.full_cost / Money::from(REGIMENT_STRENGTH)).trunc_with_scale(3)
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
mod f42_cost {
    use super::*;
    use RegimentClass::{Regular, RevolutionaryGuard as Guard};

    fn cost(class: RegimentClass) -> RegimentCost {
        RegimentCost {
            class,
            base: 12.into(),
            land_maintenance_factor: Money::new(25, 2),
            guard: GuardFactors {
                recruitment: Money::TWO,
                maintenance: Money::new(15, 1),
                reinforcement: Money::ONE,
            },
        }
    }

    #[test]
    fn discounted_enlistment_keeps_manpower_and_mixed_monthly_upkeep_independent() {
        let guard = cost(Guard);
        let regular = cost(Regular);
        assert_eq!(
            guard.recruitment(Money::new(-33333, 5), 750),
            Resources {
                gold: 16.into(),
                manpower: 750
            }
        );
        assert_eq!(
            regular.recruitment(-Money::ONE, 750).gold,
            Money::new(24, 1)
        );
        let rates = Maintenance {
            country_modifier: Money::new(5, 1),
            guard_modifier: Money::new(5, 1),
            slider_permille: 0,
        };
        let quote = rates.quote(
            [
                (regular, false, true),
                (guard, true, true),
                (guard, false, true),
            ],
            2,
            |base, count, limit| {
                assert_eq!((count, limit), (3, 2));
                // 三团占两位，超编系数 2 时加收一年基础费。
                base
            },
        );
        assert_eq!(quote.annual.base_annual, Money::new(1575, 2));
        assert_eq!(quote.monthly, Money::new(2625, 3));
    }

    #[test]
    fn affordable_recruits_match_forecast_and_actual_strength_after_truncation() {
        let mut guard = cost(Guard);
        guard.base = Money::new(75, 1);
        let regular_price = guard.reinforcements(Money::TWO);
        assert_eq!(regular_price.price(100), Money::new(375, 3));
        guard.guard.reinforcement = Money::TWO;
        let rate = guard.reinforcements(Money::TWO);
        let mut budget = Resources {
            gold: Money::new(22, 3),
            manpower: 50,
        };
        let mut strength = 900;
        let forecast = rate.quote(100, strength, budget);
        assert_eq!(
            forecast,
            Resources {
                gold: Money::new(22, 3),
                manpower: 3
            }
        );
        assert_eq!(rate.apply(100, &mut strength, &mut budget), forecast);
        assert_eq!(strength, 903);
        assert_eq!(
            budget,
            Resources {
                gold: Money::ZERO,
                manpower: 47
            }
        );
        assert_eq!(rate.quote(100, strength, budget).manpower, 0);
        budget.gold = Money::ONE;
        assert_eq!(rate.apply(100, &mut strength, &mut budget).manpower, 47);
        assert_eq!(strength, 950);
        budget.manpower = 100;
        let remaining = rate.quote(100, strength, budget);
        assert_eq!(remaining.manpower, 50);
        assert_eq!(rate.apply(100, &mut strength, &mut budget), remaining);
        assert_eq!(strength, REGIMENT_STRENGTH);
    }
}
