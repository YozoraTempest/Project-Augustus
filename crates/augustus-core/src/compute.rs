// SPDX-License-Identifier: GPL-3.0-only

//! 地图和模拟共用的常驻 CPU 计算池。计算不提交世界变化。

use std::{ops::Range, sync::OnceLock, thread};

use rayon::{ThreadPool, ThreadPoolBuilder, prelude::*};

pub(crate) mod adaptive;

static POOL: OnceLock<ThreadPool> = OnceLock::new();
static WORKERS: OnceLock<usize> = OnceLock::new();

#[derive(Clone, Copy)]
pub enum BatchSize {
    Ordinary,
    Heavy,
}

fn available_workers() -> usize {
    *WORKERS.get_or_init(|| {
        let logical = thread::available_parallelism().map_or(1, usize::from);
        logical
            .saturating_sub((logical / 6).clamp(1, 4))
            .clamp(1, 20)
    })
}

fn worker_limit(size: BatchSize) -> usize {
    match size {
        BatchSize::Ordinary => 16,
        BatchSize::Heavy => 20,
    }
}

fn shared_pool() -> &'static ThreadPool {
    POOL.get_or_init(|| {
        ThreadPoolBuilder::new()
            .num_threads(available_workers())
            .thread_name(|index| format!("augustus-compute-{index}"))
            .build()
            .expect("create shared CPU pool")
    })
}

/// 用同一只读输入计算一批结果，返回顺序与 `items` 相同。
/// 任务数少于 `parallel_at` 或只有一个计算线程时，在调用线程执行。
/// 每批普通任务最多占用 16 个工作线程，重任务最多占用 20 个。
pub fn map_batch<T: Sync, U: Send>(
    items: &[T],
    parallel_at: usize,
    size: BatchSize,
    calculate: impl Fn(&T) -> U + Send + Sync,
) -> Vec<U> {
    let workers = available_workers().min(worker_limit(size)).min(items.len());
    if workers < 2 || items.len() < parallel_at {
        return items.iter().map(calculate).collect();
    }
    #[cfg(test)]
    if FORCE_SERIAL.get() {
        return items.iter().map(calculate).collect();
    }
    // 每段内部串行；段数限定实际并发，池大小不随批次变化。
    shared_pool().install(|| {
        (0..workers)
            .into_par_iter()
            .flat_map_iter(|lane| {
                let start = lane * items.len() / workers;
                let end = (lane + 1) * items.len() / workers;
                items[start..end].iter().map(&calculate)
            })
            .collect()
    })
}

/// 对每个输入单独计算结果，输入槽与返回槽一一对应；少于 `parallel_at` 项时就地执行。
/// `cost` 只估算工作量，用于平衡连续粗块；`calculate` 读取同一阶段的输入，不提交状态。
pub fn per_owner<T: Sync, U: Send>(
    items: &[T],
    parallel_at: usize,
    size: BatchSize,
    cost: impl Fn(&T) -> usize,
    calculate: impl Fn(&T) -> U + Send + Sync,
) -> Vec<U> {
    if items.len() < parallel_at {
        return items.iter().map(calculate).collect();
    }
    #[cfg(test)]
    if FORCE_SERIAL.get() {
        return items.iter().map(calculate).collect();
    }
    #[cfg(test)]
    if let Some(output) = testing::run_batch(items, size, &cost, &calculate) {
        return output;
    }
    let workers = available_workers().min(worker_limit(size)).min(items.len());
    if workers < 2 {
        return items.iter().map(calculate).collect();
    }
    fixed_blocks(
        shared_pool(),
        items,
        cost_blocks(items, workers, &cost),
        &calculate,
    )
}

fn fixed_blocks<T: Sync, U: Send>(
    pool: &ThreadPool,
    items: &[T],
    blocks: Vec<Range<usize>>,
    calculate: &(impl Fn(&T) -> U + Send + Sync),
) -> Vec<U> {
    pool.install(|| {
        blocks
            .into_par_iter()
            .flat_map_iter(|block| items[block].iter().map(calculate))
            .collect()
    })
}

/// 从同一份输入为每项生成提案，再按输入顺序一次性交给 `resolve` 裁决并返回裁决结果。
/// 裁决在调用线程运行；传入权威业务顺序，或在裁决中按目标和优先级重新排序。
pub fn propose_then_resolve<T: Sync, P: Send, U>(
    items: &[T],
    parallel_at: usize,
    size: BatchSize,
    cost: impl Fn(&T) -> usize,
    propose: impl Fn(&T) -> P + Send + Sync,
    resolve: impl FnOnce(Vec<P>) -> U,
) -> U {
    resolve(per_owner(items, parallel_at, size, cost, propose))
}

/// 在调用线程按 `items` 的迭代顺序提交；每次提交可以读取上一项修改后的状态。
pub fn ordered<T>(items: impl IntoIterator<Item = T>, apply: impl FnMut(T)) {
    items.into_iter().for_each(apply);
}

fn cost_blocks<T>(items: &[T], count: usize, cost: &impl Fn(&T) -> usize) -> Vec<Range<usize>> {
    if count == items.len() {
        return (0..count).map(|index| index..index + 1).collect();
    }
    blocks_from_prefix(&cost_prefix(items, cost), count)
}

fn cost_prefix<T>(items: &[T], cost: &impl Fn(&T) -> usize) -> Vec<u128> {
    let mut prefix = Vec::with_capacity(items.len() + 1);
    prefix.push(0_u128);
    for item in items {
        prefix.push(prefix.last().unwrap() + cost(item).max(1) as u128);
    }
    prefix
}

fn blocks_from_prefix(prefix: &[u128], count: usize) -> Vec<Range<usize>> {
    let len = prefix.len() - 1;
    let total = prefix[len];
    let mut start = 0;
    let mut blocks = Vec::with_capacity(count);
    for lane in 1..count {
        let target = total * lane as u128 / count as u128;
        let right = prefix.partition_point(|&sum| sum < target);
        let left = right - 1;
        let end = if target - prefix[left] <= prefix[right] - target {
            left
        } else {
            right
        };
        let end = end.clamp(start + 1, len - (count - lane));
        blocks.push(start..end);
        start = end;
    }
    blocks.push(start..len);
    blocks
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
thread_local! {
    static FORCE_SERIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn with_serial<U>(run: impl FnOnce() -> U) -> U {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            FORCE_SERIAL.set(self.0);
        }
    }
    let _restore = Restore(FORCE_SERIAL.replace(true));
    run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_returns_results_in_input_order() {
        let items: Vec<_> = (0..100).rev().collect();
        let expected: Vec<_> = items.iter().map(|n| n * 2).collect();
        let caller = thread::current().id();
        let actual = map_batch(&items, 2, BatchSize::Ordinary, |n| {
            if available_workers() > 1 {
                assert_ne!(thread::current().id(), caller);
            }
            n * 2
        });
        assert_eq!(actual, expected);
    }

    #[test]
    fn weighted_blocks_keep_order_and_balance_contiguous_costs() {
        let weights = [1, 1, 1, 1, 10, 10, 10, 10];
        assert_eq!(cost_blocks(&weights, 4, &|&n| n), [0..5, 5..6, 6..7, 7..8]);
    }

    #[test]
    fn proposal_arrival_order_cannot_change_a_shared_resource_winner() {
        use testing::{Mode, with_plan};

        let items = [0, 1, 2, 3, 4, 5, 6, 7];
        for (workers, mode) in [
            (1, Mode::Fixed),
            (2, Mode::Fixed),
            (4, Mode::Candidate),
            (4, Mode::Reversed),
        ] {
            let result = with_plan(workers, mode, || {
                let proposals = propose_then_resolve(
                    &items,
                    0,
                    BatchSize::Ordinary,
                    |&index| index as usize + 1,
                    |&index| (index, 3 - index % 3),
                    |proposals| proposals,
                );
                let mut remaining = 5;
                let mut accepted = Vec::new();
                ordered(proposals, |(index, amount)| {
                    if amount <= remaining {
                        remaining -= amount;
                        accepted.push(index);
                    }
                });
                (remaining, accepted)
            });
            assert_eq!(result, (0, vec![0, 1]));
        }
    }
}
