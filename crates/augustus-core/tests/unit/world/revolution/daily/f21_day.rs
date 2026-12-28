// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
use crate::revolution_types::Progress;
#[test]
fn confirmed_center_fills_tomorrow_then_advances_and_rewards_each_destination_once() {
    let mut w = world();
    let start = date();
    w.fire_revolution_event(
        "FRA",
        "center_of_revolution.1000",
        Some(1),
        start,
        None,
        None,
    )
    .unwrap();
    assert!(w.capture_revolution().center.current().is_none());
    choose(&mut w, "center_of_revolution.1000", 0, start);
    let day = |n| start.checked_add_days(n).unwrap();
    w.advance_revolution_day(start).unwrap();
    assert_eq!(w.capture_revolution().spread.slots().count(), 0);
    w.advance_revolution_day(day(1)).unwrap();
    assert_eq!(w.capture_revolution().spread.slots().count(), 3);
    assert_eq!(w.revolution_progress(2), Progress::ZERO);
    w.advance_revolution_day(day(2)).unwrap();
    assert_eq!(w.revolution_progress(2).points().0, 1000);
    assert_eq!(
        w.capture_revolution().center.current().unwrap().last_spread,
        Some(day(2))
    );
    w.provinces.get_mut(&3).unwrap().owner = Some("BBB".into());
    w.reindex_owned_land();
    embrace(&mut w, "FRA");
    for n in 3..=101 {
        w.advance_revolution_day(day(n)).unwrap();
    }
    assert_eq!(w.revolutionary_zeal("FRA").unwrap().0, 6000);
    assert!(!w.set_revolution_in_province(3, true, Some(1)));
    assert_eq!(w.revolutionary_zeal("FRA").unwrap().0, 6000);
}
