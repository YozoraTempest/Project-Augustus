// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::{GameDate, Money};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedTask {
    pub started_on: GameDate,
    pub completes_on: GameDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskProgress {
    pub elapsed_days: u32,
    pub total_days: u32,
    /// Fraction of the task elapsed in 0..=1000, rounded down.
    pub progress_permille: u32,
    pub remaining_days: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefundPolicy {
    /// Full refund through the threshold, then half.
    FullBeforeElseHalf { threshold_permille: u32 },
    /// Full refund through the threshold, then the specified fraction (0..=1000).
    FullBeforeElseRatio {
        threshold_permille: u32,
        late_permille: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskRefund {
    pub money: Money,
    pub points: u32,
}

impl TimedTask {
    pub fn new(started_on: GameDate, completes_on: GameDate) -> Option<Self> {
        (completes_on > started_on).then_some(Self {
            started_on,
            completes_on,
        })
    }

    /// Append a timed order after the current queue tail, or start it now.
    pub(crate) fn append(now: GameDate, tail: Option<GameDate>, days: u32) -> Option<Self> {
        let start = tail.unwrap_or(now);
        Self::new(start, start.checked_add_days(days)?)
    }

    /// Pause one simulation day without losing work or changing total duration.
    pub(crate) fn defer_one_day(&mut self) {
        if let Some(end) = self.completes_on.checked_add_days(1) {
            self.started_on = self.started_on.checked_add_days(1).unwrap();
            self.completes_on = end;
        }
    }

    pub fn is_complete(&self, date: GameDate) -> bool {
        date >= self.completes_on
    }

    pub fn progress(&self, date: GameDate) -> TaskProgress {
        let total_days = self.started_on.days_until(self.completes_on).max(0) as u32;
        let elapsed_days = (self.started_on.days_until(date).max(0) as u32).min(total_days);
        let progress_permille = if self.is_complete(date) {
            1_000
        } else if total_days == 0 {
            0
        } else {
            (u64::from(elapsed_days) * 1_000 / u64::from(total_days)) as u32
        };
        TaskProgress {
            elapsed_days,
            total_days,
            progress_permille,
            remaining_days: total_days - elapsed_days,
        }
    }

    /// Quotes a cancellation in both resources. At completion no refund is due.
    pub fn refund(
        &self,
        paid_money: Money,
        paid_points: u32,
        date: GameDate,
        policy: RefundPolicy,
    ) -> TaskRefund {
        let permille = self.refund_permille(date, policy);
        TaskRefund {
            money: money_at_ratio(paid_money, permille),
            points: points_at_ratio(paid_points, permille),
        }
    }

    pub fn refund_money(&self, paid: Money, date: GameDate, policy: RefundPolicy) -> Money {
        money_at_ratio(paid, self.refund_permille(date, policy))
    }

    pub fn refund_points(&self, paid: u32, date: GameDate, policy: RefundPolicy) -> u32 {
        points_at_ratio(paid, self.refund_permille(date, policy))
    }

    fn refund_permille(&self, date: GameDate, policy: RefundPolicy) -> u32 {
        if self.is_complete(date) {
            return 0;
        }
        let (threshold, late) = match policy {
            RefundPolicy::FullBeforeElseHalf { threshold_permille } => (threshold_permille, 500),
            RefundPolicy::FullBeforeElseRatio {
                threshold_permille,
                late_permille,
            } => (threshold_permille, late_permille),
        };
        let progress = self.progress(date);
        // Use the exact fraction: rounded progress can still be at the threshold
        // when the task is already past it.
        if u64::from(progress.elapsed_days) * 1_000
            <= u64::from(progress.total_days) * u64::from(threshold)
        {
            1_000
        } else {
            late.min(1_000)
        }
    }
}

fn money_at_ratio(paid: Money, permille: u32) -> Money {
    if permille == 1_000 {
        paid
    } else {
        (paid * Money::new(i64::from(permille), 3)).trunc_with_scale(3)
    }
}

fn points_at_ratio(paid: u32, permille: u32) -> u32 {
    (u64::from(paid) * u64::from(permille) / 1_000) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: RefundPolicy = RefundPolicy::FullBeforeElseHalf {
        threshold_permille: 100,
    };
    const RATIO: RefundPolicy = RefundPolicy::FullBeforeElseRatio {
        threshold_permille: 500,
        late_permille: 333,
    };

    fn start() -> GameDate {
        GameDate::new(1444, 11, 11).unwrap()
    }

    fn after(days: u32) -> GameDate {
        start().checked_add_days(days).unwrap()
    }

    fn task(days: u32) -> TimedTask {
        TimedTask::new(start(), after(days)).unwrap()
    }

    #[test]
    fn progress_before_start_and_at_start_is_zero() {
        let task = task(10);
        let before = GameDate::new(1444, 11, 10).unwrap();
        let expected = TaskProgress {
            elapsed_days: 0,
            total_days: 10,
            progress_permille: 0,
            remaining_days: 10,
        };
        assert_eq!(task.progress(before), expected);
        assert_eq!(task.progress(start()), expected);
        assert!(!task.is_complete(before));
        assert_eq!(task.refund_points(17, before, RATIO), 17);
    }

    #[test]
    fn progress_mid_task_truncates_fractional_permille() {
        let task = task(3);
        assert_eq!(
            task.progress(after(2)),
            TaskProgress {
                elapsed_days: 2,
                total_days: 3,
                progress_permille: 666,
                remaining_days: 1
            }
        );
        assert!(!task.is_complete(after(2)));
    }

    #[test]
    fn progress_at_completion_and_afterwards_is_fully_elapsed() {
        let task = task(10);
        let expected = TaskProgress {
            elapsed_days: 10,
            total_days: 10,
            progress_permille: 1_000,
            remaining_days: 0,
        };
        assert_eq!(task.progress(after(10)), expected);
        assert_eq!(task.progress(after(25)), expected);
        assert!(task.is_complete(after(10)));
        assert!(task.is_complete(after(25)));
    }

    #[test]
    fn constructor_requires_positive_duration() {
        assert_eq!(TimedTask::new(start(), start()), None);
        assert_eq!(TimedTask::new(after(1), start()), None);
        assert!(TimedTask::new(start(), after(1)).is_some());
    }

    #[test]
    fn half_refund_starts_after_the_threshold_and_truncates_money() {
        let task = task(10);
        let paid = Money::new(10003, 3);
        assert_eq!(task.refund_money(paid, after(1), HALF), paid);
        assert_eq!(task.refund_money(paid, after(2), HALF), Money::new(5001, 3));
        assert_eq!(
            task.refund_money(Money::new(100031, 4), start(), HALF),
            Money::new(100031, 4)
        );
    }

    #[test]
    fn refund_threshold_uses_the_exact_fraction_even_when_progress_rounds_to_it() {
        let task = task(1_001);
        assert_eq!(task.progress(after(101)).progress_permille, 100);
        assert_eq!(task.refund_points(9, after(100), HALF), 9);
        assert_eq!(task.refund_points(9, after(101), HALF), 4);
    }

    #[test]
    fn custom_ratio_truncates_both_resources_after_the_boundary() {
        let task = task(4);
        let paid = Money::new(7125, 3);
        assert_eq!(task.refund_points(10, after(2), RATIO), 10);
        let partial = task.refund(paid, 10, after(3), RATIO);
        assert_eq!(
            partial,
            TaskRefund {
                money: Money::new(2372, 3),
                points: 3
            }
        );
        assert_eq!(task.refund_money(paid, after(3), RATIO), partial.money);
        assert_eq!(task.refund_points(10, after(3), RATIO), partial.points);
    }

    #[test]
    fn completed_task_returns_no_refund_even_with_a_full_refund_policy() {
        let task = task(2);
        let policy = RefundPolicy::FullBeforeElseHalf {
            threshold_permille: 1_000,
        };
        for days in [2, 3] {
            assert_eq!(
                task.refund(Money::ONE, 20, after(days), policy),
                TaskRefund {
                    money: Money::ZERO,
                    points: 0
                }
            );
        }
    }

    #[test]
    fn task_dates_round_trip_through_serde() {
        let task = task(30);
        let serialized = serde_json::to_string(&task).unwrap();
        assert_eq!(
            serde_json::from_str::<TimedTask>(&serialized).unwrap(),
            task
        );
    }
}
