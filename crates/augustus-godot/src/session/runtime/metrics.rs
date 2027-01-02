// SPDX-License-Identifier: GPL-3.0-only

use super::Runtime;
use augustus_core::{
    GameDate,
    timing::{DayTiming, measure_day},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const YEAR: usize = 365;

#[derive(Clone)]
struct Day {
    date: GameDate,
    start: Instant,
    end: Instant,
    pauses: Duration,
    stages: [Duration; 7],
    dispatch: Duration,
}

#[derive(Clone, Default)]
struct Window {
    days: VecDeque<Day>,
    paused_since: Option<Instant>,
    pauses: Duration,
}

#[derive(Clone, Default)]
pub(super) struct Shared(Arc<Mutex<Window>>);

pub(super) struct Recorder {
    shared: Shared,
    frame: Option<(Instant, Instant, DayTiming)>,
}

impl Runtime {
    pub(in crate::session) fn enable_metrics(&mut self, enabled: bool) -> bool {
        if enabled == self.metrics.is_some() {
            return !self.stop.load(std::sync::atomic::Ordering::Acquire);
        }
        let shared = enabled.then(|| {
            Shared(Arc::new(Mutex::new(Window {
                days: VecDeque::with_capacity(YEAR),
                ..Window::default()
            })))
        });
        let recorder = shared.clone().map(|shared| Recorder {
            shared,
            frame: None,
        });
        if !self.send(
            false,
            Box::new(move |state| {
                state.metrics = recorder;
                Box::new(|_| {})
            }),
        ) {
            return false;
        }
        self.metrics = shared;
        true
    }

    pub(in crate::session) fn metrics_snapshot(&self, samples: bool) -> Option<Value> {
        let snapshot = self.metrics.as_ref()?.0.lock().ok()?.clone();
        Some(snapshot.summary(samples))
    }
}

impl Recorder {
    pub(super) fn seal<T>(&mut self, work: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let (result, timing) = measure_day(work);
        self.frame = Some((start, Instant::now(), timing));
        result
    }

    // Count each publication independently of when the UI drains the mailbox.
    pub(super) fn published(&mut self, before: GameDate, date: GameDate, paused: bool) {
        let now = Instant::now();
        let Ok(mut window) = self.shared.0.lock() else {
            return;
        };
        window.publish(before, date, paused, now, self.frame.take());
    }
}

impl Window {
    fn publish(
        &mut self,
        before: GameDate,
        date: GameDate,
        paused: bool,
        now: Instant,
        frame: Option<(Instant, Instant, DayTiming)>,
    ) {
        match (self.paused_since, paused) {
            (None, true) => self.paused_since = Some(now),
            (Some(start), false) => {
                self.pauses += now - start;
                self.paused_since = None;
            }
            _ => {}
        }
        if before == date {
            return;
        }
        let Some((start, sealed, t)) = frame.filter(|_| before.checked_add_days(1) == Some(date))
        else {
            self.days.clear();
            return;
        };
        if self.days.back().is_some_and(|d| d.date != before) {
            self.days.clear();
        }
        let other =
            (sealed - start).saturating_sub(t.script + t.domestic + t.war + t.peace + t.prepare);
        if self.days.len() == YEAR {
            self.days.pop_front();
        }
        self.days.push_back(Day {
            date,
            start,
            end: now,
            pauses: self.pauses,
            stages: [
                t.script,
                t.domestic,
                t.war,
                t.peace,
                t.prepare,
                other,
                now - sealed,
            ],
            dispatch: t.dispatch,
        });
    }

    fn summary(&self, samples: bool) -> Value {
        let first = self.days.front();
        let last = self.days.back();
        let (elapsed, pauses) = first.zip(last).map_or(Default::default(), |(a, b)| {
            (b.end - a.start, b.pauses - a.pauses)
        });
        let all = group(self.days.iter());
        let slow = self.days.iter().max_by_key(|d| d.end - d.start);
        let mut result = json!({
            "enabled":true,"paused":self.paused_since.is_some(),
            "days":self.days.len(),"full_year":self.days.len()==YEAR,
            "start_date":date_text(first),"end_date":date_text(last),
            "elapsed_ms":ms(elapsed),"paused_ms":ms(pauses),"simulation_ms":all["total_ms"],
            "slowest_date":date_text(slow),
            "slowest_stages_ms":stages(slow.map_or(Default::default(),|d|d.stages)),
            "slowest_dispatch_ms":ms(slow.map_or(Default::default(),|d|d.dispatch)),
            "regular":group(self.days.iter().filter(|d|d.date.day()!=1)),
            "month_start":group(self.days.iter().filter(|d|d.date.day()==1 && d.date.month()!=1)),
            "new_year":group(self.days.iter().filter(|d|d.date.day()==1 && d.date.month()==1)),
            "all":all,
        });
        if samples {
            result["samples"] = Value::Array(
                self.days
                    .iter()
                    .map(|d| {
                        json!({
                            "date":d.date.to_string(),"total_ms":ms(d.end-d.start),
                            "stages_ms":stages(d.stages),"dispatch_ms":ms(d.dispatch)
                        })
                    })
                    .collect(),
            );
        }
        result
    }
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}
fn date_text(day: Option<&Day>) -> String {
    day.map(|d| d.date.to_string()).unwrap_or_default()
}
fn stages(times: [Duration; 7]) -> Value {
    let [script, domestic, war, peace, prepare, other, publish] = times.map(ms);
    json!({"script":script,"domestic":domestic,"war":war,"peace":peace,"prepare":prepare,"other":other,"publish":publish})
}

fn group<'a>(days: impl Iterator<Item = &'a Day>) -> Value {
    let mut times = Vec::new();
    let mut totals = [Duration::ZERO; 7];
    let mut dispatch = Duration::ZERO;
    let mut slow = None;
    let mut max = Duration::ZERO;
    for day in days {
        let time = day.end - day.start;
        if time >= max {
            slow = Some(day);
            max = time;
        }
        times.push(time);
        dispatch += day.dispatch;
        for (sum, value) in totals.iter_mut().zip(day.stages) {
            *sum += value;
        }
    }
    times.sort_unstable();
    let n = times.len();
    let (median, p95) = if n == 0 {
        (0., 0.)
    } else {
        (
            (ms(times[(n - 1) / 2]) + ms(times[n / 2])) / 2.,
            ms(times[(95 * n).div_ceil(100) - 1]),
        )
    };
    json!({"days":n,"total_ms":ms(times.iter().sum()),"median_ms":median,"p95_ms":p95,
        "max_ms":ms(max),"slowest_date":date_text(slow),"stages_ms":stages(totals),"dispatch_ms":ms(dispatch)})
}

#[cfg(test)]
#[path = "../../../tests/unit/session/runtime/metrics.rs"]
mod tests;
