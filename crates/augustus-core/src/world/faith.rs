// SPDX-License-Identifier: GPL-3.0-only

//! 信仰资源的私有国家运行态、只读视图、严格结构校验与开局历史回放。
//!
//! 本模块固定稀疏余额行、活跃焦点集合与修订号的表示和校验规则；月结、付费、
//! 收益与脚本写链由后续实现接入同一状态。

use std::collections::BTreeSet;
use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::script::{Evaluator, ScopeContext, TriBool};
use crate::{
    FaithFeatures, FaithResourceKind, FaithResourceRules, FaithSupportGap, FaithSupportStatus,
    FaithSwitchState, GameDate, ReligionRules, World,
};

/// 信仰资源读取或占位命令的稳定阻断码，对外统一使用 `faith.*` 前缀。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FaithBlock {
    #[error("unknown country")]
    UnknownCountry,
    #[error("faith resource is inactive for this country")]
    Inactive,
    #[error("unknown religion")]
    UnknownReligion,
    #[error("unknown fervor focus")]
    UnknownFocus,
    #[error("faith resource rule is unsupported or blocked")]
    UnsupportedRule,
    #[error("faith effect is unsupported")]
    UnsupportedEffect,
    #[error("faith condition is unknown")]
    UnknownCondition,
    #[error("faith condition is not satisfied")]
    ConditionFailed,
    #[error("insufficient faith resource")]
    Insufficient,
    #[error("faith quote is stale")]
    StaleQuote,
    #[error("faith focus already has the requested state")]
    AlreadySet,
    #[error("invalid faith scope")]
    InvalidScope,
    #[error("invalid faith value")]
    InvalidValue,
    #[error("faith arithmetic overflowed")]
    Overflow,
    #[error("invalid faith state")]
    InvalidState,
}

impl FaithBlock {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::UnknownCountry => "faith.unknown_country",
            Self::Inactive => "faith.inactive",
            Self::UnknownReligion => "faith.unknown_religion",
            Self::UnknownFocus => "faith.unknown_focus",
            Self::UnsupportedRule => "faith.unsupported_rule",
            Self::UnsupportedEffect => "faith.unsupported_effect",
            Self::UnknownCondition => "faith.unknown_condition",
            Self::ConditionFailed => "faith.condition_failed",
            Self::Insufficient => "faith.insufficient",
            Self::StaleQuote => "faith.stale_quote",
            Self::AlreadySet => "faith.already_set",
            Self::InvalidScope => "faith.invalid_scope",
            Self::InvalidValue => "faith.invalid_value",
            Self::Overflow => "faith.overflow",
            Self::InvalidState => "faith.invalid_state",
        }
    }
}

/// 余额的单一绝对真值行；无行时按资格取声明默认值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaithBalance {
    kind: FaithResourceKind,
    micro: i64,
}

impl FaithBalance {
    pub const fn new(kind: FaithResourceKind, micro: i64) -> Self {
        Self { kind, micro }
    }

    pub const fn kind(self) -> FaithResourceKind {
        self.kind
    }

    pub const fn micro(self) -> i64 {
        self.micro
    }
}

/// 国家私有信仰状态；三个字段均为持久事实，当前版本缺一不可。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FaithResourceState {
    revision: u64,
    balance: Option<FaithBalance>,
    active_foci: BTreeSet<String>,
}

impl FaithResourceState {
    pub fn new(
        revision: u64,
        balance: Option<FaithBalance>,
        active_foci: BTreeSet<String>,
    ) -> Self {
        Self {
            revision,
            balance,
            active_foci,
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn balance(&self) -> Option<FaithBalance> {
        self.balance
    }

    pub fn active_foci(&self) -> &BTreeSet<String> {
        &self.active_foci
    }

    /// 语义为空且修订号为零的规范空壳，迁移与旧档恢复只会产生这种形状。
    pub fn is_empty(&self) -> bool {
        self.revision == 0 && self.balance.is_none() && self.active_foci.is_empty()
    }

    /// 是否携带需要资格的余额或焦点事实。
    pub fn has_content(&self) -> bool {
        self.balance.is_some() || !self.active_foci.is_empty()
    }
}

struct UniqueFocusSet(BTreeSet<String>);

impl<'de> Deserialize<'de> for UniqueFocusSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FocusVisitor;

        impl<'de> Visitor<'de> for FocusVisitor {
            type Value = UniqueFocusSet;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a list of unique focus names")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut set = BTreeSet::new();
                while let Some(id) = access.next_element::<String>()? {
                    if !set.insert(id) {
                        return Err(de::Error::custom("duplicate focus identifier"));
                    }
                }
                Ok(UniqueFocusSet(set))
            }
        }

        deserializer.deserialize_seq(FocusVisitor)
    }
}

impl<'de> Deserialize<'de> for FaithResourceState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        const FIELDS: &[&str] = &["revision", "balance", "active_foci"];
        struct StateVisitor;

        impl<'de> Visitor<'de> for StateVisitor {
            type Value = FaithResourceState;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a faith resource state object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut revision: Option<u64> = None;
                let mut balance: Option<Option<FaithBalance>> = None;
                let mut active_foci: Option<BTreeSet<String>> = None;
                while let Some(key) = access.next_key::<String>()? {
                    match key.as_str() {
                        "revision" => {
                            if revision.is_some() {
                                return Err(de::Error::duplicate_field("revision"));
                            }
                            revision = Some(access.next_value()?);
                        }
                        "balance" => {
                            if balance.is_some() {
                                return Err(de::Error::duplicate_field("balance"));
                            }
                            balance = Some(access.next_value::<Option<FaithBalance>>()?);
                        }
                        "active_foci" => {
                            if active_foci.is_some() {
                                return Err(de::Error::duplicate_field("active_foci"));
                            }
                            let UniqueFocusSet(set) = access.next_value()?;
                            active_foci = Some(set);
                        }
                        other => return Err(de::Error::unknown_field(other, FIELDS)),
                    }
                }
                Ok(FaithResourceState {
                    revision: revision.ok_or_else(|| de::Error::missing_field("revision"))?,
                    balance: balance.ok_or_else(|| de::Error::missing_field("balance"))?,
                    active_foci: active_foci
                        .ok_or_else(|| de::Error::missing_field("active_foci"))?,
                })
            }
        }

        deserializer.deserialize_struct("FaithResourceState", FIELDS, StateVisitor)
    }
}

/// 余额真值的来源：声明默认值或已持久化的绝对值行。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithBalanceSource {
    Default,
    Stored,
}

/// 单个国家单个资源在权威世界中的只读视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FaithBalanceView {
    pub country: String,
    pub kind: FaithResourceKind,
    pub religion: String,
    pub value_micro: i64,
    pub min_micro: i64,
    pub max_micro: i64,
    pub default_micro: i64,
    pub source: FaithBalanceSource,
    pub revision: u64,
    pub active_foci: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<FaithSupportGap>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum FaithStateError {
    #[error("country is inactive for faith resources")]
    InactiveState,
    #[error("unknown religion `{0}`")]
    UnknownReligion(String),
    #[error("faith resource rule is unsupported")]
    UnsupportedRule,
    #[error("balance kind {found:?} does not match active resource {expected:?}")]
    BalanceKindMismatch {
        expected: FaithResourceKind,
        found: FaithResourceKind,
    },
    #[error("balance {micro} micro is out of bounds for {kind:?}")]
    BalanceOutOfBounds { kind: FaithResourceKind, micro: i64 },
    #[error("balance {micro} micro for {kind:?} duplicates the declared default")]
    RedundantDefaultBalance { kind: FaithResourceKind, micro: i64 },
    #[error("active fervor foci require the fervor resource")]
    FociWithoutFervor,
    #[error("unknown focus `{0}`")]
    UnknownFocus(String),
    #[error("unsupported focus `{0}`")]
    UnsupportedFocus(String),
    #[error("focus `{0}` gate is not satisfied")]
    FocusGateFailed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ValidBounds {
    min: i64,
    max: i64,
    default: i64,
}

fn valid_bounds(rules: &FaithResourceRules, kind: FaithResourceKind) -> Option<ValidBounds> {
    let bounds = rules.bounds(kind);
    let min = bounds.min_micro;
    let max = bounds.max_micro?;
    let default = bounds.default_micro?;
    if min > max || default < min || default > max {
        return None;
    }
    Some(ValidBounds { min, max, default })
}

struct ResolvedFaith<'a> {
    religion: String,
    feature: &'a FaithFeatures,
    bounds: ValidBounds,
}

impl World {
    /// 读取一个国家某项信仰资源的权威余额视图；不创建行、不改变状态、不增加修订号。
    pub fn faith_resource(
        &self,
        tag: &str,
        kind: FaithResourceKind,
    ) -> Result<FaithBalanceView, FaithBlock> {
        let resolved = self.resolve_faith_resource(tag, kind)?;
        let state = &self.country(tag).expect("resolved country").faith_resources;
        let (value_micro, source) = match state.balance {
            Some(balance) => {
                if balance.kind != kind
                    || balance.micro < resolved.bounds.min
                    || balance.micro > resolved.bounds.max
                    || balance.micro == resolved.bounds.default
                {
                    return Err(FaithBlock::InvalidState);
                }
                (balance.micro, FaithBalanceSource::Stored)
            }
            None => (resolved.bounds.default, FaithBalanceSource::Default),
        };
        if !state.active_foci.is_empty() {
            if kind != FaithResourceKind::Fervor {
                return Err(FaithBlock::InvalidState);
            }
            for id in &state.active_foci {
                match self.script_catalog.faith_rules.foci.get(id) {
                    Some(focus) if focus.is_action_supported() && !focus.potential_false => {}
                    _ => return Err(FaithBlock::InvalidState),
                }
            }
        }
        Ok(FaithBalanceView {
            country: tag.to_owned(),
            kind,
            religion: resolved.religion,
            value_micro,
            min_micro: resolved.bounds.min,
            max_micro: resolved.bounds.max,
            default_micro: resolved.bounds.default,
            source,
            revision: state.revision,
            active_foci: state.active_foci.clone(),
            gaps: resolved.feature.support.gaps.clone(),
        })
    }

    /// 只读查看某国的信仰私有状态；未知国家返回 `None`。
    pub fn faith_resources(&self, tag: &str) -> Option<&FaithResourceState> {
        self.country(tag).map(crate::Country::faith_resources)
    }

    fn resolve_faith_resource(
        &self,
        tag: &str,
        kind: FaithResourceKind,
    ) -> Result<ResolvedFaith<'_>, FaithBlock> {
        let country = self.country(tag).ok_or(FaithBlock::UnknownCountry)?;
        if !self.is_playable_country(tag) {
            return Err(FaithBlock::Inactive);
        }
        let religion = country
            .religion
            .clone()
            .filter(|religion| !religion.is_empty())
            .ok_or(FaithBlock::Inactive)?;
        let rules = &self.script_catalog.faith_rules;
        let Some(feature) = rules.feature(&religion) else {
            if rules.features.is_empty() || self.religion_rules.faiths.contains_key(&religion) {
                return Err(FaithBlock::Inactive);
            }
            return Err(FaithBlock::UnknownReligion);
        };
        if feature.has_switch_conflict() {
            return Err(FaithBlock::UnsupportedRule);
        }
        match feature.switch_state(kind) {
            FaithSwitchState::Yes => {}
            FaithSwitchState::Missing | FaithSwitchState::No => return Err(FaithBlock::Inactive),
            FaithSwitchState::Invalid => return Err(FaithBlock::UnsupportedRule),
        }
        if feature.active_resource() != Some(kind) {
            return Err(FaithBlock::UnsupportedRule);
        }
        if !self.enabled_religions.contains(&religion) {
            return Err(FaithBlock::Inactive);
        }
        if feature.support.status == FaithSupportStatus::Blocked {
            return Err(FaithBlock::UnsupportedRule);
        }
        let bounds = valid_bounds(rules, kind).ok_or(FaithBlock::UnsupportedRule)?;
        Ok(ResolvedFaith {
            religion,
            feature,
            bounds,
        })
    }

    /// 对最终世界中的一国私有信仰状态执行严格校验；存档恢复与同步候选校验共用。
    pub(crate) fn validate_faith_state_at(
        &self,
        tag: &str,
        state: &FaithResourceState,
        date: GameDate,
    ) -> Result<(), FaithStateError> {
        let country = self.country(tag).ok_or(FaithStateError::InactiveState)?;
        let rules = &self.script_catalog.faith_rules;
        let religion = country.religion.as_deref().filter(|id| !id.is_empty());
        let enabled = religion.is_some_and(|id| self.enabled_religions.contains(id));
        let playable = self.is_playable_country(tag);
        validate_faith_shape(rules, religion, enabled, playable, state)?;
        if !state.active_foci.is_empty() {
            let eval = Evaluator::new(self, date, None);
            let scope = ScopeContext::country(tag);
            for id in &state.active_foci {
                let Some(focus) = rules.foci.get(id) else {
                    return Err(FaithStateError::UnknownFocus(id.clone()));
                };
                if eval.eval_tri(&scope, &focus.potential) != TriBool::True
                    || eval.eval_tri(&scope, &focus.trigger) != TriBool::True
                {
                    return Err(FaithStateError::FocusGateFailed(id.clone()));
                }
            }
        }
        Ok(())
    }

    /// 按真实历史记录安装开局信仰状态：`revision = 0`，不发事件、不执行取得钩子。
    ///
    /// 调用者必须先完成最终国教、启用集合与领土索引的装配；旧存档不经过这里。
    /// 未知或未支持的历史项保守忽略并返回诊断，交由权威席位或后续规则接入。
    pub fn install_opening_faith_history(
        &mut self,
        tag: &str,
        ops: &[FaithHistoryOp],
    ) -> Result<Vec<FaithHistoryIssue>, FaithBlock> {
        if self.country(tag).is_none() {
            return Err(FaithBlock::UnknownCountry);
        }
        let rules = self.script_catalog.faith_rules.clone();
        let religion_rules = self.religion_rules.clone();
        let mut issues = Vec::new();
        let mut current_religion: Option<String> = None;
        let mut kind: Option<FaithResourceKind> = None;
        let mut balance: Option<FaithBalance> = None;

        for op in ops {
            match op {
                FaithHistoryOp::SetReligion(religion) => {
                    if current_religion.as_deref() == Some(religion.as_str()) {
                        continue;
                    }
                    current_religion = Some(religion.clone());
                    kind = replay_resource_kind(&rules, &religion_rules, religion, &mut issues);
                    balance = None;
                }
                FaithHistoryOp::RulerChanged => {
                    let Some(current_kind) = kind else {
                        continue;
                    };
                    let Some(bounds) = valid_bounds(&rules, current_kind) else {
                        continue;
                    };
                    match current_kind {
                        FaithResourceKind::Piety => {
                            let current = balance.map_or(bounds.default, |row| row.micro);
                            if balance.is_none() && current == bounds.default {
                                continue;
                            }
                            match rules.params.piety.ruler_keep_ratio_micro {
                                Some(ratio) if ratio >= 0 => {
                                    let scaled = round_half_away(
                                        i128::from(current) * i128::from(ratio),
                                        1_000_000,
                                    );
                                    let clamped = scaled
                                        .clamp(i128::from(bounds.min), i128::from(bounds.max))
                                        as i64;
                                    balance = (clamped != bounds.default)
                                        .then_some(FaithBalance::new(current_kind, clamped));
                                }
                                Some(_) => issues.push(FaithHistoryIssue::new(
                                    FaithHistoryIssueCode::InvalidParameter,
                                    Some("PIETY_PERCENTAGE_AT_NEW_RULER".into()),
                                )),
                                None => {
                                    if balance.is_some() {
                                        issues.push(FaithHistoryIssue::new(
                                            FaithHistoryIssueCode::MissingParameter,
                                            Some("PIETY_PERCENTAGE_AT_NEW_RULER".into()),
                                        ));
                                    }
                                }
                            }
                        }
                        FaithResourceKind::Karma => {
                            let Some(row) = balance else {
                                continue;
                            };
                            match rules.params.karma.restore_on_ruler_death_micro {
                                Some(restore) if restore >= 0 => {
                                    let moved = if row.micro > 0 {
                                        (i128::from(row.micro) - i128::from(restore)).max(0)
                                    } else if row.micro < 0 {
                                        (i128::from(row.micro) + i128::from(restore)).min(0)
                                    } else {
                                        0
                                    };
                                    let clamped = moved
                                        .clamp(i128::from(bounds.min), i128::from(bounds.max))
                                        as i64;
                                    balance = (clamped != bounds.default)
                                        .then_some(FaithBalance::new(current_kind, clamped));
                                }
                                Some(_) => issues.push(FaithHistoryIssue::new(
                                    FaithHistoryIssueCode::InvalidParameter,
                                    Some("KARMA_RESTORE_ON_RULER_DEATH".into()),
                                )),
                                None => issues.push(FaithHistoryIssue::new(
                                    FaithHistoryIssueCode::MissingParameter,
                                    Some("KARMA_RESTORE_ON_RULER_DEATH".into()),
                                )),
                            }
                        }
                        FaithResourceKind::Harmony | FaithResourceKind::Fervor => {}
                    }
                }
                FaithHistoryOp::Adjust {
                    kind: adjust,
                    delta_micro,
                } => match kind {
                    Some(current_kind) if current_kind == *adjust => {
                        let Some(bounds) = valid_bounds(&rules, current_kind) else {
                            issues.push(FaithHistoryIssue::new(
                                FaithHistoryIssueCode::UnsupportedResource,
                                Some(current_kind.as_str().into()),
                            ));
                            continue;
                        };
                        let current = balance.map_or(bounds.default, |row| row.micro);
                        match current.checked_add(*delta_micro) {
                            Some(sum) => {
                                let clamped = sum.clamp(bounds.min, bounds.max);
                                balance = (clamped != bounds.default)
                                    .then_some(FaithBalance::new(current_kind, clamped));
                            }
                            None => issues.push(FaithHistoryIssue::new(
                                FaithHistoryIssueCode::Overflow,
                                Some(current_kind.as_str().into()),
                            )),
                        }
                    }
                    _ => issues.push(FaithHistoryIssue::new(
                        FaithHistoryIssueCode::MismatchedResource,
                        Some(adjust.as_str().into()),
                    )),
                },
            }
        }

        let final_religion = self
            .country(tag)
            .and_then(|country| country.religion.clone())
            .filter(|id| !id.is_empty());
        let mut state = FaithResourceState::new(0, balance, BTreeSet::new());
        if final_religion != current_religion {
            if final_religion.is_some() || current_religion.is_some() || state.has_content() {
                issues.push(FaithHistoryIssue::new(
                    FaithHistoryIssueCode::FinalReligionMismatch,
                    current_religion,
                ));
            }
            state = FaithResourceState::default();
        } else if state.has_content() {
            let enabled = final_religion
                .as_deref()
                .is_some_and(|religion| self.enabled_religions.contains(religion));
            let playable = self.is_playable_country(tag);
            if let Err(_error) =
                validate_faith_shape(&rules, final_religion.as_deref(), enabled, playable, &state)
            {
                issues.push(FaithHistoryIssue::new(
                    FaithHistoryIssueCode::IneligibleCountry,
                    final_religion.clone(),
                ));
                state = FaithResourceState::default();
            }
        }
        if let Some(country) = self.country_mut(tag) {
            country.faith_resources = state;
        }
        Ok(issues)
    }
}

fn replay_resource_kind(
    rules: &FaithResourceRules,
    religion_rules: &ReligionRules,
    religion: &str,
    issues: &mut Vec<FaithHistoryIssue>,
) -> Option<FaithResourceKind> {
    let Some(feature) = rules.feature(religion) else {
        if !religion_rules.faiths.contains_key(religion) && !rules.features.is_empty() {
            issues.push(FaithHistoryIssue::new(
                FaithHistoryIssueCode::UnknownReligion,
                Some(religion.to_owned()),
            ));
        }
        return None;
    };
    if feature.has_switch_conflict() {
        issues.push(FaithHistoryIssue::new(
            FaithHistoryIssueCode::UnsupportedResource,
            Some(religion.to_owned()),
        ));
        return None;
    }
    let kind = feature.active_resource()?;
    if feature.support.status == FaithSupportStatus::Blocked || valid_bounds(rules, kind).is_none()
    {
        issues.push(FaithHistoryIssue::new(
            FaithHistoryIssueCode::UnsupportedResource,
            Some(format!("{religion}:{}", kind.as_str())),
        ));
        return None;
    }
    Some(kind)
}

fn validate_faith_shape(
    rules: &FaithResourceRules,
    religion: Option<&str>,
    enabled: bool,
    playable: bool,
    state: &FaithResourceState,
) -> Result<(), FaithStateError> {
    if state.balance.is_none() && state.active_foci.is_empty() {
        return Ok(());
    }
    let religion = religion
        .filter(|id| !id.is_empty())
        .ok_or(FaithStateError::InactiveState)?;
    if !playable || !enabled {
        return Err(FaithStateError::InactiveState);
    }
    let feature = rules
        .feature(religion)
        .ok_or_else(|| FaithStateError::UnknownReligion(religion.to_owned()))?;
    if feature.has_switch_conflict() {
        return Err(FaithStateError::UnsupportedRule);
    }
    let kind = feature
        .active_resource()
        .ok_or(FaithStateError::InactiveState)?;
    if feature.support.status == FaithSupportStatus::Blocked {
        return Err(FaithStateError::UnsupportedRule);
    }
    let bounds = valid_bounds(rules, kind).ok_or(FaithStateError::UnsupportedRule)?;
    if let Some(balance) = &state.balance {
        if balance.kind != kind {
            return Err(FaithStateError::BalanceKindMismatch {
                expected: kind,
                found: balance.kind,
            });
        }
        if balance.micro < bounds.min || balance.micro > bounds.max {
            return Err(FaithStateError::BalanceOutOfBounds {
                kind,
                micro: balance.micro,
            });
        }
        if balance.micro == bounds.default {
            return Err(FaithStateError::RedundantDefaultBalance {
                kind,
                micro: balance.micro,
            });
        }
    }
    if !state.active_foci.is_empty() {
        if kind != FaithResourceKind::Fervor {
            return Err(FaithStateError::FociWithoutFervor);
        }
        for id in &state.active_foci {
            let Some(focus) = rules.foci.get(id) else {
                return Err(FaithStateError::UnknownFocus(id.clone()));
            };
            if !focus.is_action_supported() || focus.potential_false {
                return Err(FaithStateError::UnsupportedFocus(id.clone()));
            }
        }
    }
    Ok(())
}

fn round_half_away(numerator: i128, denominator: i128) -> i128 {
    if denominator == 0 {
        return numerator;
    }
    let negative = (numerator < 0) != (denominator < 0);
    let numerator = numerator.abs();
    let denominator = denominator.abs();
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    let magnitude = if remainder * 2 >= denominator {
        quotient + 1
    } else {
        quotient
    };
    if negative { -magnitude } else { magnitude }
}

/// 历史回放中的可证事实：改教、实际在位者变化与资源增减。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaithHistoryOp {
    SetReligion(String),
    RulerChanged,
    Adjust {
        kind: FaithResourceKind,
        delta_micro: i64,
    },
}

/// 开局历史回放中保守跳过或未能安装的缺口码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithHistoryIssueCode {
    UnknownReligion,
    UnsupportedResource,
    MismatchedResource,
    MissingParameter,
    InvalidParameter,
    Overflow,
    FinalReligionMismatch,
    IneligibleCountry,
}

/// 一条可定位的开局历史诊断；不进入存档、网络或指纹。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithHistoryIssue {
    pub code: FaithHistoryIssueCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl FaithHistoryIssue {
    pub fn new(code: FaithHistoryIssueCode, key: Option<String>) -> Self {
        Self { code, key }
    }
}

impl fmt::Display for FaithHistoryIssue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            FaithHistoryIssueCode::UnknownReligion => write!(
                formatter,
                "unknown religion `{}`",
                self.key.as_deref().unwrap_or("")
            ),
            FaithHistoryIssueCode::UnsupportedResource => write!(
                formatter,
                "unsupported resource `{}`",
                self.key.as_deref().unwrap_or("")
            ),
            FaithHistoryIssueCode::MismatchedResource => write!(
                formatter,
                "resource adjustment `{}` does not match current religion",
                self.key.as_deref().unwrap_or("")
            ),
            FaithHistoryIssueCode::MissingParameter => write!(
                formatter,
                "missing parameter `{}`",
                self.key.as_deref().unwrap_or("")
            ),
            FaithHistoryIssueCode::InvalidParameter => write!(
                formatter,
                "invalid parameter `{}`",
                self.key.as_deref().unwrap_or("")
            ),
            FaithHistoryIssueCode::Overflow => formatter.write_str("resource arithmetic overflow"),
            FaithHistoryIssueCode::FinalReligionMismatch => {
                formatter.write_str("historical religion does not match final country religion")
            }
            FaithHistoryIssueCode::IneligibleCountry => {
                formatter.write_str("faith state not installed because country is not eligible")
            }
        }
    }
}
