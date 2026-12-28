// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Rules for selected rivals. Historical rivalries do not occupy these slots.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RivalRules {
    pub slots: u32,
    pub change_years: u32,
    pub change_cost: u32,
    pub forced_end_years: u32,
    pub tech_threshold_permille: u32,
    pub tech_group_cost_permille: BTreeMap<String, i32>,
}

impl Default for RivalRules {
    fn default() -> Self {
        Self {
            slots: 3,
            change_years: 5,
            change_cost: 100,
            forced_end_years: 15,
            tech_threshold_permille: 500,
            tech_group_cost_permille: BTreeMap::new(),
        }
    }
}
