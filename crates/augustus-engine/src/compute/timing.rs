// SPDX-License-Identifier: GPL-3.0-only

use rayon::ThreadPool;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

thread_local! {
    static DISPATCH: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// Measure synchronous pool calls on this caller only. Includes dispatch and
/// completion, not just blocking. Inline batches never enter this window.
pub fn measure_dispatch<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    struct Restore(Option<Duration>);
    impl Drop for Restore {
        fn drop(&mut self) {
            DISPATCH.set(self.0);
        }
    }
    let _restore = Restore(DISPATCH.replace(Some(Duration::ZERO)));
    let result = work();
    (result, DISPATCH.get().unwrap_or_default())
}

pub(super) fn install<T: Send>(pool: &ThreadPool, work: impl FnOnce() -> T + Send) -> T {
    let Some(total) = DISPATCH.get() else {
        return pool.install(work);
    };
    let start = Instant::now();
    let result = pool.install(work);
    DISPATCH.set(Some(total + start.elapsed()));
    result
}
