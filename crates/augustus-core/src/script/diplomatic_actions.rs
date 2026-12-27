// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::Money;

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

/// Alert sprite frame and localization key for a diplomatic request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomaticActionAlert {
    pub index: u32,
    pub tooltip: String,
}

/// A content-defined action evaluated in the actor's scope, with recipient as FROM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptedDiplomaticAction {
    pub category: String,
    pub alert: Option<DiplomaticActionAlert>,
    pub require_acceptance: bool,
    pub is_visible: TriggerExpr,
    pub is_allowed: TriggerExpr,
    pub on_accept: Vec<EffectStmt>,
    pub on_decline: Vec<EffectStmt>,
    pub ai_will_do: TriggerExpr,
    pub ai_acceptance: Vec<DiplomaticAiEntry>,
}

/// One named contribution to the recipient AI's acceptance score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomaticAiEntry {
    pub name: String,
    pub score: DiplomaticScore,
}

/// A gated program whose result is the local `ai_value` variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomaticScore {
    pub limit: TriggerExpr,
    pub operations: Vec<DiplomaticScoreOp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiplomaticScoreOp {
    Export {
        variable: String,
        value: DiplomaticScoreValue,
        who: Option<String>,
        with: Option<String>,
    },
    Arithmetic {
        variable: String,
        operation: DiplomaticScoreArithmetic,
        operand: DiplomaticScoreValue,
    },
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiplomaticScoreValue {
    Literal(Money),
    Query(String),
    Variable(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiplomaticScoreArithmetic {
    Set,
    Add,
    Subtract,
    Multiply,
    Divide,
}
