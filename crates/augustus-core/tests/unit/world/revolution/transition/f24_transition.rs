// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
use crate::revolution_types::{MilliPoints, RevolutionBlock};
#[test]
fn passive_conversion_bypasses_button_but_claim_must_match_the_incumbent() {
    let mut w = world();
    w.disasters.active.insert(
        "BBB".into(),
        crate::ActiveDisaster {
            id: "revolution".into(),
            started_on: date(),
        },
    );
    w.set_revolution_flag("BBB", "had_revolution", true, date());
    assert_eq!(
        w.can_embrace_revolution("BBB"),
        Err(RevolutionBlock::ActiveDisaster)
    );
    w.enact_disaster_revolution("BBB", date(), 1).unwrap();
    assert_eq!(w.revolution_target(), Some(&country("BBB")));
    embrace(&mut w, "FRA");
    assert_eq!(
        w.has_reform("FRA", "junior_revolutionary_republic_reform"),
        Some(true)
    );
    w.add_revolutionary_zeal("FRA", MilliPoints(25000));
    let claim = |w: &mut crate::World| {
        w.claim_revolution_target(&country("BBB"), &[country("FRA")], date())
    };
    assert_eq!(claim(&mut w), Ok(country("FRA")));
    assert_eq!(claim(&mut w), Err(RevolutionBlock::StaleTarget));
    assert_eq!(
        w.has_reform("FRA", "revolutionary_republic_reform"),
        Some(true)
    );
}
