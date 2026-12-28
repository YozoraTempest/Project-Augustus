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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PriceChange {
    pub delta: crate::Money,
    pub expires_on: Option<GameDate>,
}

/// 以国家标签排序的脚本状态，与军团表共用增删行和快照分离机制。
pub type CountryRows<T> = crate::world::rows::PagedRows<String, T>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptState {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub price_changes: BTreeMap<String, BTreeMap<String, PriceChange>>,
    #[serde(default, skip_serializing_if = "CountryRows::is_empty")]
    pub country_variables: CountryRows<BTreeMap<String, i64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub province_variables: BTreeMap<u32, BTreeMap<String, i64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub global_event_targets: BTreeMap<String, ScopeTarget>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub global_flags: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub global_flag_dates: BTreeMap<String, GameDate>,
    #[serde(default, skip_serializing_if = "CountryRows::is_empty")]
    pub country_flag_dates: CountryRows<BTreeMap<String, GameDate>>,
    #[serde(default, skip_serializing_if = "CountryRows::is_empty")]
    pub country_flags: CountryRows<BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub province_flags: BTreeMap<u32, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub country_modifiers: BTreeMap<String, Vec<TimedModifier>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub province_modifiers: BTreeMap<u32, Vec<TimedModifier>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub fired_unique_events: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "CountryRows::is_empty")]
    pub enacted_decisions: CountryRows<BTreeSet<String>>,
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

impl ScriptState {
    pub(super) fn has_country_flag(&self, tag: &str, flag: &str) -> bool {
        self.country_flags
            .get(tag)
            .is_some_and(|flags| flags.contains(flag))
    }

    pub fn variable(&self, scope: &ScopeTarget, name: &str) -> i64 {
        match scope {
            ScopeTarget::Country(tag) => self.country_variables.get(tag),
            ScopeTarget::Province(id) => self.province_variables.get(id),
        }
        .and_then(|vars| vars.get(name))
        .copied()
        .unwrap_or(0)
    }

    pub(crate) fn operand(&self, scope: &ScopeTarget, value: &super::VariableOperand) -> i64 {
        match value {
            super::VariableOperand::Literal(n) => *n,
            super::VariableOperand::Named(name) => self.variable(scope, name),
        }
    }

    pub(crate) fn update_variable(
        &mut self,
        scope: &ScopeTarget,
        name: &str,
        op: super::VariableOp,
        value: &super::VariableOperand,
    ) {
        use super::VariableOp::*;
        let a = i128::from(self.variable(scope, name));
        let b = i128::from(self.operand(scope, value));
        let n = match op {
            Set => b,
            Change => a + b,
            Subtract => a - b,
            Multiply => a * b / 1000,
            Divide if b == 0 => return,
            Divide => a * 1000 / b,
        }
        .clamp(i64::MIN.into(), i64::MAX.into()) as i64;
        if n != 0 {
            let vars = match scope {
                ScopeTarget::Country(tag) => self.country_variables.row(tag),
                ScopeTarget::Province(id) => self.province_variables.entry(*id).or_default(),
            };
            vars.insert(name.into(), n);
            return;
        }
        let vars = match scope {
            ScopeTarget::Country(tag) => self.country_variables.get_mut(tag),
            ScopeTarget::Province(id) => self.province_variables.get_mut(id),
        };
        if let Some(vars) = vars {
            vars.remove(name);
            if vars.is_empty() {
                match scope {
                    ScopeTarget::Country(tag) => {
                        self.country_variables.remove(tag);
                    }
                    ScopeTarget::Province(id) => {
                        self.province_variables.remove(id);
                    }
                }
            }
        }
    }
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct ProvinceGeography {
    pub area: Option<String>,
    pub region: Option<String>,
    pub superregion: Option<String>,
    pub continent: Option<String>,
    pub terrain: Option<String>,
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
            price_changes: Default::default(),
            country_variables: Default::default(),
            province_variables: Default::default(),
            global_event_targets: Default::default(),
            global_flags: Default::default(),
            global_flag_dates: Default::default(),
            country_flags: Default::default(),
            country_flag_dates: Default::default(),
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
    Government(crate::GovernmentError),
    Mechanic(crate::world::MechanicBlock),
    Faith(crate::FaithBlock),
    Policy(crate::PolicyBlock),
    Debate(crate::DebateBlock),
    Parliament(crate::ParliamentActionBlock),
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
            Self::Government(error) => error.error_code(),
            Self::Mechanic(block) => block.error_code(),
            Self::Faith(block) => block.error_code(),
            Self::Policy(block) => block.error_code(),
            Self::Debate(block) => block.error_code(),
            Self::Parliament(block) => block.error_code(),
        }
    }
}

impl From<crate::GovernmentError> for ScriptError {
    fn from(error: crate::GovernmentError) -> Self {
        Self::Government(error)
    }
}

impl From<crate::GovernmentReformBlock> for ScriptError {
    fn from(block: crate::GovernmentReformBlock) -> Self {
        Self::Government(crate::GovernmentError::from(block))
    }
}

impl From<crate::world::MechanicError> for ScriptError {
    fn from(error: crate::world::MechanicError) -> Self {
        Self::Mechanic(error.block())
    }
}

impl From<crate::FaithBlock> for ScriptError {
    fn from(error: crate::FaithBlock) -> Self {
        Self::Faith(error)
    }
}

impl From<crate::PolicyBlock> for ScriptError {
    fn from(block: crate::PolicyBlock) -> Self {
        Self::Policy(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn country_rows_keep_tag_order_and_isolate_snapshot_writes() {
        let expected: BTreeMap<_, _> = (0..33).map(|n| (format!("C{n:02}"), n)).collect();
        let mut rows = CountryRows::default();
        assert_eq!(rows.get("C00"), None);
        for (tag, &value) in expected.iter().rev().step_by(2) {
            rows.insert(tag.clone(), value);
        }
        for (tag, &value) in expected.iter().skip(1).step_by(2) {
            *rows.row(tag) = value;
        }
        assert!(rows.iter().eq(expected.iter()));

        let snapshot = rows.clone();
        *rows.get_mut("C16").unwrap() = 99;
        rows.insert("C32".into(), 100);
        for tag in expected
            .keys()
            .filter(|tag| !matches!(tag.as_str(), "C16" | "C32"))
        {
            rows.remove(tag);
        }
        rows.remove("C00");
        assert!(rows.keys().map(String::as_str).eq(["C16", "C32"]));
        assert!(rows.values().copied().eq([99, 100]));
        rows.remove("C16");
        rows.remove("C32");
        assert!(rows.is_empty());
        assert_eq!(rows.get_mut("C00"), None);
        *rows.row("C17") = 8;
        assert_eq!(rows["C17"], 8);
        assert!(snapshot.iter().eq(expected.iter()));
    }

    #[test]
    fn country_rows_save_as_a_sorted_map() {
        let expected: BTreeMap<_, _> = (0..24).map(|n| (format!("C{n:02}"), vec![n])).collect();
        let old_save = serde_json::to_vec(&expected).unwrap();
        let decoded: CountryRows<Vec<i32>> = serde_json::from_slice(&old_save).unwrap();
        assert!(decoded.iter().eq(expected.iter()));

        let mut rows = CountryRows::default();
        for (tag, value) in expected.into_iter().rev() {
            rows.insert(tag, value);
        }
        assert_eq!(serde_json::to_vec(&rows).unwrap(), old_save);
    }
}
