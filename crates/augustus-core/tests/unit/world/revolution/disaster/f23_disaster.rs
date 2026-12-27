// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
#[test]
fn french_and_generic_disasters_keep_separate_spread_and_stability_gates() {
    let mut w = world();
    let french = disaster("french_revolution");
    let generic = disaster("revolution");
    w.country_mut("FRA").unwrap().stability = -1;
    let route = w.revolution_disaster("FRA", &french, date()).unwrap();
    assert!(route.potential && route.can_start);
    assert!(
        !w.revolution_disaster("FRA", &generic, date())
            .unwrap()
            .potential
    );
    assert!(
        !w.revolution_disaster("BBB", &generic, date())
            .unwrap()
            .potential
    );
    w.set_revolution_in_province(4, true, None);
    w.country_mut("BBB").unwrap().stability = 2;
    let route = w.revolution_disaster("BBB", &generic, date()).unwrap();
    assert!(route.potential && !route.can_start);
    w.country_mut("BBB").unwrap().stability = 1;
    assert!(
        w.revolution_disaster("BBB", &generic, date())
            .unwrap()
            .can_start
    );
}
