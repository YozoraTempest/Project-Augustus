// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
use crate::script::Evaluator;
#[test]
fn disabled_human_and_reserved_seats_leave_pending_choices_and_rng_untouched() {
    let mut w = world();
    w.fire_revolution_event("FRA", "french_revolution.1", None, date(), None, None)
        .unwrap();
    let before = w.script_state().rng.count();
    let check = |w: &crate::World| {
        assert_eq!(w.script_state().pending_events.len(), 1);
        let p = &w.script_state().pending_events[0];
        // Without the disaster the second choice needs a missing follow-up event.
        assert_eq!(Evaluator::new(w, date(), None).legal_options(p), vec![1]);
        let mut attempt = w.clone();
        assert!(
            attempt
                .execute(
                    crate::Command::ResolveEventOption {
                        country: "FRA".into(),
                        instance_id: p.instance_id,
                        option_index: 2
                    },
                    date()
                )
                .is_err()
        );
        assert_eq!(
            attempt.script_state().pending_events[0].instance_id,
            p.instance_id
        );
        assert_eq!(attempt.script_state().rng.count(), before);
        assert_eq!(w.script_state().rng.count(), before);
    };
    check(&w);
    w.settle_scripts(date(), &[], None, None);
    check(&w);
    w.settle_scripts(date(), &[], Some(&["FRA"]), None);
    check(&w);
    let mut held = w.clone().with_history_requires_seat(["FRA".into()].into());
    held.settle_scripts(date(), &[], Some(&[]), None);
    check(&held);
    w.disasters.active.insert(
        "FRA".into(),
        crate::ActiveDisaster {
            id: "french_revolution".into(),
            started_on: date(),
        },
    );
    let p = &w.script_state().pending_events[0];
    assert_eq!(
        Evaluator::new(&w, date(), None).legal_options(p),
        vec![1, 2]
    );
    assert_eq!(w.script_state().rng.count(), before);
    w.settle_scripts(date(), &[], Some(&[]), None);
    assert!(
        w.script_state()
            .pending_events
            .iter()
            .all(|e| e.event_id != "french_revolution.1")
    );
    assert!(w.script_state().rng.count() > before);
}
