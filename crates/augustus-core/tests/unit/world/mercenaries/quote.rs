// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn mercenary_largest_remainders_and_unlocks() {
    let t = Template {
        cavalry_cap: 2,
        cavalry_weight: Money::new(25, 2),
        artillery_weight: Money::new(25, 2),
        ..Default::default()
    };
    assert_eq!(t.composition(6, true, true), [3, 2, 1]);
    assert_eq!(t.composition(20, true, false), [18, 2, 0]);
    assert_eq!(t.composition(20, false, false), [20, 0, 0]);
}
