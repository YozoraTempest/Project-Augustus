// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn quote_cannot_follow_a_reused_tag_or_transferred_seat() {
    let quote = RevolutionExpectation {
        actor: CountryInstance {
            tag: "C01".into(),
            generation: 1,
        },
        seat_generation: 3,
        date: GameDate::new(1740, 1, 1).unwrap(),
        scenario_version: 4,
        action_sequence: 6,
        quote_token: 12,
    };
    let mut current = quote.clone();
    current.actor.generation += 1;
    assert_eq!(quote.validate(&current), Err(RevolutionBlock::StaleCountry));
    assert_eq!(current.validate(&current), Ok(()));
    current.actor = quote.actor.clone();
    current.seat_generation += 1;
    assert_eq!(quote.validate(&current), Err(RevolutionBlock::StaleSeat));
    current.seat_generation = quote.seat_generation;
    current.action_sequence += 1;
    assert_eq!(quote.validate(&current), Err(RevolutionBlock::StaleQuote));
}

#[test]
fn progress_caps_daily_gain_but_rejects_invalid_history() {
    let last_day = Progress::try_from(MilliPoints(99_001)).unwrap();
    assert_eq!(
        last_day.advance(MilliPoints::ONE).unwrap().points(),
        MilliPoints(100_000)
    );
    assert_eq!(
        Progress::ZERO.advance(MilliPoints::ONE).unwrap().points(),
        MilliPoints(1_000)
    );
    assert_eq!(
        last_day.advance(MilliPoints(-1)),
        Err(RevolutionError::NegativeGain)
    );
    for invalid in [-1, 100_001] {
        assert_eq!(
            Progress::try_from(MilliPoints(invalid)),
            Err(RevolutionError::InvalidProgress)
        );
    }
}
