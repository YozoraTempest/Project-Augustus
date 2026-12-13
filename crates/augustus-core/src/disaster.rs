// SPDX-License-Identifier: GPL-3.0-only

//! Disaster definitions, per-country progress and the deterministic random stream.

use std::collections::BTreeMap;

use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};

use crate::{GameDate, ModifierKey, ModifierValue, script::TriggerExpr};

/// Seed of the disaster random stream, matching the engine default.
const DEFAULT_RNG_STATE: u64 = 0xA5A5_1444_8D9B_994B;

/// One additive monthly progress rule of a disaster.
#[derive(Debug, Clone, Serialize)]
pub struct DisasterProgressRule {
    pub monthly_milli: i32,
    pub trigger: TriggerExpr,
}

/// One disaster with its brewing and active lifecycle data.
#[derive(Debug, Clone, Serialize)]
pub struct DisasterDef {
    pub id: String,
    pub potential: TriggerExpr,
    pub can_start: TriggerExpr,
    pub can_stop: TriggerExpr,
    pub progress: Vec<DisasterProgressRule>,
    pub down_progress: Vec<DisasterProgressRule>,
    pub can_end: TriggerExpr,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub on_start_event: Option<String>,
    pub on_end_event: Option<String>,
    pub on_start_effect: Vec<crate::script::EffectStmt>,
    pub on_progress_effect: Vec<crate::script::EffectStmt>,
    pub monthly_events: Vec<String>,
    pub monthly_random_events: Vec<(u32, Option<String>)>,
    pub ended_by_rebel_break: bool,
    pub stability_hit_on_war: bool,
}

/// Static disaster rules loaded from content.
#[derive(Debug, Clone, Default, Serialize)]
pub struct DisasterRules {
    pub definitions: Vec<DisasterDef>,
}

/// A disaster that is currently active for one country.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveDisaster {
    pub id: String,
    pub started_on: GameDate,
}

/// Disaster progress and active disasters per country, plus the disaster RNG.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisasterState {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub progress: BTreeMap<String, BTreeMap<String, u32>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub active: BTreeMap<String, ActiveDisaster>,
    pub rng: RandomStream,
}

impl Default for DisasterState {
    fn default() -> Self {
        Self {
            progress: BTreeMap::new(),
            active: BTreeMap::new(),
            rng: RandomStream::seeded(0x4449_5341_5354_1444),
        }
    }
}
impl DisasterState {
    /// True when the disaster state carries nothing to persist.
    pub fn is_empty(&self) -> bool {
        self.progress.is_empty()
            && self.active.is_empty()
            && self.rng.state() == DEFAULT_RNG_STATE
            && self.rng.count() == 0
    }
}
