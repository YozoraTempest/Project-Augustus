// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::rules;
use super::*;

fn regime() -> AuthorityRules {
    AuthorityRules {
        absolutism_enabled: true,
        zeal_enabled: true,
        uses_revolutionary_zeal: true,
        absolutism_cap: MilliPoints(40000),
        zeal_base: MilliPoints(50000),
        zeal_modifiers: MilliPoints(25000),
        zeal_limit: MilliPoints(100000),
        starting_zeal: MilliPoints(50000),
    }
}

#[test]
fn preview_and_repeated_month_do_not_compound_across_year_boundary() {
    let mut state = Authority::default();
    let mut abs = MilliPoints(0);
    state.refresh(regime(), &mut abs);
    let start = GameDate::new(1750, 7, 1).unwrap();
    for (year, rate, expected) in [(0, -4000, 46000), (1, 1001, 47001)] {
        for month in 0..12 {
            let date = start.checked_add_months(year * 12 + month).unwrap();
            let preview = state.preview_month(date, MilliPoints(rate)).unwrap();
            assert_eq!(state.preview_month(date, MilliPoints(rate)), Some(preview));
            assert_eq!(state.settle_month(date, MilliPoints(rate)), Some(preview));
            assert_eq!(
                state.settle_month(date.checked_add_days(1).unwrap(), MilliPoints(rate)),
                None
            );
            if month == 11 {
                assert_eq!(
                    preview,
                    ZealBalance {
                        points: MilliPoints(expected),
                        remainder: 0
                    }
                );
            }
        }
    }
}

#[test]
fn reform_switch_clamps_only_the_active_balance_and_restores_absolutism() {
    let mut state = Authority::default();
    let mut abs = MilliPoints(80000);
    let rules = rules();
    let mut r = regime();
    state.refresh(r, &mut abs);
    state.add_absolutism(&mut abs, MilliPoints(-5000));
    assert_eq!(abs, MilliPoints(80000));
    state.apply(ZealChange::Spread(10), &rules);
    state.apply(ZealChange::Strengthening, &rules);
    state.apply(ZealChange::LostWar, &rules);
    state.apply(
        ZealChange::RebelSupport {
            development: 10,
            at_war: true,
        },
        &rules,
    );
    state.apply(
        ZealChange::RebelSupport {
            development: 10,
            at_war: false,
        },
        &rules,
    );
    assert_eq!(
        state.effective(abs),
        (EffectiveAuthority::Zeal, MilliPoints(36600))
    );
    r.zeal_modifiers = MilliPoints(-20000);
    state.refresh(r, &mut abs);
    assert_eq!(state.effective(abs).1, MilliPoints(30000));
    r.zeal_enabled = false;
    state.refresh(r, &mut abs);
    assert_eq!(
        state.effective(abs),
        (EffectiveAuthority::Absolutism, MilliPoints(40000))
    );
    assert_eq!(
        state.apply(ZealChange::Script(MilliPoints::ONE), &rules),
        None
    );
    state.add_absolutism(&mut abs, MilliPoints(-5000));
    assert_eq!(state.effective(abs).1, MilliPoints(35000));
    state.refresh(regime(), &mut abs);
    assert_eq!(state.effective(abs).1, MilliPoints(50000));
}
