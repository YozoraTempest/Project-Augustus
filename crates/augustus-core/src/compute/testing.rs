// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cell::RefCell,
    cmp::Reverse,
    hint::black_box,
    time::{Duration, Instant},
};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Serial,
    Legacy,
    Fixed,
    Candidate,
    Reversed,
}

struct Plan {
    pool: Option<ThreadPool>,
    workers: usize,
    mode: Mode,
    timing: bool,
}

#[derive(Default)]
struct BatchTiming {
    blocks: usize,
    last_block: Duration,
    tail: Duration,
    idle_at_tail: usize,
}

thread_local! {
    static PLAN: RefCell<Option<Plan>> = const { RefCell::new(None) };
    static TIMING: RefCell<BatchTiming> = RefCell::new(BatchTiming::default());
}

pub(super) fn configured() -> bool {
    PLAN.with_borrow(Option::is_some)
}

pub(crate) fn with_plan<T>(workers: usize, mode: Mode, run: impl FnOnce() -> T) -> T {
    planned(workers, mode, false, run)
}

fn planned<T>(workers: usize, mode: Mode, timing: bool, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<Plan>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PLAN.replace(self.0.take());
        }
    }
    // Keep the pool at the requested size even when the test deliberately publishes extra blocks.
    let pool = (workers > 1 && mode != Mode::Serial).then(|| {
        ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .expect("create test CPU pool")
    });
    let _restore = Restore(PLAN.replace(Some(Plan {
        pool,
        workers,
        mode,
        timing,
    })));
    run()
}

pub(super) fn run_batch<T: Sync, U: Send>(
    items: &[T],
    size: BatchSize,
    cost: &impl Fn(&T) -> usize,
    calculate: &(impl Fn(&T) -> U + Send + Sync),
) -> Option<Vec<U>> {
    PLAN.with_borrow(|plan| {
        let plan = plan.as_ref()?;
        let workers = plan.workers.min(worker_limit(size)).min(items.len());
        if workers < 2 || plan.mode == Mode::Serial {
            TIMING.replace(BatchTiming {
                blocks: 1,
                ..Default::default()
            });
            return Some(items.iter().map(calculate).collect());
        }
        let mut blocks = match plan.mode {
            Mode::Legacy => (0..workers)
                .map(|lane| lane * items.len() / workers..(lane + 1) * items.len() / workers)
                .collect(),
            Mode::Candidate => cost_blocks(items, (workers * 3).min(items.len()), cost),
            _ => cost_blocks(items, workers, cost),
        };
        let pool = plan.pool.as_ref().unwrap();
        if plan.mode == Mode::Candidate {
            blocks.sort_by_cached_key(|block| {
                Reverse(
                    items[block.clone()]
                        .iter()
                        .map(cost)
                        .map(|n| n.max(1) as u128)
                        .sum::<u128>(),
                )
            });
        }
        if plan.mode == Mode::Reversed {
            return Some(pool.install(|| {
                // Deliberately execute blocks in reverse, rather than trusting OS scheduling
                // to produce an out-of-order run during a deterministic test.
                blocks
                    .into_iter()
                    .rev()
                    .map(|block| items[block].iter().map(calculate).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .flatten()
                    .collect()
            }));
        }

        let mut groups: Vec<_> = pool.install(|| {
            blocks
                .into_par_iter()
                .map(|block| {
                    let start = plan.timing.then(Instant::now);
                    let index = block.start;
                    let output: Vec<_> = items[block].iter().map(calculate).collect();
                    (index, output, start.map(|start| (start, Instant::now())))
                })
                .collect()
        });
        if plan.timing {
            let mut times: Vec<_> = groups.iter().filter_map(|(_, _, time)| *time).collect();
            times.sort_unstable_by_key(|&(_, end)| end);
            let (last_start, last_end) = times[times.len() - 1];
            let next_end = times[times.len() - 2].1;
            let tail = last_end - next_end;
            TIMING.replace(BatchTiming {
                blocks: times.len(),
                last_block: times.iter().map(|&(start, end)| end - start).max().unwrap(),
                tail,
                idle_at_tail: if last_start <= next_end {
                    workers - 1
                } else {
                    workers
                },
            });
        }
        if plan.mode == Mode::Candidate {
            groups.sort_unstable_by_key(|group| group.0);
        }
        Some(
            groups
                .into_iter()
                .flat_map(|(_, output, _)| output)
                .collect(),
        )
    })
}

pub(crate) fn benchmark<T>(label: &str, size: BatchSize, run: impl Fn() -> T) {
    let workers = available_workers().min(worker_limit(size));
    for round in 0..3 {
        let mut modes = [Mode::Serial, Mode::Legacy, Mode::Fixed, Mode::Candidate];
        modes.rotate_left(round);
        for mode in modes {
            planned(workers, mode, true, || {
                for _ in 0..4 {
                    black_box(run());
                }
                let mut elapsed = Vec::new();
                let mut block = Vec::new();
                let mut tail = Vec::new();
                let mut idle = Vec::new();
                let mut blocks = 0;
                for _ in 0..60 {
                    let started = Instant::now();
                    let result = black_box(run());
                    elapsed.push(started.elapsed().as_secs_f64() * 1_000.0);
                    drop(result);
                    let timing = TIMING.take();
                    blocks = timing.blocks;
                    block.push(timing.last_block.as_secs_f64() * 1_000.0);
                    tail.push(timing.tail.as_secs_f64() * 1_000.0);
                    idle.push(timing.idle_at_tail as f64);
                }
                for series in [&mut elapsed, &mut block, &mut tail, &mut idle] {
                    series.sort_unstable_by(f64::total_cmp);
                }
                eprintln!(
                    "{label} round={} mode={mode:?} workers={} blocks={blocks} samples=60 ms p50/p95/p99={:.3}/{:.3}/{:.3} longest_p95={:.3} tail_p95={:.3} idle_tail_p50={}",
                    round + 1,
                    if mode == Mode::Serial { 1 } else { workers },
                    elapsed[29],
                    elapsed[56],
                    elapsed[59],
                    block[56],
                    tail[56],
                    idle[29],
                );
            });
        }
    }
}
