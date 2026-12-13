// SPDX-License-Identifier: GPL-3.0-only

//! Opening assembly of the age and religion unlock state. Pure data driven:
//! no game data is hard coded, every value comes from the loaded content.

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{AgeDef, Faith, GameDate};

/// The age whose `start` year is the latest one at or before the opening date.
pub(super) fn initial_age(ages: &[AgeDef], opening: GameDate) -> String {
    let mut best: Option<(i32, &str)> = None;
    for def in ages {
        let year = i32::from(def.start_year);
        if year <= opening.year() as i32 && best.is_none_or(|(best_year, _)| year > best_year) {
            best = Some((year, def.id.as_str()));
        }
    }
    best.map_or_else(String::new, |(_, id)| id.to_owned())
}

/// Religions enabled at the opening date: every faith without a historical
/// unlock date plus every faith whose unlock date has passed.
pub(super) fn enabled_faiths(
    faiths: &BTreeMap<String, Faith>,
    opening: GameDate,
) -> BTreeSet<String> {
    faiths
        .iter()
        .filter(|(_, faith)| faith.enable_date.is_none_or(|date| date <= opening))
        .map(|(name, _)| name.clone())
        .collect()
}
