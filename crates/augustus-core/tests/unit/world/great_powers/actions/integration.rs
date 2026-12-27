// SPDX-License-Identifier: GPL-3.0-only

use super::super::influence_debt::examples::*;
use crate::{CasusBelli, Command, OpeningWarSpec, WarSide};
#[test]
fn f43_debt_binds_loan_set_and_credits_the_debtor() {
    let mut w = world();
    w.take_loan("EEE", date()).unwrap();
    let cmd = |w: &crate::World| Command::GreatPowerTakeOnDebt {
        country: "AAA".into(),
        expected: Box::new(w.debt_offer("AAA", "EEE", date()).unwrap()),
    };
    let stale = cmd(&w);
    let extra = w.take_loan("EEE", date()).unwrap();
    w.repay_loan("EEE", extra).unwrap();
    assert!(w.execute(stale, date()).is_err());
    let previous = w.opinion_milli("EEE", "AAA").unwrap();
    w.execute(cmd(&w), date()).unwrap();
    assert!(w.country("EEE").unwrap().finances.loans().is_empty());
    assert!(w.opinion_milli("EEE", "AAA").unwrap() > previous);
}
#[test]
fn f44_break_only_dissolves_the_confirmed_alliance() {
    let mut w = world();
    w.country_mut("AAA").unwrap().prestige_milli = 100000;
    w.diplomacy.add_alliance("EEE", "FFF");
    w.diplomacy.add_alliance("EEE", "AAA");
    let q = w.break_offer("AAA", "EEE", "FFF", date()).unwrap();
    assert!(q.acceptance > 0);
    w.execute(
        Command::GreatPowerBreakAlliance {
            country: "AAA".into(),
            expected: Box::new(q),
        },
        date(),
    )
    .unwrap();
    assert!(!w.diplomacy.allied("EEE", "FFF"));
    assert!(w.diplomacy.allied("AAA", "EEE"));
    assert!(w.truce_between("AAA", "EEE").is_some());
    assert!(
        w.available_casus_belli("FFF", "AAA")
            .contains(&CasusBelli::ForcedBreakAlliance)
    );
    assert!(
        !w.available_casus_belli("EEE", "AAA")
            .contains(&CasusBelli::ForcedBreakAlliance)
    );
    let history =
        serde_json::from_value(serde_json::to_value(w.capture_great_powers()).unwrap())
            .unwrap();
    w.restore_great_powers(date(), history).unwrap();
    assert!(
        w.available_casus_belli("FFF", "AAA")
            .contains(&CasusBelli::ForcedBreakAlliance)
    );
    w.settle_influences(date().checked_add_months(120).unwrap());
    assert!(
        !w.available_casus_belli("FFF", "AAA")
            .contains(&CasusBelli::ForcedBreakAlliance)
    );
}
#[test]
fn f45_intervene_preserves_identity_and_leader() {
    let mut w = world().with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date(),
            casus_belli: CasusBelli::NoCb,
            attackers: vec![("BBB".into(), date()), ("CCC".into(), date())],
            defenders: vec![("DDD".into(), date()), ("EEE".into(), date())],
        }],
        vec![],
    );
    assert!(w.quote_intervene_in_war("AAA", "BBB", 1, date()).is_err());
    let cmd = w
        .great_power_actions("AAA", "DDD", date(), |_| true)
        .into_iter()
        .find(|c| matches!(c, Command::GreatPowerInterveneInWar { .. }))
        .unwrap();
    w.execute(cmd.clone(), date()).unwrap();
    assert!(w.at_war("AAA", "BBB") && w.war_allies("AAA", "DDD"));
    assert_eq!(w.war_leader(1, WarSide::Defender), Some("DDD"));
    assert!(w.execute(cmd, date()).is_err());
}
