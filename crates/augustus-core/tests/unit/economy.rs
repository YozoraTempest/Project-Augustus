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
