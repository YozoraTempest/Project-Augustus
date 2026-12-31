// SPDX-License-Identifier: GPL-3.0-only
use augustus_core::{Command, GameDate, World};

pub const TERMS: (&str, &str) = (
    "common/defines/terms.lua",
    "
NDefines.NCountry.MAX_ACTIVE_POLICIES = 5
NDefines.NCountry.MINIMUM_POLICY_TIME = 0
NDefines.NCountry.POLICY_COST = 1
NDefines.NCountry.BASE_POSSIBLE_POLICIES = 3
NDefines.NCountry.BASE_FREE_POLICIES = 1
NDefines.NCountry.FREE_POLICIES_PER_CATEGORY = 1",
);

pub fn set(w: &mut World, date: GameDate, id: &str, active: bool) {
    let quote = w.quote_policy("FRA", id, active, date, None);
    assert!(quote.available, "{id}: {:?}", quote.block);
    w.execute(
        Command::SetPolicy {
            country: "FRA".into(),
            policy_id: id.into(),
            active,
            expected: quote.expected.unwrap(),
        },
        date,
    )
    .unwrap();
}
