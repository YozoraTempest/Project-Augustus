// SPDX-License-Identifier: GPL-3.0-only

//! 议会声明与国家私有状态。结构候选不能据此直接执行。

use crate::{
    GameDate, ModifierKey, ModifierValue, Money,
    script::{EffectStmt, ScriptSupportGap, TriggerExpr},
};
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod debate;
pub use debate::*;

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
    /// 让步实际调用的价格条件，供报价区分抵消后同价的不同情形。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub price_conditions: BTreeMap<String, TriggerExpr>,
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
    pub hook_mechanics: BTreeSet<String>,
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ParliamentState {
    pub revision: u64,
    pub seats: BTreeSet<u32>,
    pub phase: ParliamentPhase,
}

impl<'de> Deserialize<'de> for ParliamentState {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Struct derives also accept positional arrays. A saved row must be a named object.
        struct Row;
        impl<'de> Visitor<'de> for Row {
            type Value = ParliamentState;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("parliament state object")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Fields {
                    revision: u64,
                    #[serde(deserialize_with = "unique_seats")]
                    seats: BTreeSet<u32>,
                    phase: ParliamentPhase,
                }
                let Fields {
                    revision,
                    seats,
                    phase,
                } = Fields::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(ParliamentState {
                    revision,
                    seats,
                    phase,
                })
            }
        }
        d.deserialize_map(Row)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ParliamentPhase {
    #[default]
    Idle,
    Offered {
        drawn_on: GameDate,
        issues: Vec<String>,
    },
    Debating {
        issue_id: String,
        started_on: GameDate,
        #[serde(deserialize_with = "unique_votes")]
        votes: BTreeMap<u32, SeatVote>,
    },
    Enacted {
        issue_id: String,
        passed_on: GameDate,
        until: GameDate,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SeatVote {
    Backing,
    Opposed {
        #[serde(deserialize_with = "Deserialize::deserialize")]
        bribe_id: Option<String>,
    },
}

fn unique_seats<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeSet<u32>, D::Error> {
    struct Seats;
    impl<'de> Visitor<'de> for Seats {
        type Value = BTreeSet<u32>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("unique parliament seats")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut seats = BTreeSet::new();
            while let Some(id) = seq.next_element()? {
                if !seats.insert(id) {
                    return Err(de::Error::custom("duplicate seat"));
                }
            }
            Ok(seats)
        }
    }
    d.deserialize_seq(Seats)
}

fn unique_votes<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<u32, SeatVote>, D::Error> {
    struct Votes;
    impl<'de> Visitor<'de> for Votes {
        type Value = BTreeMap<u32, SeatVote>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("one vote per seat")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut votes = BTreeMap::new();
            while let Some((id, vote)) = map.next_entry()? {
                if votes.insert(id, vote).is_some() {
                    return Err(de::Error::custom("duplicate vote"));
                }
            }
            Ok(votes)
        }
    }
    d.deserialize_map(Votes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParliamentBlock {
    Ineligible,
    Unknown,
    UnsupportedSpecial,
    Subject,
    InvalidSeat,
    InvalidRevision,
    InvalidIssue,
    InvalidVote,
    InvalidDate,
}
pub type ParliamentStatus = Result<(), ParliamentBlock>;
