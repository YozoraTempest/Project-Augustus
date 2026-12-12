// SPDX-License-Identifier: GPL-3.0-only

use super::ScopeTarget;
use crate::{GameDate, combat::RandomStream};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedModifier {
    pub id: String,
    /// None 表示永久修正（EU4 `duration = -1`），Some(date) 表示到期日（`date >= expires_on` 时移除）。
    pub expires_on: Option<GameDate>,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingEvent {
    pub instance_id: u64,
    pub event_id: String,
    pub target_country: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_province: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_country: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub event_targets: BTreeMap<String, ScopeTarget>,
    pub triggered_on: GameDate,
    /// 到期未响应则自动按首选项结算（默认 triggered_on + 120 天，对齐 EU4 4 个月规则）。
    pub auto_resolve_on: GameDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledEvent {
    pub fire_on: GameDate,
    pub sequence: u64,
    pub event_id: String,
    pub target_country: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_province: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_country: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub event_targets: BTreeMap<String, ScopeTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptState {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub global_event_targets: BTreeMap<String, ScopeTarget>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub global_flags: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub country_flags: BTreeMap<String, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub province_flags: BTreeMap<u32, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub country_modifiers: BTreeMap<String, Vec<TimedModifier>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub province_modifiers: BTreeMap<u32, Vec<TimedModifier>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub fired_unique_events: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub enacted_decisions: BTreeMap<String, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_events: Vec<PendingEvent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scheduled_events: Vec<ScheduledEvent>,
    #[serde(default = "default_next_id")]
    pub next_event_instance_id: u64,
    #[serde(default = "default_next_id")]
    pub next_scheduled_seq: u64,
    #[serde(default = "ScriptState::default_rng")]
    pub rng: RandomStream,
}

fn default_next_id() -> u64 {
    1
}

impl ScriptState {
    fn default_rng() -> RandomStream {
        RandomStream::seeded(0x5343_5249_5054_1444)
    }
}

impl Default for ScriptState {
    fn default() -> Self {
        Self {
            global_event_targets: Default::default(),
            global_flags: Default::default(),
            country_flags: Default::default(),
            province_flags: Default::default(),
            country_modifiers: Default::default(),
            province_modifiers: Default::default(),
            fired_unique_events: Default::default(),
            enacted_decisions: Default::default(),
            pending_events: vec![],
            scheduled_events: vec![],
            next_event_instance_id: 1,
            next_scheduled_seq: 1,
            rng: Self::default_rng(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}",self.error_code())]
pub enum ScriptError {
    InvalidScope,
    UnknownDecision,
    UnknownEvent,
    UnknownWidget,
    Unavailable,
    InvalidOption,
    StepLimit,
    InvalidDate,
}

impl ScriptError {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::InvalidScope => "script.invalid_scope",
            Self::UnknownDecision => "script.unknown_decision",
            Self::UnknownEvent => "script.unknown_event",
            Self::UnknownWidget => "script.unknown_widget",
            Self::Unavailable => "script.unavailable",
            Self::InvalidOption => "script.invalid_option",
            Self::StepLimit => "script.step_limit",
            Self::InvalidDate => "script.invalid_date",
        }
    }
}
