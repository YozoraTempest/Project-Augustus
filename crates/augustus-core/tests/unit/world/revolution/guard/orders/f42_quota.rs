// SPDX-License-Identifier: GPL-3.0-only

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
                    sailors: 0,
                    cost: Money::new(6172, 3),
                    manpower: 751
                }
            ),
            (
                (3, 3),
                RecruitmentRefund {
                    sailors: 0,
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
