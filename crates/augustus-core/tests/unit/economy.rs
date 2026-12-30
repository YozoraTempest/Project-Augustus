// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn state_maintenance_restore_rejects_orphan_payments_without_changing_remainder() {
    let mut finances = CountryFinances::default();
    let carry = Money::new(7, 3);
    finances.restore_state_maintenance(carry, None).unwrap();
    let payment = Some(Money::new(42, 3));
    assert!(
        finances
            .restore_state_maintenance(Money::ZERO, payment)
            .is_err()
    );
    assert_eq!(finances.capture_state_maintenance(), (carry, None));

    finances.settle(AnnualBudget::default(), GameDate::new(1500, 2, 1).unwrap());
    finances
        .restore_state_maintenance(Money::ZERO, payment)
        .unwrap();
    assert_eq!(finances.capture_state_maintenance(), (Money::ZERO, payment));
}

#[test]
fn equivalent_state_bills_serialize_the_same_carry_after_settlement() {
    let settle = |amount| {
        let mut finances = CountryFinances::default();
        finances.settle(
            AnnualBudget {
                state_maintenance: amount,
                ..Default::default()
            },
            GameDate::new(1500, 2, 1).unwrap(),
        );
        assert_eq!(
            finances.capture_state_maintenance(),
            (Money::new(6, 3), Some(Money::new(105, 3)))
        );
        serde_json::to_string(&finances).unwrap()
    };
    // 相同的年费，省份分项重算后可能保留不同位数的尾零。
    assert_eq!(settle(Money::new(12660, 4)), settle(Money::new(1266000, 6)));
}
