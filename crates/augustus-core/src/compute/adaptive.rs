// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cmp::Reverse,
    collections::BTreeMap,
    time::{Duration, Instant},
};

use super::*;

/// 一种批次在调用线程上维护的本机校准；数据不进入存档、回放或规则计算。
#[derive(Default)]
pub(crate) struct Calibration(BTreeMap<(usize, u32, u32), Trial>);

#[derive(Default)]
struct Trial {
    cooldown: u8,
    fixed_samples: u8,
    fixed_sum: f64,
    fixed_tail_sum: f64,
    wins: u8,
    lease: u8,
}

#[derive(PartialEq, Eq, Debug)]
enum Sample {
    None,
    Fixed,
    Candidate,
    Leased,
}

impl Trial {
    fn next(&mut self) -> Sample {
        if self.cooldown > 0 {
            self.cooldown -= 1;
            Sample::None
        } else if self.lease > 0 {
            self.lease -= 1;
            if self.lease == 0 {
                *self = Self::default();
            }
            Sample::Leased
        } else if self.fixed_samples < 3 {
            Sample::Fixed
        } else {
            Sample::Candidate
        }
    }

    fn observe(&mut self, sample: Sample, cost: u128, elapsed: Duration, tail: Duration) {
        let normalized = elapsed.as_secs_f64() / cost as f64;
        let normalized_tail = tail.as_secs_f64() / cost as f64;
        match sample {
            Sample::Fixed if tail >= Duration::from_micros(100).max(elapsed / 8) => {
                self.fixed_samples += 1;
                self.fixed_sum += normalized;
                self.fixed_tail_sum += normalized_tail;
            }
            Sample::Candidate
                if normalized < self.fixed_sum / f64::from(self.fixed_samples) * 0.85
                    && normalized_tail < self.fixed_tail_sum / f64::from(self.fixed_samples) =>
            {
                self.wins += 1;
                if self.wins == 3 {
                    self.lease = 12;
                }
            }
            Sample::Fixed | Sample::Candidate => {
                *self = Self {
                    cooldown: 16,
                    ..Self::default()
                };
            }
            Sample::None | Sample::Leased => {}
        }
    }
}

/// 对已经证明可独立计算的昂贵批次标定分包；结果始终按 `items` 的槽位返回。
/// 只有固定块预计不均且实测拖尾时才试跑，每轮最多发布每可用槽 3 个连续块。
pub(crate) fn calibrated_per_owner<T: Sync, U: Send>(
    calibration: &mut Calibration,
    items: &[T],
    parallel_at: usize,
    size: BatchSize,
    cost: impl Fn(&T) -> usize,
    calculate: impl Fn(&T) -> U + Send + Sync,
) -> Vec<U> {
    #[cfg(test)]
    if FORCE_SERIAL.get() || testing::configured() {
        return per_owner(items, parallel_at, size, cost, calculate);
    }
    let workers = available_workers().min(worker_limit(size)).min(items.len());
    if items.len() < parallel_at || workers < 2 || items.len() <= workers {
        return per_owner(items, parallel_at, size, cost, calculate);
    }
    calibrated_blocks(shared_pool(), workers, calibration, items, cost, calculate)
}

fn calibrated_blocks<T: Sync, U: Send>(
    pool: &ThreadPool,
    workers: usize,
    calibration: &mut Calibration,
    items: &[T],
    cost: impl Fn(&T) -> usize,
    calculate: impl Fn(&T) -> U + Send + Sync,
) -> Vec<U> {
    let prefix = cost_prefix(items, &cost);
    let mass = |block: &Range<usize>| prefix[block.end] - prefix[block.start];
    let fixed = blocks_from_prefix(&prefix, workers);
    let largest = fixed.iter().map(mass).max().unwrap();
    let ideal = prefix[items.len()].div_ceil(workers as u128).max(
        prefix
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .max()
            .unwrap(),
    );
    if largest * 4 < ideal * 5 {
        return fixed_blocks(pool, items, fixed, &calculate);
    }
    let class = (workers, items.len().ilog2(), ideal.ilog2());
    let trial = calibration.0.entry(class).or_default();
    let sample = trial.next();
    if sample == Sample::None {
        return fixed_blocks(pool, items, fixed, &calculate);
    }
    let started = (sample != Sample::Leased).then(Instant::now);
    let reorders = matches!(sample, Sample::Candidate | Sample::Leased);
    let blocks = if reorders {
        let mut blocks = blocks_from_prefix(&prefix, (3 * workers).min(items.len()));
        blocks.sort_by_cached_key(|block| Reverse(mass(block)));
        blocks
    } else {
        fixed
    };
    let mut groups: Vec<_> = pool.install(|| {
        blocks
            .into_par_iter()
            .map(|block| {
                let start = block.start;
                let output = items[block].iter().map(&calculate).collect::<Vec<_>>();
                let finished = started.map(|_| Instant::now());
                (start, output, finished)
            })
            .collect()
    });
    if reorders {
        groups.sort_unstable_by_key(|group| group.0);
    }
    let tail = started.map(|_| {
        let mut finished: Vec<_> = groups.iter().filter_map(|group| group.2).collect();
        finished.sort_unstable();
        finished[finished.len() - 1] - finished[finished.len() - 2]
    });
    let result = groups.into_iter().flat_map(|group| group.1).collect();
    if let Some((started, tail)) = started.zip(tail) {
        trial.observe(sample, ideal, started.elapsed(), tail);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_and_repeated_net_gains_grant_a_finite_lease() {
        let mut trial = Trial::default();
        let ms = Duration::from_millis;
        for _ in 0..3 {
            assert_eq!(trial.next(), Sample::Fixed);
            trial.observe(Sample::Fixed, 100, ms(2), ms(1));
        }
        for _ in 0..3 {
            assert_eq!(trial.next(), Sample::Candidate);
            trial.observe(Sample::Candidate, 100, ms(1), Duration::ZERO);
        }
        for _ in 0..12 {
            assert_eq!(trial.next(), Sample::Leased);
        }
        assert_eq!(trial.next(), Sample::Fixed);
        trial.observe(Sample::Fixed, 100, ms(2), Duration::ZERO);
        for _ in 0..16 {
            assert_eq!(trial.next(), Sample::None);
        }
        assert_eq!(trial.next(), Sample::Fixed);
    }

    #[test]
    fn faster_candidate_with_the_same_tail_cools_down() {
        let mut trial = Trial::default();
        let ms = Duration::from_millis;
        for _ in 0..3 {
            let sample = trial.next();
            trial.observe(sample, 100, ms(4), ms(1));
        }
        let candidate = trial.next();
        assert_eq!(candidate, Sample::Candidate);
        trial.observe(candidate, 100, ms(3), ms(1));
        assert_eq!(trial.next(), Sample::None);
    }

    #[test]
    fn reordering_keeps_input_slots_and_calibration_isolated_by_class() {
        let pool = ThreadPoolBuilder::new().num_threads(2).build().unwrap();
        let mut calibration = Calibration::default();
        let items = [0_usize, 1, 2];
        let weights = [5_usize, 15, 5];
        let class = (2, 1, 3);
        calibration.0.entry(class).or_default().lease = 2;
        let calculate = |&n: &usize| n * 10;
        let expected = items.map(|n| n * 10);
        assert_eq!(
            calibrated_blocks(&pool, 2, &mut calibration, &items, |_| 1, calculate),
            expected
        );
        assert_eq!(calibration.0.len(), 1);
        assert_eq!(calibration.0[&class].lease, 2);
        assert_eq!(
            calibrated_blocks(
                &pool,
                2,
                &mut calibration,
                &items,
                |&n| weights[n] * 2,
                calculate
            ),
            expected
        );
        assert_eq!(calibration.0.len(), 2);
        assert_eq!(calibration.0[&class].lease, 2);
        assert_eq!(
            calibrated_blocks(
                &pool,
                2,
                &mut calibration,
                &items,
                |&n| weights[n],
                calculate
            ),
            expected
        );
        assert_eq!(calibration.0[&class].lease, 1);
        assert_eq!(
            calibrated_per_owner(
                &mut calibration,
                &items,
                4,
                BatchSize::Heavy,
                |_| panic!("serial batch does not need cost estimates"),
                calculate,
            ),
            expected
        );
        assert_eq!(calibration.0[&class].lease, 1);
    }
}
