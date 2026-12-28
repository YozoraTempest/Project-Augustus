// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
use super::*;
use crate::revolution_types::MilliPoints;

fn seat() -> RevolutionExpectation {
    RevolutionExpectation {
        actor: country("FRA"),
        seat_generation: 2,
        date: date(),
        scenario_version: 3,
        action_sequence: 4,
        quote_token: 5,
    }
}

#[test]
fn embrace_binds_seat_action_versions_and_actual_consequences() {
    let mut w = world();
    w.diplomacy.add_alliance("FRA", "BBB");
    for p in w.owned_state_provinces("FRA").collect::<Vec<_>>() {
        w.set_revolution_in_province(p, true, None);
    }
    let e = seat();
    let offer = w.quote_embrace_revolution(e.clone(), 8);
    let (action, _, view) = offer.project(|_| true);
    assert_eq!(action, "embrace");
    assert_eq!(view.military_power_balance, Field::Known(300));
    assert_eq!(view.alliance_changes, Field::Known(vec![country("BBB")]));
    assert_eq!(offer.project(|_| false).2.alliance_changes, Field::Hidden);
    assert!(
        view.consequences
            .iter()
            .any(|k| k == "revolution.execute_ruler")
    );
    assert!(w.diplomacy().allied("FRA", "BBB"));
    assert!(w.revolution_target().is_none());
    assert_eq!(offer.validate(&w, action, &e, &e, 8), Ok(()));
    let mut current = e.clone();
    current.seat_generation += 1;
    assert_eq!(
        offer.validate(&w, action, &e, &current, 8),
        Err(Block::StaleSeat)
    );
    current = e.clone();
    current.actor.generation += 1;
    assert_eq!(
        offer.validate(&w, action, &e, &current, 8),
        Err(Block::StaleCountry)
    );
    current = e.clone();
    current.date = date().checked_add_days(1).unwrap();
    assert_eq!(
        offer.validate(&w, action, &e, &current, 8),
        Err(Block::StaleQuote)
    );
    assert_eq!(
        offer.validate(&w, action, &e, &e, 9),
        Err(Block::StaleQuote)
    );
    w.countries.get_mut("FRA").unwrap().monarch_power.mil -= 1;
    assert_eq!(
        offer.validate(&w, action, &e, &e, 8),
        Err(Block::StaleQuote)
    );
}

#[test]
fn claim_requires_its_own_action_and_original_incumbent() {
    let mut w = world();
    embrace(&mut w, "BBB");
    embrace(&mut w, "FRA");
    w.add_revolutionary_zeal("FRA", MilliPoints(25000));
    let e = seat();
    let offer = w.quote_claim_revolution_target(e.clone(), 8);
    assert_eq!(offer.project(|_| true).0, "claim");
    assert_eq!(offer.validate(&w, "claim", &e, &e, 8), Ok(()));
    assert_eq!(
        offer.validate(&w, "embrace", &e, &e, 8),
        Err(Block::StaleQuote)
    );
    w.claim_revolution_target(&country("BBB"), &[country("FRA")], date())
        .unwrap();
    assert_eq!(
        offer.validate(&w, "claim", &e, &e, 8),
        Err(Block::StaleTarget)
    );
}
