// SPDX-License-Identifier: GPL-3.0-only

use super::super::influence_debt::examples::*;
use super::*;

#[test]
fn only_the_named_alliance_is_annulled_and_the_demanded_country_gets_the_truce() {
    let mut w = world();
    w.country_mut("AAA").unwrap().prestige_milli = 20000;
    w.diplomacy.add_alliance("AAA", "EEE");
    w.diplomacy.add_alliance("EEE", "FFF");
    let terms = |alliance_version, acceptance| Demand::GreatPower {
        alliance_version,
        acceptance,
    };
    let quote = |ally, demand| w.quote_break_alliance("AAA", "EEE", ally, date(), demand);
    assert_eq!(quote("GGG", terms(4, 1)), Err(ActionError::NoAlliance));
    assert_eq!(
        quote("FFF", Demand::Favors),
        Err(ActionError::IneligibleDemand)
    );
    let accepted = quote("FFF", terms(4, 1)).unwrap();
    assert_eq!(
        w.break_alliance(&accepted, date(), terms(5, 1)),
        Err(ActionError::StaleQuote)
    );
    assert_eq!(
        w.break_alliance(&accepted, date(), terms(4, -1)),
        Err(ActionError::StaleQuote)
    );
    let refused = quote("FFF", terms(4, -1)).unwrap();
    assert!(matches!(
        w.break_alliance(&refused, date(), terms(4, -1)).unwrap(),
        BreakOutcome::Refused {
            prestige_milli: -10000,
            ..
        }
    ));
    let BreakOutcome::Accepted {
        annul_treaties: [left, right],
        truce,
        forced_break_cb: [claimant, against],
        ..
    } = w.break_alliance(&accepted, date(), terms(4, 1)).unwrap()
    else {
        panic!("expected acceptance")
    };
    assert_eq!((left.tag.as_str(), right.tag.as_str()), ("EEE", "FFF"));
    assert_eq!(
        (claimant.tag.as_str(), against.tag.as_str()),
        ("FFF", "AAA")
    );
    assert!(truce.binds("AAA", "EEE"));
    assert_eq!(truce.until(), GameDate::new(1710, 1, 1).unwrap());
    assert!(w.diplomacy().allied("EEE", "FFF"));
}
