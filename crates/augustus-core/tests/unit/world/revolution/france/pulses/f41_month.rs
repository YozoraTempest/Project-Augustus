// SPDX-License-Identifier: GPL-3.0-only

use super::super::super::examples::*;
#[test]
fn empty_draw_is_consumed_once_and_debt_has_no_outer_yearly_limit() {
    let mut w = world();
    embrace(&mut w, "FRA");
    w.set_revolution_flag("FRA", "revolution_disaster_revolutionary", true, date());
    w.set_revolution_flag("FRA", "revolutionary_republic_trouble", true, date());
    let mut def = disaster("french_revolution");
    def.monthly_random_events = vec![(800, None)];
    let count = w.disasters.rng.count();
    let pending = w.script_state().pending_events.clone();
    for _ in 0..2 {
        w.revolution_month("FRA", &def, date(), None, None);
    }
    assert_eq!(w.disasters.rng.count(), count + 1);
    assert_eq!(w.script_state().pending_events, pending);
    for (n, limit) in [
        (10, 365),
        (11, 365),
        (12, 365),
        (13, 0),
        (14, 365),
        (15, 365),
        (16, 730),
    ] {
        let id = format!("french_revolution.{n}");
        if limit > 0 {
            assert!(!w.revolution_trouble_ready(
                "FRA",
                &id,
                date().checked_add_days(limit - 1).unwrap()
            ));
        }
        assert!(w.revolution_trouble_ready(
            "FRA",
            &id,
            date().checked_add_days(limit).unwrap()
        ));
    }
}
