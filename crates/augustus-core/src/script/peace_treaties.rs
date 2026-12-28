// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::Money;

use super::{DiplomaticScore, EffectStmt, TriggerExpr};

/// A content-defined peace term for the two negotiating countries (taker, FROM giver).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptedPeaceTreaty {
    pub category: u8,
    pub power_projection: Option<String>,
    pub power_cost_base: Money,
    pub prestige_base: Money,
    pub ae_base: Money,
    pub warscore_cost: ScriptedWarscoreCost,
    pub warscore_cap: Option<Money>,
    pub requires_demand_independence: bool,
    pub is_make_subject: bool,
    pub requires_is_allowed: bool,
    pub applies_to_war_target: bool,
    pub is_visible: TriggerExpr,
    pub is_allowed: TriggerExpr,
    pub effect: Vec<EffectStmt>,
    pub ai_weight: Option<DiplomaticScore>,
}

/// Warscore cost coefficients for the giver's province groups; `no_provinces` is flat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptedWarscoreCost {
    pub all_provinces: Money,
    pub no_provinces: Money,
    pub owner_keeps: Money,
    pub conquered: Money,
    pub returned_core: Money,
    pub released_nation: Money,
    pub cancelled_subject: Money,
    pub concede_colonial_region: Money,
}
