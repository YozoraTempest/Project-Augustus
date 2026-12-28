// SPDX-License-Identifier: GPL-3.0-only

use super::super::super::examples::*;
use super::Ruler;

#[test]
fn bonaparte_and_pretender_commands_survive_restore_with_zero_pip_limit() {
    use crate::{Country, NATIVE_RAID_KIND, REBEL_TAG, RebelBehavior};

    let mut w = world();
    w.military_rules.leader_max_pips = 0;
    embrace(&mut w, "FRA");
    w.fire_revolution_event("FRA", "french_revolution.7", None, date(), None, None)
        .unwrap();

    let mut revolt = w.clone().with_rebel_rules(Default::default());
    revolt
        .countries
        .insert(REBEL_TAG.into(), Country::new(REBEL_TAG));
    let mut pretenders = revolt.rebel_rules().types[NATIVE_RAID_KIND].clone();
    pretenders.id = "pretender_rebels".into();
    pretenders.behavior = RebelBehavior::Pretender;
    pretenders.general = true;
    revolt
        .rebel_rules
        .types
        .insert(pretenders.id.clone(), pretenders);
    choose(&mut revolt, "french_revolution.7", 1, date());
    revolt
        .restore_military(revolt.military.clone(), date())
        .unwrap();
    let army = *revolt.rebels().army_factions.keys().next().unwrap();
    let commander = revolt.army_general(army).unwrap();
    assert_eq!(commander.country, REBEL_TAG);

    choose(&mut w, "french_revolution.7", 0, date());
    w.restore_military(w.military.clone(), date()).unwrap();
    let (&general, napoleon) = w.generals().first_key_value().unwrap();
    for g in [commander, napoleon] {
        assert_eq!([g.fire, g.shock, g.maneuver, g.siege], [0; 4]);
    }
    let court = w.revolution_court("FRA").unwrap();
    let ruler = court.active(Ruler).unwrap();
    assert_eq!(court.ruler_ref(general), Some(&ruler.id));
    assert_eq!(ruler.court.mil, 6);
}

#[test]
fn directory_preserves_the_original_exile_until_trial_revokes_restoration_even_after_mercy() {
    let mut w = world();
    w.disasters.active.insert(
        "FRA".into(),
        crate::ActiveDisaster {
            id: "french_revolution".into(),
            started_on: date(),
        },
    );
    w.enact_disaster_revolution("FRA", date(), 5).unwrap();
    let exile = w
        .revolution_court("FRA")
        .unwrap()
        .slot(Ruler)
        .unwrap()
        .person
        .id
        .clone();
    let mut restored = w.clone();
    assert_eq!(
        restored.restore_french_exile("FRA", false, date()),
        Some(exile.clone())
    );
    w.fire_revolution_event("FRA", "french_revolution.3", None, date(), None, None)
        .unwrap();
    choose(&mut w, "french_revolution.3", 0, date());
    let day = w.script_state().scheduled_events[0].fire_on;
    assert!((270..=450).contains(&date().days_until(day)));
    w.settle_scripts(day, &[], None, None);
    choose(&mut w, "french_revolution.4", 1, day);
    assert_eq!(
        w.revolution_court("FRA")
            .unwrap()
            .slot(Ruler)
            .unwrap()
            .person
            .id,
        exile
    );
    w.fire_revolution_event("FRA", "french_revolution.5", None, day, None, None)
        .unwrap();
    assert!(!w.revolution_flag("FRA", "ruler_of_france_exiled"));
    choose(&mut w, "french_revolution.5", 1, day);
    assert_eq!(w.restore_french_exile("FRA", false, day), None);
    assert!(w.revolution_court("FRA").unwrap().slot(Ruler).is_none());
}
