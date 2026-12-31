// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use RegimentClass::{Regular, RevolutionaryGuard as Guard};

fn cost(class: RegimentClass) -> RegimentCost {
    RegimentCost {
        maintenance_rate: 0,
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
