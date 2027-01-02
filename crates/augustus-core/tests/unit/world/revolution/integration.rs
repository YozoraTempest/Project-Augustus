// SPDX-License-Identifier: GPL-3.0-only
use super::{examples::*, treaty::RevolutionTerm, war::RevolutionCb};
use crate::{
    CasusBelli, Command, OpeningWarSpec, PeaceTerms, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope,
    SavedGame, Simulation, World,
    revolution_types::Progress,
    sync::{SeatFrame, SeatSyncTarget},
};

fn center_world() -> World {
    let mut w = world();
    w.fire_revolution_event(
        "FRA",
        "center_of_revolution.1000",
        Some(1),
        date(),
        None,
        None,
    )
    .unwrap();
    choose(&mut w, "center_of_revolution.1000", 0, date());
    w
}
fn frame() -> SeatFrame<'static> {
    SeatFrame {
        date: date(),
        humans: &["FRA"],
        events: &[],
    }
}

#[test]
fn f28_continuity_progress_at_99_resumes_once() {
    let mut w = center_world();
    let day = |n| date().checked_add_days(n).unwrap();
    for n in 0..=100 {
        w.advance_revolution_day(day(n)).unwrap()
    }
    assert_eq!(w.revolution_progress(2).points().0, 99000);
    let bytes = serde_json::to_vec(&w.capture_revolution()).unwrap();
    let mut resumed = world();
    resumed.restore_revolution(serde_json::from_slice(&bytes).unwrap());
    resumed.advance_revolution_day(day(100)).unwrap();
    assert_eq!(resumed.revolution_progress(2).points().0, 99000);
    resumed.advance_revolution_day(day(101)).unwrap();
    assert_eq!(resumed.revolution_progress(2), Progress::COMPLETE);
    let last = serde_json::to_value(resumed.capture_revolution()).unwrap();
    resumed.advance_revolution_day(day(101)).unwrap();
    assert_eq!(
        last,
        serde_json::to_value(resumed.capture_revolution()).unwrap()
    );
}
#[test]
fn f28_fog_and_f42_privacy_hide_progress_and_focused_ledger() {
    let mut w = center_world();
    w.advance_revolution_day(date().checked_add_days(1).unwrap())
        .unwrap();
    let states = [0, 2, 2, 0, 0];
    let (base, _) =
        w.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &states, frame());
    let e = base.initial.extensions().unwrap();
    assert!(e.authority.contains_key("FRA"));
    assert!(e.revolution_progress.contains_key(&2));
    assert!(!e.revolution_progress.contains_key(&3));
    assert!(!base.initial.provinces.contains_key(&3));
    assert!(base.initial.provinces[&1].revolution.unwrap().center);
    let (spectator, _) = w.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &states,
        frame(),
    );
    let e = spectator.initial.extensions().unwrap();
    assert!(
        e.authority.is_empty()
            && e.guard_capacity.is_empty()
            && e.army_training.is_empty()
            && e.revolution_progress.is_empty()
            && e.french_events.is_empty()
    );
}
#[test]
fn f41_resume_preserves_exile_and_pending_event_instance() {
    let mut w = world();
    w.disasters.active.insert(
        "FRA".into(),
        crate::ActiveDisaster {
            id: "french_revolution".into(),
            started_on: date(),
        },
    );
    let before = w.script_state().clone();
    let original = w.clone();
    w.enact_disaster_revolution("FRA", date(), 5).unwrap();
    w.fire_revolution_event("FRA", "french_revolution.3", None, date(), None, None)
        .unwrap();
    choose(&mut w, "french_revolution.3", 0, date());
    assert!(!w.script_state().scheduled_events.is_empty());
    assert_eq!(
        serde_json::json!(original.script_state()),
        serde_json::json!(before)
    );
    let envelope = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: date(),
        debug_tainted: false,
        game: SavedGame::capture(&w, &Simulation::new(date()), "FRA"),
    };
    let bytes = SaveCodec::encode_json(&envelope).unwrap();
    let game = SaveCodec::decode_json(&bytes).unwrap().game;
    let v = serde_json::to_value(game).unwrap();
    assert_eq!(
        v["revolution"],
        serde_json::to_value(w.capture_revolution()).unwrap()
    );
    assert_eq!(v["script"], serde_json::json!(w.script_state()));
}
#[test]
fn f28_france_guard_authoritative_embrace_cannot_be_replayed() {
    let mut w = world();
    for id in [1, 2, 3] {
        w.set_revolution_in_province(id, true, None);
    }
    let order = Command::EmbraceRevolution {
        country: "FRA".into(),
        expected: w.revolution_expectation("FRA", date(), false),
    };
    w.guard_rules_mut().emperor = true;
    w.execute(order.clone(), date()).unwrap();
    assert!(w.guard_country("FRA").eligible);
    assert!(w.execute(order, date()).is_err());
}
#[test]
fn f31_treaty_orders_bind_war_direction_and_commit_once() {
    let mut w = world();
    embrace(&mut w, "FRA");
    let mut w = w.with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date(),
            casus_belli: CasusBelli::Revolution(RevolutionCb::Spread),
            attackers: vec![("FRA".into(), date())],
            defenders: vec![("BBB".into(), date())],
        }],
        vec![],
    );
    let terms = PeaceTerms {
        revolution: Some(RevolutionTerm::Spread),
        ..Default::default()
    };
    let quote = w
        .quote_peace_treaty_in_war(1, "FRA", "BBB", terms, date())
        .unwrap();
    assert_eq!(quote.cost_milli, 30000);
    assert!(!quote.white_peace);
    let reverse = PeaceTerms {
        offer: true,
        ..terms
    };
    assert!(
        w.quote_peace_treaty_in_war(1, "FRA", "BBB", reverse, date())
            .is_err()
    );
    assert_eq!(
        w.quote_peace_treaty_in_war(1, "BBB", "FRA", reverse, date())
            .unwrap()
            .cost_milli,
        30000
    );
    let cmd = w
        .revolution_peace_actions(1, "FRA", "BBB", false, date())
        .remove(0);
    assert!(w.execute(cmd.clone(), date()).is_err());
    assert_eq!(w.revolution_progress(4), Progress::ZERO);
    w.war_state.active.get_mut(&1).unwrap().capital_score_milli = 100000;
    w.execute(cmd.clone(), date()).unwrap();
    assert_eq!(w.revolution_progress(4), Progress::COMPLETE);
    assert!(w.execute(cmd, date()).is_err());
}

#[test]
fn f41_resume_pending_assassination_keeps_the_chosen_branch_and_stream() {
    let mut w = world();
    w.disasters.active.insert(
        "FRA".into(),
        crate::ActiveDisaster {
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
    let when = w
        .script_state()
        .scheduled_events
        .iter()
        .find(|event| event.event_id == "french_revolution.8")
        .unwrap()
        .fire_on;
    w.settle_scripts(when, &[], None, None);
    let option = usize::from(!w.revolution_flag("FRA", "napoleon_dies"));
    assert!(
        w.script_state()
            .pending_events
            .iter()
            .any(|p| p.event_id == "french_revolution.8")
    );
    let envelope = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: date(),
        debug_tainted: false,
        game: SavedGame::capture(&w, &Simulation::new(when), "FRA"),
    };
    let bytes = SaveCodec::encode_json(&envelope).unwrap();
    let loaded = serde_json::to_value(SaveCodec::decode_json(&bytes).unwrap().game).unwrap();
    let mut resumed = w.clone();
    resumed.restore_revolution(serde_json::from_value(loaded["revolution"].clone()).unwrap());
    resumed.script_state =
        serde_json::from_value::<crate::script::ScriptState>(loaded["script"].clone())
            .unwrap()
            .into();
    choose(&mut resumed, "french_revolution.8", option, when);
    choose(&mut w, "french_revolution.8", option, when);
    assert_eq!(
        resumed.script_state().rng.count(),
        w.script_state().rng.count()
    );
    assert_eq!(
        resumed.country("FRA").unwrap().monarch,
        w.country("FRA").unwrap().monarch
    );
    assert_eq!(
        serde_json::to_value(resumed.capture_revolution()).unwrap(),
        serde_json::to_value(w.capture_revolution()).unwrap()
    );
}

#[test]
fn f20_scope_dates_do_not_restart_when_a_global_flag_is_set_twice() {
    use crate::script::{EffectStmt as E, Evaluator, ScopeContext, TriggerExpr as T};
    let mut w = world();
    let scope = ScopeContext::country("FRA");
    let next = date().checked_add_days(12).unwrap();
    let effect = E::SetGlobalFlag("started".into());
    w.script_change(&scope, &effect, date(), None).unwrap();
    w.script_change(&scope, &effect, next, None).unwrap();
    let trigger = T::HadGlobalFlag("started".into(), 12);
    assert!(!Evaluator::new(&w, date(), None).eval_bool(&scope, &trigger));
    assert!(Evaluator::new(&w, next, None).eval_bool(&scope, &trigger));
    w.script_change(&scope, &E::ClrGlobalFlag("started".into()), next, None)
        .unwrap();
    assert!(!Evaluator::new(&w, next, None).eval_bool(&scope, &trigger));
}

#[test]
fn f31_treaty_crush_distance_and_lost_war_zeal_are_strict() {
    let mut w = world();
    embrace(&mut w, "FRA");
    w.add_revolutionary_zeal("FRA", crate::revolution_types::MilliPoints(30000));
    let initial = w.revolutionary_zeal("FRA").unwrap().0;
    let positioned = |distance| {
        w.clone()
            .with_state_maintenance(
                Default::default(),
                1000,
                [(1, [0, 0]), (2, [0, 1]), (3, [0, 2]), (4, [distance, 0])].into(),
            )
            .unwrap()
    };
    let cb = CasusBelli::Revolution(RevolutionCb::Crush);
    assert!(
        !positioned(200)
            .available_casus_belli("BBB", "FRA")
            .contains(&cb)
    );
    assert!(
        positioned(199)
            .available_casus_belli("BBB", "FRA")
            .contains(&cb)
    );
    let mut w = positioned(199).with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date(),
            casus_belli: cb,
            attackers: vec![("BBB".into(), date())],
            defenders: vec![("FRA".into(), date())],
        }],
        vec![],
    );
    w.war_state.active.get_mut(&1).unwrap().capital_score_milli = 100000;
    let mut white = w.clone();
    white
        .make_peace_observed(
            Some(1),
            ("BBB", "FRA"),
            &[],
            Default::default(),
            (date(), None),
            None,
        )
        .unwrap();
    assert_eq!(white.revolutionary_zeal("FRA").unwrap().0, initial);
    let terms = PeaceTerms {
        ducats_loans: 1,
        ..Default::default()
    };
    w.make_peace_observed(Some(1), ("BBB", "FRA"), &[], terms, (date(), None), None)
        .unwrap();
    assert_eq!(w.revolutionary_zeal("FRA").unwrap().0, initial - 20000);
}
