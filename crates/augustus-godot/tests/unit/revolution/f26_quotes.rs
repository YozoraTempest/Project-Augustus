// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{GameDate, revolution_types::RevolutionExpectation};

#[test]
fn visible_progress_does_not_disclose_hidden_origin_or_invent_zero() {
    let mut row = ProvinceRevolution {
        province: 1,
        center: Field::Known(false),
        source: Field::Known(Some(7)),
        progress: Field::Known(Progress::ZERO),
        remaining_days: Field::Known(Some(3)),
    };
    let open = project_province(&row, |id| format!("P{id}"));
    assert_eq!(open.source.as_deref(), Some("P7"));
    assert_eq!(open.progress, Some(0.0));
    row.source = Field::Hidden;
    row.progress = Field::Unknown;
    let limited = project_province(&row, |_| panic!("hidden source lookup"));
    assert_eq!(limited.state, "spreading");
    assert_eq!(limited.source, None);
    assert_eq!(limited.progress, None);
    row.remaining_days = Field::Hidden;
    assert_eq!(project_province(&row, |_| unreachable!()).state, "unknown");
}

#[test]
fn claim_and_embrace_keep_distinct_confirmation_and_full_token() {
    let mut q = RevolutionQuote {
        executable: true,
        blocked_by: Field::Known(None),
        military_power_cost: Field::Known(0),
        military_power_balance: Field::Known(20),
        alliance_changes: Field::Hidden,
        reform_changes: Field::Unknown,
        cooldown_until: Field::Known(None),
        consequences: vec![],
        expected: Some(RevolutionExpectation {
            actor: CountryInstance {
                tag: "AAA".into(),
                generation: 3,
            },
            seat_generation: 4,
            date: GameDate::new(1789, 1, 1).unwrap(),
            scenario_version: 5,
            action_sequence: 6,
            quote_token: u64::MAX,
        }),
    };
    for action in ["claim", "embrace"] {
        let order = confirmation(action, 7, &q).unwrap();
        assert_eq!(order["action"], action);
        assert_eq!(order["quote_token"], u64::MAX.to_string());
    }
    assert!(confirmation("spread", 7, &q).is_none());
    q.expected = None;
    assert!(confirmation("claim", 7, &q).is_none());
}
