// SPDX-License-Identifier: GPL-3.0-only

use crate::script::{EffectStmt, TriggerExpr};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Serialize)]
pub struct MissionCatalog {
    pub files: usize,
    pub series: Vec<MissionSeriesDef>,
    pub missions: BTreeMap<String, MissionDef>,
}

#[derive(Debug, Serialize)]
pub struct MissionSeriesDef {
    pub id: String,
    pub slot: u8,
    pub generic: bool,
    pub ai: bool,
    pub has_country_shield: bool,
    pub potential: TriggerExpr,
    pub mission_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct MissionDef {
    pub id: String,
    pub series_id: String,
    pub slot: u8,
    pub position: u16,
    pub art_key: String,
    pub required_missions: Vec<String>,
    pub provinces_to_highlight: Option<TriggerExpr>,
    pub trigger: TriggerExpr,
    pub effect: Vec<EffectStmt>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MissionState {
    pub completed: BTreeMap<String, BTreeSet<String>>,
}
impl MissionState {
    pub fn is_empty(&self) -> bool {
        self.completed.is_empty()
    }
    pub fn contains(&self, tag: &str, id: &str) -> bool {
        self.completed.get(tag).is_some_and(|ids| ids.contains(id))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissionStatus {
    Completed,
    Available,
    Locked(MissionLock),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissionLock {
    Prerequisite,
    Condition,
    Blocked,
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct MissionNode<'a> {
    pub mission_id: &'a str,
    pub slot: u8,
    pub position: u16,
    pub ai: bool,
    pub status: MissionStatus,
    pub required_missions: &'a [String],
}
