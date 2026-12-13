// SPDX-License-Identifier: GPL-3.0-only

//! Age, absolutism, splendor and golden age state shared by every country.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{GameDate, ModifierKey, ModifierValue, script::TriggerExpr};

/// A single absolutism action allowed in the active age.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
}

/// One achievement of the active age.
#[derive(Debug, Clone, Serialize)]
pub struct AgeObjectiveDef {
    pub id: String,
    pub allow: TriggerExpr,
    pub condition: TriggerExpr,
}

/// One ability that can be bought with splendor.
#[derive(Debug, Clone, Serialize)]
pub struct AgeAbilityDef {
    pub id: String,
    pub allow: TriggerExpr,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub effects: Vec<crate::script::EffectStmt>,
    pub ai_will_do: crate::script::WeightSpec,
}

/// One historical age together with its objectives, abilities and actions.
#[derive(Debug, Clone, Serialize)]
pub struct AgeDef {
    pub id: String,
    pub start_year: u16,
    pub can_start: TriggerExpr,
    pub religious_conflicts: bool,
    pub papacy_factor_permille: i32,
    pub absolutism_actions: BTreeMap<AbsolutismAction, i32>,
    pub objectives: Vec<AgeObjectiveDef>,
    pub abilities: Vec<AgeAbilityDef>,
}

/// Static rules loaded from content: ages plus global splendor and cap values.
/// These rules are content data, never persisted state.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AgeRules {
    pub definitions: Vec<AgeDef>,
    pub usher_in_months: u16,
    pub golden_era_years: u16,
    pub ability_cost: u32,
    pub base_monthly_splendor: i32,
    pub objective_monthly_splendor: i32,
    pub base_max_absolutism: i32,
    pub golden_era_modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub absolutism_modifiers: Vec<(ModifierKey, ModifierValue)>,
}

/// Per-country splendor, objectives, abilities and golden age history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryAgeState {
    #[serde(default)]
    pub splendor: u32,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub completed_objectives: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub abilities: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub golden_age_until: Option<GameDate>,
    #[serde(default)]
    pub has_had_golden_age: bool,
}

/// Global age state: the active age, its transition and per-country progress.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeState {
    #[serde(default)]
    pub current_age: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_started_on: Option<GameDate>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub countries: BTreeMap<String, CountryAgeState>,
}

/// Stable structured failures of the age commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AgeError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("unknown ability")]
    UnknownAbility,
    #[error("ability is not part of the current age")]
    WrongAge,
    #[error("ability is already unlocked")]
    AlreadyUnlocked,
    #[error("not enough splendor")]
    InsufficientSplendor,
    #[error("ability conditions are not met")]
    NotAllowed,
    #[error("a golden age was already held in this age")]
    GoldenAgeUsed,
    #[error("not enough completed objectives")]
    InsufficientObjectives,
}

impl AgeError {
    pub fn error_code(self) -> &'static str {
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
impl AgeState {
    /// True when the age state carries nothing to persist.
    pub fn is_empty(&self) -> bool {
        self.current_age.is_empty()
            && self.transition_started_on.is_none()
            && self.countries.is_empty()
    }
}
