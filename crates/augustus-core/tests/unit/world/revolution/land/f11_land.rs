// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
#[test]
fn uncored_states_and_territorial_cores_follow_both_owners_after_cession() {
    let mut w = world();
    w.set_revolution_in_province(2, true, None);
    w.set_revolution_in_province(3, true, None);
    let before = w.revolution_coverage("FRA");
    assert_eq!(
        (
            before.states.completed,
            before.states.eligible,
            before.nationwide.completed
        ),
        (30, 60, 60)
    );
    w.provinces.get_mut(&3).unwrap().owner = Some("BBB".into());
    w.reindex_owned_land();
    assert_eq!(w.revolution_coverage("FRA").nationwide.completed, 30);
    assert_eq!(w.revolution_coverage("BBB").states.completed, 30);
}
