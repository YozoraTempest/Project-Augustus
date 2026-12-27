// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::LibertyRules;

use crate::{Defines, Error};

/// 读取当前内容栈实际生效的全局自由渴望系数。
pub(super) fn load(defines: &Defines) -> Result<LibertyRules, Error> {
    let mut rules = LibertyRules::default();
    for (field, key) in [
        (&mut rules.relative_power, "LIBERTY_DESIRE_RELATIVE_POWER"),
        (
            &mut rules.positive_opinion,
            "LIBERTY_DESIRE_POSITIVE_OPINION",
        ),
        (
            &mut rules.negative_opinion,
            "LIBERTY_DESIRE_NEGATIVE_OPINION",
        ),
        (
            &mut rules.historical_friend,
            "LIBERTY_DESIRE_HISTORICAL_FRIEND",
        ),
        (
            &mut rules.historical_rival,
            "LIBERTY_DESIRE_HISTORICAL_RIVAL",
        ),
        (
            &mut rules.diplomatic_technology,
            "LIBERTY_DESIRE_DIPLO_TECH",
        ),
        (
            &mut rules.diplomatic_reputation,
            "LIBERTY_DESIRE_DIPLOMATIC_REPUTATION",
        ),
        (&mut rules.war_exhaustion, "LIBERTY_DESIRE_WAR_EXHAUSTION"),
        (&mut rules.mercantilism, "LIBERTY_DESIRE_MERCANTILISM"),
        (
            &mut rules.administrative_efficiency,
            "LIBERTY_DESIRE_ADM_EFFICIENCY",
        ),
        (&mut rules.annexation, "LIBERTY_DESIRE_ANNEXATION"),
        (&mut rules.royal_marriage, "LIBERTY_DESIRE_ROYAL_MARRIAGE"),
    ] {
        if let Some(value) = defines.money("NCountry", key)? {
            *field = value;
        }
    }
    Ok(rules)
}
