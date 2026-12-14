// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
pub struct DisasterProgressRule {
    pub monthly_milli: i32,
    pub trigger: crate::script::TriggerExpr,
}

#[derive(Debug, Clone, Serialize)]
pub struct DisasterDef {
    pub id: String,
    pub potential: crate::script::TriggerExpr,
    pub can_start: crate::script::TriggerExpr,
    pub can_stop: crate::script::TriggerExpr,
    pub progress: Vec<DisasterProgressRule>,
    pub down_progress: Vec<DisasterProgressRule>,
    pub can_end: crate::script::TriggerExpr,
    pub modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub on_start_event: Option<String>,
    pub on_end_event: Option<String>,
    pub on_start_effect: Vec<crate::script::EffectStmt>,
    pub on_progress_effect: Vec<crate::script::EffectStmt>,
    pub monthly_events: Vec<String>,
    pub monthly_random_events: Vec<(u32, Option<String>)>,
    pub ended_by_rebel_break: bool,
    pub stability_hit_on_war: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DisasterRules {
    pub definitions: Vec<DisasterDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveDisaster {
    pub id: String,
    pub started_on: crate::GameDate,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DisasterState {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub progress: BTreeMap<String, BTreeMap<String, u32>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub active: BTreeMap<String, ActiveDisaster>,
    #[serde(default)]
    pub rng: augustus_engine::rng::RandomStream,
}
