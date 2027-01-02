// SPDX-License-Identifier: GPL-3.0-only

use super::super::super::examples::*;
use crate::{ActiveDisaster, revolution_types::MilliPoints};
#[test]
fn bonaparte_keeps_his_command_target_and_zeal_through_coronation_and_calendar_pulses() {
    let mut w = world();
    std::sync::Arc::make_mut(&mut w.script_catalog).four_year_events =
        vec![(100, "napoleon.2".into())];
    w.disasters.active.insert(
        "FRA".into(),
        ActiveDisaster {
            id: "french_revolution".into(),
            started_on: date(),
        },
    );
    w.fire_revolution_event("FRA", "french_revolution.1", None, date(), None, None)
        .unwrap();
    choose(&mut w, "french_revolution.1", 2, date());
    choose(&mut w, "french_revolution.2", 0, date());
    w.fire_revolution_event("FRA", "french_revolution.7", None, date(), None, None)
        .unwrap();
    choose(&mut w, "french_revolution.7", 0, date());
    let leader = *w.generals().keys().next().unwrap();
    let person = w
        .revolution_court("FRA")
        .unwrap()
        .ruler_ref(leader)
        .unwrap()
        .clone();
    let mut french = disaster("french_revolution");
    french.on_end_event = Some("french_revolution.18".into());
    w.disaster_rules.definitions.push(french);
    w.settle_disasters(date(), None, None);
    assert!(!w.disasters.active.contains_key("FRA"));
    assert_eq!(
        w.script_state().variable(
            &crate::script::ScopeTarget::Country("FRA".into()),
            "total_disasters_completed_counter"
        ),
        1000
    );
    choose(&mut w, "french_revolution.18", 3, date());
    let end = w
        .script_state()
        .scheduled_events
        .iter()
        .find(|e| e.event_id == "french_revolution.9")
        .unwrap()
        .fire_on;
    assert!((365..=1095).contains(&date().days_until(end)));
    w.settle_scripts(end, &[], None, None);
    let zeal = w.revolutionary_zeal("FRA").unwrap();
    assert!(zeal > MilliPoints(0));
    let republic = serde_json::to_value(w.script_state()).unwrap();
    let mut broken = w.clone();
    std::sync::Arc::make_mut(&mut broken.script_catalog)
        .government_rules
        .reforms
        .remove("revolutionary_empire_reform");
    assert!(broken.proclaim_revolutionary_empire("FRA", end).is_err());
    assert_eq!(broken.revolution_target(), Some(&country("FRA")));
    assert_eq!(broken.government("FRA").unwrap().kind, "republic");
    assert_eq!(broken.revolutionary_zeal("FRA"), Some(zeal));
    choose(&mut w, "french_revolution.9", 0, end);
    assert_eq!(
        serde_json::to_value(broken.script_state()).unwrap(),
        republic
    );
    assert!(
        !w.script_state()
            .pending_events
            .iter()
            .any(|p| p.event_id == "french_revolution.9")
    );
    assert_eq!(w.revolutionary_zeal("FRA"), Some(zeal));
    assert_eq!(w.revolution_target(), Some(&country("FRA")));
    assert_eq!(
        w.revolution_court("FRA").unwrap().ruler_ref(leader),
        Some(&person)
    );
    assert_eq!(w.government("FRA").unwrap().kind, "monarchy");
    let pulse = crate::GameDate::new(1804, 1, 1).unwrap();
    w.settle_scripts(pulse, &[], None, None);
    let count = w.script_state().rng.count();
    w.settle_scripts(pulse, &[], None, None);
    assert_eq!(w.script_state().rng.count(), count);
    assert_eq!(
        w.script_state()
            .pending_events
            .iter()
            .filter(|p| p.event_id == "napoleon.2")
            .count(),
        1
    );
}
