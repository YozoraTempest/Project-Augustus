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
