// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::RivalRules;

use crate::{Defines, Error, script::scaled_define_or};

pub(super) fn load(defines: &Defines) -> Result<RivalRules, Error> {
    let mut rules = RivalRules::default();
    let nd = |key, fallback| Ok::<_, Error>(defines.u32("NDiplomacy", key)?.unwrap_or(fallback));
    rules.slots = nd("NUM_POSSIBLE_RIVALS", rules.slots)?;
    rules.change_years = nd("CHANGE_RIVAL_YEARS", rules.change_years)?;
    rules.forced_end_years = nd("FORCE_END_RIVALRY_YEARS", rules.forced_end_years)?;
    rules.change_cost = defines
        .u32("NCountry", "PS_REPLACE_RIVAL")?
        .unwrap_or(rules.change_cost);
    rules.tech_threshold_permille = scaled_define_or(
        defines,
        "NCountry",
        "RIVAL_TECH_THRESHOLD",
        1000,
        rules.tech_threshold_permille,
    )?;
    Ok(rules)
}
