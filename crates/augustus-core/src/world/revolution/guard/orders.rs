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
mod f42_quota {
    use super::*;
    use crate::world::revolution::examples::country;
    use RegimentClass::{Regular, RevolutionaryGuard as Guard};

    fn day(day: u8) -> GameDate {
        GameDate::new(1792, 1, day).unwrap()
    }

    fn order(id: u32) -> Reservation {
        Reservation {
            id,
            kind: UnitKind::Infantry,
            start: day(1),
            due: day(11),
            paid: Resources {
                gold: Money::new(12345, 3),
                manpower: 751,
            },
        }
    }

    fn eligible(cap: u64) -> Access<'static> {
        Access::Eligible {
            cap,
            allowed: &[UnitKind::Infantry],
        }
    }

    #[test]
    fn competing_provinces_commit_and_complete_the_last_slot_only_once() {
        let owner = country("AAA");
        let mut orders = Orders::derive(
            &owner,
            eligible(25),
            21,
            [
                (
                    &owner,
                    1,
                    vec![(Regular, order(1)), (Guard, order(2)), (Guard, order(3))],
                ),
                (&owner, 2, vec![(Guard, order(4))]),
                (&country("BBB"), 3, vec![(Guard, order(5))]),
            ],
        );
        let mut budget = Resources {
            gold: 40.into(),
            manpower: 2000,
        };
        assert_eq!(orders.quota().free(), 1);
        assert!(!orders.reserve(
            4,
            Reservation {
                kind: UnitKind::Cavalry,
                ..order(6)
            },
            &mut budget
        ));
        assert!(orders.reserve(4, order(6), &mut budget));
        assert!(!orders.reserve(5, order(7), &mut budget));
        assert_eq!(
            budget,
            Resources {
                gold: Money::new(27655, 3),
                manpower: 1249
            }
        );
        assert!(!orders.complete((4, 6), day(10), || true));
        assert!(!orders.complete((4, 6), day(11), || false));
        assert_eq!(orders.quota().queued, 4);
        assert!(orders.complete((4, 6), day(11), || true));
        assert!(!orders.complete((4, 6), day(11), || true));
        assert_eq!(
            orders.quota(),
            Quota {
                cap: 25,
                serving: 22,
                queued: 3
            }
        );
    }

    #[test]
    fn over_limit_keeps_orders_until_final_loss_refunds_original_payments_once() {
        let owner = country("AAA");
        let mut legacy = order(3);
        legacy.start = day(11);
        legacy.due = day(21);
        legacy.paid.manpower = 0;
        let mut orders = Orders::derive(
            &owner,
            eligible(6),
            2,
            [
                (&owner, 1, [(Guard, order(1))]),
                (&owner, 2, [(Guard, order(2))]),
                (&owner, 3, [(Guard, legacy)]),
                (
                    &owner,
                    4,
                    [(
                        Guard,
                        Reservation {
                            due: day(7),
                            ..order(4)
                        },
                    )],
                ),
            ],
        );
        let half = Money::new(5, 1);
        assert!(orders.reconcile(eligible(1), day(6), half).is_empty());
        assert_eq!(orders.quota().queued, 4);
        assert_eq!(orders.quota().free(), 0);
        assert_eq!(
            orders.cancel((1, 1), day(6), half).unwrap().cost,
            Money::new(12345, 3)
        );
        assert!(orders.cancel((1, 1), day(6), half).is_none());
        assert_eq!(
            orders.reconcile(Access::Lost, day(7), half),
            [
                (
                    (2, 2),
                    RecruitmentRefund {
                        cost: Money::new(6172, 3),
                        manpower: 751
                    }
                ),
                (
                    (3, 3),
                    RecruitmentRefund {
                        cost: Money::new(12345, 3),
                        manpower: 0
                    }
                ),
            ]
        );
        assert_eq!(orders.quota().serving, 2);
        assert!(orders.reconcile(Access::Lost, day(7), half).is_empty());
        assert!(orders.cancel((4, 4), day(7), half).is_none());
        assert!(orders.complete((4, 4), day(7), || true));
        assert_eq!(
            orders.quota(),
            Quota {
                cap: 0,
                serving: 3,
                queued: 0
            }
        );
    }
}
