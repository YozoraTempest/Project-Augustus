// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbsolutismAction {
    HarshTreatment,
    Stability,
    DecreaseAutonomy,
    IncreaseAutonomy,
    AcceptRebelDemands,
    ReduceWarExhaustion,
    StrengthenGovernment,
    DebaseCurrency,
    AutomaticSeatInParliament,
    ManualSeatInParliament,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgeObjectiveDef {
    pub id: String,
    pub allow: crate::script::TriggerExpr,
    pub condition: crate::script::TriggerExpr,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgeAbilityDef {
    pub id: String,
    pub allow: crate::script::TriggerExpr,
    pub modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub effects: Vec<crate::script::EffectStmt>,
    pub ai_will_do: crate::script::WeightSpec,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgeDef {
    pub id: String,
    pub start_year: u16,
    pub can_start: crate::script::TriggerExpr,
    pub religious_conflicts: bool,
    pub papacy_factor_permille: i32,
    pub absolutism_actions: BTreeMap<AbsolutismAction, i32>,
    pub objectives: Vec<AgeObjectiveDef>,
    pub abilities: Vec<AgeAbilityDef>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AgeRules {
    pub definitions: Vec<AgeDef>,
    pub startup_modifiers: Vec<AgeModifierHook>,
    pub new_age_modifiers: Vec<AgeModifierHook>,
    pub usher_in_months: u16,
    pub golden_era_years: u16,
    pub ability_cost: u32,
    pub base_monthly_splendor: i32,
    pub objective_monthly_splendor: i32,
    pub base_max_absolutism: i32,
    pub golden_era_zeal_milli: Option<i32>,
    pub golden_era_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub absolutism_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
}

/// 开局或换时代时按声明顺序执行的国家修正区块，条件在写入前求值。
#[derive(Debug, Clone, Serialize)]
pub struct AgeModifierHook {
    pub limit: crate::script::TriggerExpr,
    pub effects: Vec<crate::script::EffectStmt>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryAgeState {
    #[serde(default)]
    pub splendor: u32,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub completed_objectives: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub abilities: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub golden_age_until: Option<crate::GameDate>,
    #[serde(default)]
    pub has_had_golden_age: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeState {
    #[serde(default)]
    pub current_age: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_started_on: Option<crate::GameDate>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub countries: BTreeMap<String, CountryAgeState>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.error_code())]
pub enum AgeError {
    UnknownCountry,
    UnknownAbility,
    WrongAge,
    AlreadyUnlocked,
    InsufficientSplendor,
    NotAllowed,
    GoldenAgeUsed,
    InsufficientObjectives,
}
impl AgeError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "age.unknown_country",
            Self::UnknownAbility => "age.unknown_ability",
            Self::WrongAge => "age.wrong_age",
            Self::AlreadyUnlocked => "age.already_unlocked",
            Self::InsufficientSplendor => "age.insufficient_splendor",
            Self::NotAllowed => "age.not_allowed",
            Self::GoldenAgeUsed => "age.golden_age_used",
            Self::InsufficientObjectives => "age.insufficient_objectives",
        }
    }
}
