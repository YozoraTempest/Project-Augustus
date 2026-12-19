// SPDX-License-Identifier: GPL-3.0-only

//! 议会声明只描述加载内容。结构候选不能据此直接执行。

use crate::{
    ModifierKey, ModifierValue, Money,
    script::{EffectStmt, ScriptSupportGap, TriggerExpr},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentParams {
    pub backing_pct: Option<Money>,
    pub debate_years: Option<u32>,
    pub effect_years: Option<u32>,
    pub issue_count: Option<u32>,
    pub issue_base: Option<u32>,
    pub failure_prestige_milli: Option<i64>,
    pub decision_pct: Option<Money>,
    pub reset_raw: Option<u32>,
    pub fallback_scale: Option<Money>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentModifier {
    pub key: String,
    pub amount: Option<Money>,
    pub linked: Option<(ModifierKey, ModifierValue)>,
    pub generated: Option<crate::PowerModifierValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentChance {
    pub factor: Option<Money>,
    pub modifiers: Vec<(Option<Money>, TriggerExpr)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParliamentGapCode {
    InvalidParameter,
    MissingReference,
    UnsupportedScope,
    UnsupportedTrigger,
    UnsupportedEffect,
    UnsupportedModifier,
    UnknownGate,
    SpecialVariant,
    MissingConsumer,
    UnverifiedModel,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ParliamentGap {
    pub code: ParliamentGapCode,
    pub path: String,
    pub key: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentSupport {
    pub gaps: BTreeSet<ParliamentGap>,
    pub structural_candidate: bool,
}

/// 已展开的条件仍由原脚本编译器编译。未知读写的操作数也参与内容比较。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentScript {
    pub effect: Vec<EffectStmt>,
    pub chance: Option<ParliamentChance>,
    pub support: ParliamentSupport,
    pub operands: Vec<(String, String, Option<String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueDef {
    pub id: String,
    pub category: u32,
    pub allow: TriggerExpr,
    pub on_issue_taken: Vec<EffectStmt>,
    pub modifier: Vec<ParliamentModifier>,
    pub influence_scaled_modifier: Vec<ParliamentModifier>,
    pub scale_estate_influence: Option<String>,
    pub effect_duration: Option<u32>,
    pub backing_percentage: Option<Money>,
    pub script: ParliamentScript,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BribeDef {
    pub id: String,
    pub name: Option<String>,
    pub estate: Option<String>,
    pub trigger: TriggerExpr,
    /// 普通路径按分支顺序记录费用，无条件放行或扣款语义。
    pub costs_milli: Vec<(String, i64)>,
    pub script: ParliamentScript,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentRules {
    pub params: ParliamentParams,
    pub issues: BTreeMap<String, IssueDef>,
    pub bribes: BTreeMap<String, BribeDef>,
    pub disabled: BTreeMap<String, ParliamentScript>,
    pub seat_modifiers: Vec<ParliamentModifier>,
    pub idle_modifiers: Vec<ParliamentModifier>,
    pub hooks: BTreeMap<String, Vec<ParliamentScript>>,
    pub capabilities: BTreeMap<String, BTreeMap<String, bool>>,
    pub special_sources: BTreeMap<String, BTreeSet<String>>,
    pub support: ParliamentSupport,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParliamentSource {
    pub file: String,
    pub layer: String,
    pub ordinal: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParliamentDirectory {
    pub inputs: usize,
    pub winners: BTreeMap<String, ParliamentSource>,
    pub shadowed: Vec<(String, ParliamentSource, Vec<String>)>,
    pub fields: BTreeMap<String, usize>,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParliamentAssemblyReport {
    pub issues: ParliamentDirectory,
    pub bribes: ParliamentDirectory,
    pub ai_weights: BTreeMap<String, ParliamentChance>,
    pub ai: BTreeMap<String, ParliamentSupport>,
    pub audits: BTreeMap<String, Vec<ScriptSupportGap>>,
    pub expansions: BTreeMap<String, Vec<String>>,
    pub sources: BTreeMap<String, Vec<(String, String)>>,
    pub macro_sources: BTreeMap<String, ParliamentSource>,
    pub history: Vec<(String, Option<String>, String)>,
    pub linked: bool,
}
