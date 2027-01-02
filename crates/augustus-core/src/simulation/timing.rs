// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

/// Disjoint portions of a local frame. Dispatch overlaps these portions.
#[derive(Default, Clone, Copy)]
pub struct DayTiming {
    pub script: Duration,
    pub domestic: Duration,
    pub war: Duration,
    pub peace: Duration,
    pub prepare: Duration,
    pub dispatch: Duration,
}

thread_local! {
    static ACTIVE: Cell<Option<DayTiming>> = const { Cell::new(None) };
}

/// Observe the calling thread without putting clocks in the world or lockstep state.
pub fn measure_day<T>(advance: impl FnOnce() -> T) -> (T, DayTiming) {
    struct Restore(Option<DayTiming>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.set(self.0);
        }
    }
    let _restore = Restore(ACTIVE.replace(Some(DayTiming::default())));
    let (value, dispatch) = crate::compute::measure_dispatch(advance);
    let mut timing = ACTIVE.get().unwrap_or_default();
    timing.dispatch = dispatch;
    (value, timing)
}

type Field = fn(&mut DayTiming) -> &mut Duration;

pub(super) struct Stage {
    start: Instant,
    field: Field,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let elapsed = self.start.elapsed();
        if let Some(mut timing) = ACTIVE.get() {
            *(self.field)(&mut timing) += elapsed;
            ACTIVE.set(Some(timing));
        }
    }
}

pub(super) fn stage(field: Field) -> Option<Stage> {
    ACTIVE.get().map(|_| Stage {
        start: Instant::now(),
        field,
    })
}
