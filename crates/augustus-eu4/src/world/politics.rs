// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::PoliticsRules;

use crate::{Defines, Error};

/// 读取剧本的君主点数规则；省略字段时保留核心默认值。
pub(super) fn load(defines: &Defines) -> Result<PoliticsRules, Error> {
    let mut rules = PoliticsRules::default();
    let section = "NCountry";
    rules.base_monthly_power = defines
        .u32(section, "BASE_POWER_INCREASE")?
        .unwrap_or(rules.base_monthly_power);
    rules.power_cap = defines
        .u32(section, "POWER_MAX")?
        .unwrap_or(rules.power_cap);
    rules.focus_increase = defines
        .i64(section, "NAT_FOCUS_INCREASE")?
        .unwrap_or(rules.focus_increase);
    rules.focus_decrease = defines
        .i64(section, "NAT_FOCUS_DECREASE")?
        .unwrap_or(rules.focus_decrease);
    Ok(rules)
}
