// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::session::runtime::State;
use augustus_core::{GameSpeed, SavedGame, Simulation};
use augustus_eu4::world::OpeningWorld;

#[test]
fn performance_metrics_roll_over_without_losing_pauses_or_counting_dispatch_twice() {
    let mut window = Window::default();
    let mut date = GameDate::new(1444, 12, 30).unwrap();
    let mut now = Instant::now();
    let tick = Duration::from_millis(1);
    for i in 0..=365 {
        if i == 2 {
            window.publish(date, date, true, now, None);
            now += tick * 100;
            window.publish(date, date, false, now, None);
        }
        let next = date.checked_add_days(1).unwrap();
        let timing = DayTiming {
            script: tick,
            dispatch: tick,
            ..Default::default()
        };
        let sealed = now + tick * 2;
        window.publish(
            date,
            next,
            false,
            sealed + tick,
            Some((now, sealed, timing)),
        );
        date = next;
        now = sealed + tick;
        if i == 1 {
            assert_eq!(window.summary(false)["full_year"], false);
        }
    }
    let view = window.summary(true);
    assert_eq!(view["full_year"], true);
    assert_eq!(view["regular"]["days"], 353);
    assert_eq!(view["month_start"]["days"], 11);
    assert_eq!(view["new_year"]["days"], 1);
    assert_eq!(view["elapsed_ms"], 1195.0);
    assert_eq!(view["simulation_ms"], 1095.0);
    assert_eq!(view["slowest_date"], "1445.12.31");
    assert_eq!(view["paused_ms"], 100.0);
    assert_eq!(view["all"]["dispatch_ms"], 365.0);
    let samples = view["samples"].as_array().unwrap();
    assert_eq!(samples.len(), 365);
    assert_eq!(samples[0]["date"], "1445.1.1");
    assert_eq!(samples[364]["date"], "1445.12.31");
    window.publish(date, date.checked_add_days(1).unwrap(), true, now, None);
    assert_eq!(window.summary(true)["days"], 0);
}

#[test]
fn performance_metrics_keep_every_sealed_day_across_mailbox_merges() {
    let world = OpeningWorld::load(std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    )))
    .unwrap();
    let mut simulation = Simulation::new(world.start_date());
    simulation.set_speed(GameSpeed::Five);
    simulation.set_paused(false);
    let start = || {
        Runtime::start(
            State::new(
                world.clone(),
                simulation.clone(),
                Some("FRA".into()),
                Some(Default::default()),
                false,
                true,
            )
            .unwrap(),
        )
        .unwrap()
    };
    let play = |runtime: &Runtime| {
        for _ in 0..3 {
            runtime.notify(|state| {
                assert_eq!(state.advance(Duration::ZERO).unwrap(), 1);
            });
        }
        runtime
            .call(false, |state| {
                let game = SavedGame::capture(state.world.state(), &state.simulation, "FRA");
                (state.tainted, serde_json::to_vec(&game).unwrap())
            })
            .unwrap()
            .0
    };
    let mut runtime = start();
    assert!(runtime.metrics_snapshot(false).is_none());
    assert!(runtime.enable_metrics(true));
    let (tainted, game) = play(&runtime);
    assert!(!tainted);
    let (_, unmeasured) = play(&start());
    assert!(game == unmeasured, "measurement changed the saved game");
    let view = runtime.metrics_snapshot(false).unwrap();
    assert_eq!(view["days"], 3);
    assert!(view.get("samples").is_none());
    let export = runtime.metrics_snapshot(true).unwrap();
    assert_eq!(export["samples"].as_array().unwrap().len(), 3);
    assert_eq!(export["all"], view["all"]);
    assert!(runtime.enable_metrics(false));
    assert!(runtime.metrics_snapshot(true).is_none());
    assert!(runtime.enable_metrics(true));
    assert_eq!(runtime.metrics_snapshot(true).unwrap()["days"], 0);
}

#[test]
fn performance_metrics_distinguish_tail_latency_and_slowest_publication() {
    let mut window = Window::default();
    let mut date = GameDate::new(1444, 11, 1).unwrap();
    let mut now = Instant::now();
    for latency in 1..=20 {
        let next = date.checked_add_days(1).unwrap();
        let end = now + Duration::from_millis(latency);
        window.publish(
            date,
            next,
            false,
            end,
            Some((now, now, DayTiming::default())),
        );
        now = end;
        date = next;
    }
    let view = window.summary(false);
    assert_eq!(view["regular"]["median_ms"], 10.5);
    assert_eq!(view["regular"]["p95_ms"], 19.);
    assert_eq!(view["slowest_date"], "1444.11.21");
    assert_eq!(view["slowest_stages_ms"]["publish"], 20.);
    assert_eq!(view["new_year"]["max_ms"], 0.);
    assert_eq!(view["new_year"]["slowest_date"], "");
}
