// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn land_cap_changes_forecast_and_actual_loss() {
    for (cap, expected) in [
        (Money::ONE, 60),
        (Money::ZERO, 0),
        (Money::new(15, 1), 90),
        (Money::from(5), 120),
    ] {
        let mut w = world();
        w.land_supply_rules.max_attrition = cap;
        assert_eq!(w.supply_forecast(1, date()).unwrap().loss, expected);
        Simulation::new(date()).advance_days(&mut w, 1, None);
        assert_eq!(w.armies()[&1].strength(), 6000 - u64::from(expected));
    }
}
