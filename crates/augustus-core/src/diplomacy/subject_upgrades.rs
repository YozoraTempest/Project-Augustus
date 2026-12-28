// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    ModifierKey, ModifierValue, Money,
    script::{EffectStmt, ScriptError, TriggerExpr},
};

/// One scripted upgrade purchased for a particular subject relationship.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectUpgradeRules {
    pub cost: Money,
    pub can_upgrade_trigger: Option<TriggerExpr>,
    pub effect: Vec<EffectStmt>,
    pub removed_effect: Vec<EffectStmt>,
    pub modifier_overlord: BTreeMap<ModifierKey, ModifierValue>,
    pub modifier_subject: BTreeMap<ModifierKey, ModifierValue>,
    pub unhandled_modifier_overlord: BTreeMap<String, String>,
    pub unhandled_modifier_subject: BTreeMap<String, String>,
    pub liberty_desire_overlord: Money,
    pub liberty_desire_subject: Money,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SubjectUpgradeError {
    #[error("unknown subject upgrade")]
    UnknownUpgrade,
    #[error("the target is not this country's subject")]
    NotOverlord,
    #[error("the subject already has this upgrade")]
    AlreadyApplied,
    #[error("the subject does not have this upgrade")]
    NotApplied,
    #[error("the subject upgrade's requirements are not met")]
    Requirements,
    #[error("not enough ducats for this subject upgrade")]
    InsufficientTreasury,
    #[error(transparent)]
    Script(#[from] ScriptError),
}

impl SubjectUpgradeError {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::UnknownUpgrade => "subject_upgrade.unknown",
            Self::NotOverlord => "diplomacy.not_overlord",
            Self::AlreadyApplied => "subject_upgrade.already_applied",
            Self::NotApplied => "subject_upgrade.not_applied",
            Self::Requirements => "subject_upgrade.requirements",
            Self::InsufficientTreasury => "subject_upgrade.insufficient_treasury",
            Self::Script(error) => error.error_code(),
        }
    }
}
