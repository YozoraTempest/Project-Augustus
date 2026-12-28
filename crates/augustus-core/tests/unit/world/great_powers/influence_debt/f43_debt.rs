// SPDX-License-Identifier: GPL-3.0-only

use super::{examples::*, *};

#[test]
fn changed_loans_invalidate_the_offer_before_either_ledger_is_charged() {
    let mut w = world();
    w.take_loan("EEE", date()).unwrap();
    let terms = DebtTerms {
        unpaid_interest: Money::new(25, 1),
        trust: 3,
    };
    let quote = w.quote_take_on_debt("AAA", "EEE", date(), terms).unwrap();
    let extra = w.take_loan("EEE", date()).unwrap();
    assert_eq!(
        w.take_on_debt(&quote, date(), terms),
        Err(ActionError::StaleQuote)
    );
    assert_eq!(w.country("EEE").unwrap().finances.loans().len(), 2);
    let both = w.quote_take_on_debt("AAA", "EEE", date(), terms).unwrap();
    w.repay_loan("EEE", extra).unwrap();
    for stale in [&both, &quote] {
        assert_eq!(
            w.take_on_debt(stale, date(), terms),
            Err(ActionError::StaleQuote)
        );
    }
    assert_eq!(
        w.country("AAA").unwrap().finances.treasury(),
        Money::from(200)
    );
    let current = w.quote_take_on_debt("AAA", "EEE", date(), terms).unwrap();
    let paid = w.take_on_debt(&current, date(), terms).unwrap();
    assert_eq!(
        paid.gain,
        RelationGain {
            opinion: 10,
            trust: 3
        }
    );
    assert_eq!(
        w.country("AAA").unwrap().finances.treasury(),
        Money::new(1875, 1)
    );
    let debtor = &w.country("EEE").unwrap().finances;
    assert_eq!(debtor.treasury(), Money::from(10));
    assert!(debtor.loans().is_empty());
}

#[test]
fn influence_locks_the_weakest_income_and_pays_the_recipient_once_per_month() {
    let mut w = world();
    let mut ledger = Influences::default();
    let rules = InfluenceRules {
        duration_months: 2,
        ..Default::default()
    };
    let quote = ledger
        .quote_influence_nation(&w, "AAA", "EEE", date(), rules)
        .unwrap();
    assert_eq!(quote.price, Money::from(60));
    assert_eq!(quote.power, Power::Adm);
    let higher = InfluenceRules {
        minimum_monthly_cost: Money::from(6),
        ..rules
    };
    assert_eq!(
        ledger.influence_nation(&mut w, &quote, date(), higher),
        Err(ActionError::StaleQuote)
    );
    ledger
        .influence_nation(&mut w, &quote, date(), rules)
        .unwrap();
    assert_eq!(
        ledger.influence_nation(&mut w, &quote, date(), rules),
        Err(ActionError::AlreadyInfluencing)
    );
    for month in [1, 1, 2, 3] {
        ledger.settle_month(&mut w, date().checked_add_months(month).unwrap());
    }
    assert_eq!(
        w.country("AAA").unwrap().finances.treasury(),
        Money::from(140)
    );
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 0);
    assert_eq!(w.country("EEE").unwrap().monarch_power.adm, 2);
    assert!(
        ledger
            .quote_influence_nation(
                &w,
                "AAA",
                "EEE",
                date().checked_add_months(3).unwrap(),
                rules
            )
            .is_ok()
    );
}
