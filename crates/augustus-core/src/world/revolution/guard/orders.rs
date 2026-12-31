// SPDX-License-Identifier: GPL-3.0-only

use super::{RegimentClass, quota::Quota};
use crate::{GameDate, Money, RecruitmentRefund, UnitKind, revolution_types::CountryInstance};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resources {
    pub gold: Money,
    pub manpower: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Reservation {
    pub id: u32,
    pub kind: UnitKind,
    pub paid: Resources,
    pub start: GameDate,
    pub due: GameDate,
}

impl Reservation {
    fn refund(self, date: GameDate, full_until: Money) -> RecruitmentRefund {
        let elapsed = Money::from(self.start.days_until(date));
        let duration = Money::from(self.start.days_until(self.due));
        let cost = if date >= self.start && elapsed > duration * full_until {
            (self.paid.gold / Money::TWO).trunc_with_scale(3)
        } else {
            self.paid.gold
        };
        RecruitmentRefund {
            cost,
            manpower: self.paid.manpower,
            sailors: 0,
        }
    }
}

/// 批次末的有效资格。份额降至零仍可保留资格和旧单。
#[derive(Clone, Copy)]
pub enum Access<'a> {
    Eligible { cap: u64, allowed: &'a [UnitKind] },
    Lost,
}

pub type OrderKey = (u32, u32); // 省份、预留军队编号

/// 单一国家实例在一次事务中的占额索引，不持久化。队序、型号和点数由原省队列持有。
pub struct Orders<'a> {
    access: Access<'a>,
    serving: u64,
    pending: BTreeMap<OrderKey, Reservation>,
}

impl<'a> Orders<'a> {
    /// 同省队列归同一国家，输入包括普通团和所有等待项。
    pub fn derive<'b, Q>(
        owner: &CountryInstance,
        access: Access<'a>,
        serving: u64,
        queues: impl IntoIterator<Item = (&'b CountryInstance, u32, Q)>,
    ) -> Self
    where
        Q: IntoIterator<Item = (RegimentClass, Reservation)>,
    {
        let mut pending = BTreeMap::new();
        for (country, province, queue) in queues {
            if country != owner {
                continue;
            }
            for (class, order) in queue {
                if class == RegimentClass::RevolutionaryGuard {
                    pending.insert((province, order.id), order);
                }
            }
        }
        Self {
            access,
            serving,
            pending,
        }
    }

    pub fn quota(&self) -> Quota {
        Quota {
            cap: match self.access {
                Access::Eligible { cap, .. } => cap,
                Access::Lost => 0,
            },
            serving: self.serving,
            queued: self.pending.len() as u64,
        }
    }

    /// 调用方先验省份、型号、日期和报价版本，再对同一批次串行扣款占额。
    pub fn reserve(&mut self, province: u32, order: Reservation, budget: &mut Resources) -> bool {
        let Access::Eligible { allowed, .. } = self.access else {
            return false;
        };
        let key = (province, order.id);
        if self.quota().free() == 0
            || !allowed.contains(&order.kind)
            || self.pending.contains_key(&key)
            || budget.gold < order.paid.gold
            || budget.manpower < order.paid.manpower
        {
            return false;
        }
        budget.gold -= order.paid.gold;
        budget.manpower -= order.paid.manpower;
        self.pending.insert(key, order);
        true
    }

    /// 队首建成和钩子在候选军事状态上验证成功后，才一次转移占额。
    pub fn complete(
        &mut self,
        key: OrderKey,
        date: GameDate,
        prepare: impl FnOnce() -> bool,
    ) -> bool {
        if self.pending.get(&key).is_none_or(|order| date < order.due) || !prepare() {
            return false;
        }
        self.pending.remove(&key);
        self.serving += 1;
        true
    }

    pub fn cancel(
        &mut self,
        key: OrderKey,
        date: GameDate,
        full_until: Money,
    ) -> Option<RecruitmentRefund> {
        if date >= self.pending.get(&key)?.due {
            return None;
        }
        Some(self.pending.remove(&key)?.refund(date, full_until))
    }

    /// 只接收事务最终资格。返回的撤单与退款由调用方同笔入账并重排原队列。
    pub fn reconcile(
        &mut self,
        access: Access<'a>,
        date: GameDate,
        full_until: Money,
    ) -> Vec<(OrderKey, RecruitmentRefund)> {
        self.access = access;
        if matches!(access, Access::Eligible { .. }) {
            return Vec::new();
        }
        // 与主动撤单使用同一个日期边界。已到期的队首仍应走建成转移。
        self.pending
            .extract_if(.., |_, order| date < order.due)
            .map(|(key, order)| (key, order.refund(date, full_until)))
            .collect()
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/world/revolution/guard/orders/f42_quota.rs"]
mod f42_quota;
