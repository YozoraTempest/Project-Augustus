// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use super::{EffectStmt, TriggerExpr};

/// Additional script rules for a built-in diplomatic action.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomaticActionScript {
    pub conditions: Vec<DiplomaticCondition>,
    pub pre_effect: Vec<EffectStmt>,
    pub effect: Vec<EffectStmt>,
}

/// A restriction applied only when its potential matches the diplomatic pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomaticCondition {
    pub localisation_key: Option<String>,
    pub potential: TriggerExpr,
    pub allow: TriggerExpr,
}

/// Failed additional requirement, with the declaration's optional text key.
pub struct DiplomaticConditionFailure<'a> {
    pub localisation_key: Option<&'a str>,
    pub condition: &'a TriggerExpr,
}
