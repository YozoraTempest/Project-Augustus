// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    GameDate,
    great_powers::ScoreBreakdown,
    revolution_types::{CountryInstance, CountryStatus, ScoreInput},
};

fn leader() -> GreatPowerRow {
    GreatPowerRow {
        country: CountryInstance {
            tag: "AAA".into(),
            generation: 2,
        },
        rank: Field::Known(Some(7)),
        score: Field::Known(18_446_744_073_709_551_616),
        grace_expires: Field::Known(None),
    }
}

#[test]
fn sort_keys_follow_the_displayed_columns_and_only_the_matching_instance() {
    let mut row = leader();
    let input = ScoreInput {
        country: row.country.clone(),
        status: CountryStatus::Independent,
        own_development: 154,
        subjects: vec![],
        institution_penalty_permille: 250,
    };
    let own = OwnGreatPower {
        row: row.clone(),
        breakdown: Field::Known(
            ScoreBreakdown::calculate(&input, &Default::default())
                .unwrap()
                .unwrap(),
        ),
        threshold: Field::Hidden,
    };
    let view = project(&row, Some(&own), "Albion".into());
    let actual = view
        .columns
        .each_ref()
        .map(|(key, cell)| (*key, cell.text.as_str(), cell.sort.trim_start_matches('0')));
    assert_eq!(
        actual,
        [
            ("rank", "7", "7"),
            ("name", "Albion", "albion"),
            ("rating", "18446744073709551616", "18446744073709551616"),
            ("development", "154", "154"),
            ("tech", "250‰", "250"),
        ]
    );
    row.score = Field::Known(u64::MAX.into());
    let adjacent = project(&row, None, "Albion".into());
    assert!(adjacent.columns[2].1.sort < view.columns[2].1.sort);
    row.country.generation += 1;
    let reused = project(&row, Some(&own), "Other".into());
    assert!(
        reused.columns[3..]
            .iter()
            .all(|(_, c)| c.text == "?" && c.sort.is_empty())
    );
}

#[test]
fn grace_does_not_assign_a_rank_or_turn_missing_values_into_zero() {
    let mut row = leader();
    row.rank = Field::Known(None);
    row.score = Field::Known(0);
    row.grace_expires = Field::Known(GameDate::new(1500, 4, 2));
    let grace = project(&row, None, "Albion".into());
    assert_eq!(grace.grace_state, "active");
    assert_eq!(grace.grace_expires, "1500.4.2");
    assert_eq!(grace.columns[0].1.text, "—");
    assert_eq!(grace.columns[2].1.text, "0");
    assert!(!grace.columns[2].1.sort.is_empty());

    row.rank = Field::Hidden;
    row.score = Field::Unknown;
    row.grace_expires = Field::Hidden;
    let redacted = project(&row, None, "Albion".into());
    assert_eq!(redacted.grace_state, "hidden");
    assert!(redacted.grace_expires.is_empty());
    assert_eq!(redacted.columns[0].1.state, "hidden");
    assert_eq!(redacted.columns[2].1.state, "unknown");
    for (_, cell) in [&redacted.columns[0], &redacted.columns[2]] {
        assert_eq!(cell.text, "?");
        assert!(cell.sort.is_empty());
    }
}
