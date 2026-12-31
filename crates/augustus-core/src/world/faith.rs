// SPDX-License-Identifier: GPL-3.0-only

//! 信仰资源的私有国家运行态、只读视图、严格结构校验与开局历史回放。
//!
//! 本模块固定稀疏余额行、活跃焦点集合与修订号的表示和校验规则；月结、付费、
//! 收益与脚本写链由后续实现接入同一状态。

mod doom;
mod isolationism;
use isolationism::IsolationRecord;
pub use isolationism::Isolationism;
mod piety;

use piety::PietyLastUsed;
use std::collections::BTreeSet;
use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::events::{EventKind, EventSink, FervorFocusChangeReason, emit};
use crate::religion::resources::{
    DefenderOfFaithError as DefenderError, DefenderOfFaithRules, DefenderOfFaithState,
    DefenderOfFaithTerm, DefenderOfFaithTier,
};
use crate::script::{Evaluator, ScopeContext, TriBool};
use crate::{
    DirtyDomains, FaithFeatures, FaithIncomeCondition, FaithResourceKind, FaithResourceRules,
    FaithSupportGap, FaithSupportGapCode, FaithSupportStatus, FaithSwitchState, FervorExpectation,
    GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource,
    ModifierValue, Money, ReligionRules, World,
};

/// 信仰资源读取或占位命令的稳定阻断码，对外统一使用 `faith.*` 前缀。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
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

/// 国家私有的余额、焦点和虔诚行动日期。任期随持有人存放，独立按教派导出。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FaithResourceState {
    #[serde(skip_serializing_if = "Option::is_none")]
    doom_twelfths: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    isolation: Option<IsolationRecord>,
    revision: u64,
    balance: Option<FaithBalance>,
    active_foci: BTreeSet<String>,
    #[serde(skip_serializing_if = "PietyLastUsed::is_empty")]
    piety_last_used: PietyLastUsed,
    #[serde(skip)]
    defender_terms: Vec<DefenderOfFaithTerm>,
    #[serde(skip)]
    pub(super) propagation: Option<Box<super::religion::TradePropagationState>>,
}

impl FaithResourceState {
    pub fn new(
        revision: u64,
        balance: Option<FaithBalance>,
        active_foci: BTreeSet<String>,
    ) -> Self {
        Self {
            doom_twelfths: None,
            isolation: None,
            revision,
            balance,
            active_foci,
            piety_last_used: PietyLastUsed::default(),
            defender_terms: Vec::new(),
            propagation: None,
        }
    }

    fn current_defender_term(&self) -> Option<&DefenderOfFaithTerm> {
        self.defender_terms
            .iter()
            .rev()
            .find(|term| term.lost_on.is_none())
    }

    fn reset_resources(&mut self, mut next: Self) -> Self {
        // 两端冷却属于国家，改教、换君或月结改写余额时继续计时。
        if next.piety_last_used.is_empty() {
            next.piety_last_used = self.piety_last_used;
        }
        if self.isolation.is_some() && next.isolation.is_none() {
            next.isolation = Some(IsolationRecord::Previous);
        }
        next.propagation = self.propagation.take();
        next.defender_terms = std::mem::take(&mut self.defender_terms);
        std::mem::replace(self, next)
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

    /// 语义为空且修订号为零的规范空壳。
    pub fn is_empty(&self) -> bool {
        self.revision == 0
            && self.isolation.is_none()
            && !self.has_content()
            && self.piety_last_used.is_empty()
    }

    /// 是否携带需要资格的余额或焦点事实。
    pub fn has_content(&self) -> bool {
        self.isolation_level().is_some()
            || self.doom_twelfths.is_some()
            || self.balance.is_some()
            || !self.active_foci.is_empty()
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
        const FIELDS: &[&str] = &[
            "revision",
            "balance",
            "active_foci",
            "piety_last_used",
            "doom_twelfths",
            "isolation",
        ];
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
                let mut piety_last_used = None;
                let mut doom_twelfths = None;
                let mut isolation = None;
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
                        "isolation" => {
                            if isolation.is_some() {
                                return Err(de::Error::duplicate_field("isolation"));
                            }
                            isolation = Some(access.next_value::<IsolationRecord>()?);
                        }
                        "doom_twelfths" => {
                            if doom_twelfths.is_some() {
                                return Err(de::Error::duplicate_field("doom_twelfths"));
                            }
                            doom_twelfths = Some(access.next_value::<i64>()?);
                        }
                        "piety_last_used" => {
                            if piety_last_used.is_some() {
                                return Err(de::Error::duplicate_field("piety_last_used"));
                            }
                            piety_last_used = Some(access.next_value::<PietyLastUsed>()?);
                        }
                        other => return Err(de::Error::unknown_field(other, FIELDS)),
                    }
                }
                Ok(FaithResourceState {
                    doom_twelfths,
                    isolation,
                    piety_last_used: piety_last_used.unwrap_or_default(),
                    defender_terms: Vec::new(),
                    propagation: None,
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

/// 国家改教来源。历史回放不授予运行时首次改入的锁国等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithChangeOrigin {
    Script,
    Rebel,
    Manual,
    History,
}

/// 换君事件类别：只有自然死亡才按声明向零恢复业力，篡位不算死亡。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FaithRulerChange {
    NaturalDeath,
    Usurpation,
}

/// 一次月结或报价预测中停止的热忱焦点及原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FervorFocusStop {
    pub focus_id: String,
    pub reason: FervorFocusChangeReason,
}

/// 月收入拆分中的一条来源分量。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FaithMonthlySource {
    pub source: ModifierSource,
    pub amount_micro: i64,
}

/// 某项信仰资源的当月结算分解；纯读，供查询与月结共用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FaithMonthlyBreakdown {
    pub country: String,
    pub kind: FaithResourceKind,
    pub religion: String,
    pub date: GameDate,
    pub current_micro: i64,
    pub min_micro: i64,
    pub max_micro: i64,
    pub declared_base_micro: i64,
    pub condition_micro: i64,
    pub external_micro: i64,
    pub gross_income_micro: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<FaithMonthlySource>,
    pub active_foci: BTreeSet<String>,
    pub projected_foci: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stopped_foci: Vec<FervorFocusStop>,
    pub renewal_micro: i64,
    pub renewal_paid_micro: i64,
    pub available_micro: i64,
    pub clipped: bool,
    pub insufficient: bool,
    pub net_change_micro: i64,
    pub projected_micro: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<FaithSupportGap>,
}

/// 虔诚行动的只读报价。费用和门槛取绝对微点，人力按千分之一年的恢复量表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PietyActionQuote {
    pub legalism: bool,
    pub revision: u64,
    pub balance_micro: i64,
    pub threshold_micro: i64,
    pub cost_micro: i64,
    pub corruption_micro: i64,
    pub manpower_years_milli: i32,
    pub cooldown_years: u32,
    pub cooldown_until: Option<GameDate>,
    pub available: bool,
    pub block: Option<FaithBlock>,
}

/// 一次热忱焦点启停请求的只读报价与预期快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FervorFocusQuote {
    pub country: String,
    pub focus_id: String,
    pub active: bool,
    pub religion: String,
    pub revision: u64,
    pub balance_micro: i64,
    pub min_micro: i64,
    pub max_micro: i64,
    pub cost_micro: i64,
    pub previously_active: bool,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<FaithBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<FervorExpectation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FaithChangeMode {
    Adjust,
    Spend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FaithChangeCause {
    Conversion,
    RulerChange,
    FocusCommand,
    PietyAction { legalism: bool, date: GameDate },
    Script,
}

/// 一次精确资源改动的计划与审计结果；安装前不修改运行态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FaithChangePlan {
    pub tag: String,
    pub kind: FaithResourceKind,
    pub mode: FaithChangeMode,
    pub before_micro: i64,
    pub requested_micro: i64,
    pub applied_micro: i64,
    pub after_micro: i64,
    pub clipped: bool,
    pub revision: u64,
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
    #[error("invalid piety action date")]
    InvalidPietyAction,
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

struct ResolvedFaithRef<'a> {
    religion: &'a str,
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
        let resolved = self.resolve_faith_resource_ref(tag, kind)?;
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
            religion: resolved.religion.to_owned(),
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

    fn resolve_faith_resource_ref<'a>(
        &'a self,
        tag: &'a str,
        kind: FaithResourceKind,
    ) -> Result<ResolvedFaithRef<'a>, FaithBlock> {
        let country = self.country(tag).ok_or(FaithBlock::UnknownCountry)?;
        if !self.is_playable_country(tag) {
            return Err(FaithBlock::Inactive);
        }
        let religion = country
            .religion
            .as_deref()
            .filter(|religion| !religion.is_empty())
            .ok_or(FaithBlock::Inactive)?;
        let rules = &self.script_catalog.faith_rules;
        let Some(feature) = rules.feature(religion) else {
            if rules.features.is_empty() || self.religion_rules.faiths.contains_key(religion) {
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
        if !self.enabled_religions.contains(religion) {
            return Err(FaithBlock::Inactive);
        }
        if feature.support.status == FaithSupportStatus::Blocked {
            return Err(FaithBlock::UnsupportedRule);
        }
        let bounds = valid_bounds(rules, kind).ok_or(FaithBlock::UnsupportedRule)?;
        Ok(ResolvedFaithRef {
            religion,
            feature,
            bounds,
        })
    }

    fn resolve_active_faith_ref<'a>(
        &'a self,
        tag: &'a str,
    ) -> Result<(FaithResourceKind, ResolvedFaithRef<'a>), FaithBlock> {
        let country = self.country(tag).ok_or(FaithBlock::UnknownCountry)?;
        if !self.is_playable_country(tag) {
            return Err(FaithBlock::Inactive);
        }
        let religion = country
            .religion
            .as_deref()
            .filter(|religion| !religion.is_empty())
            .ok_or(FaithBlock::Inactive)?;
        let rules = &self.script_catalog.faith_rules;
        let Some(feature) = rules.feature(religion) else {
            if rules.features.is_empty() || self.religion_rules.faiths.contains_key(religion) {
                return Err(FaithBlock::Inactive);
            }
            return Err(FaithBlock::UnknownReligion);
        };
        if feature.has_switch_conflict() {
            return Err(FaithBlock::UnsupportedRule);
        }
        let Some(kind) = feature.active_resource() else {
            return Err(FaithBlock::Inactive);
        };
        if !self.enabled_religions.contains(religion) {
            return Err(FaithBlock::Inactive);
        }
        if feature.support.status == FaithSupportStatus::Blocked {
            return Err(FaithBlock::UnsupportedRule);
        }
        let bounds = valid_bounds(rules, kind).ok_or(FaithBlock::UnsupportedRule)?;
        Ok((
            kind,
            ResolvedFaithRef {
                religion,
                feature,
                bounds,
            },
        ))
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
        if let Some(level) = state.isolation_level()
            && (state.revision == 0
                || state.balance.is_some()
                || state.doom_twelfths.is_some()
                || !state.active_foci.is_empty()
                || self.isolationism(tag) == Isolationism::Ineligible
                || level as usize >= rules.isolationism.len())
        {
            return Err(FaithStateError::InactiveState);
        }
        if let Some(value) = state.doom_twelfths
            && (FaithResourceState::new_doom(state.revision, value).is_none()
                || state.balance.is_some()
                || !state.active_foci.is_empty()
                || self.doom_micro(tag).is_none())
        {
            return Err(FaithStateError::InactiveState);
        }
        validate_faith_shape(rules, religion, enabled, playable, state)?;
        if !state.piety_last_used.is_empty()
            && (state.revision == 0 || state.piety_last_used.has_future_date(date))
        {
            return Err(FaithStateError::InvalidPietyAction);
        }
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

    /// 校验脚本改教字面目标或解析后的宗教 ID；特殊 token 与未注册宗教一律拒绝。
    pub(crate) fn validate_script_religion_target(&self, target: &str) -> Result<(), FaithBlock> {
        if target.is_empty()
            || target.trim() != target
            || target
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '$' | '{' | '}' | '"'))
        {
            return Err(FaithBlock::InvalidValue);
        }
        if !self.religion_rules.faiths.contains_key(target)
            && !self
                .script_catalog
                .faith_rules
                .features
                .contains_key(target)
        {
            return Err(FaithBlock::UnknownReligion);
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

        let mut previous_isolation = false;
        for op in ops {
            match op {
                FaithHistoryOp::SetReligion(religion) => {
                    if current_religion.as_deref() == Some(religion.as_str()) {
                        continue;
                    }
                    previous_isolation |= self.uses_isolationism(religion);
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
                        FaithResourceKind::ChurchPower
                        | FaithResourceKind::Harmony
                        | FaithResourceKind::Fervor => {}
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
        if previous_isolation
            && !final_religion
                .as_deref()
                .is_some_and(|id| self.uses_isolationism(id))
        {
            state.isolation = Some(IsolationRecord::Previous);
        }
        if let Some(country) = self.country_mut(tag) {
            country.faith_resources.reset_resources(state);
        }
        Ok(issues)
    }

    /// 某项信仰资源的当月结算分解与预测；纯读，不创建行、不改变修订号。
    pub fn faith_monthly_breakdown(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<FaithMonthlyBreakdown, FaithBlock> {
        let (kind, resolved) = self.resolve_active_faith_ref(tag)?;
        let bounds = resolved.bounds;
        let religion = resolved.religion.to_owned();
        let state = self
            .country(tag)
            .expect("resolved faith country")
            .faith_resources
            .clone();
        let mut detail = Some(Vec::new());
        let core = self.compute_faith_monthly_core(
            tag,
            FaithMonthlyInputs {
                kind,
                religion: &religion,
                bounds,
                date,
                humans,
            },
            &mut detail,
        )?;
        let mut gaps = resolved.feature.support.gaps.clone();
        for (segment, income) in &self.script_catalog.faith_rules.static_income {
            if !income.values.contains_key(&kind)
                || income.support.status == FaithSupportStatus::Supported
                || (income.condition == Some(FaithIncomeCondition::DefenderOfFaith)
                    && self.script_catalog.faith_rules.defender_of_faith.is_some())
            {
                continue;
            }
            let code = if income.support.status == FaithSupportStatus::Blocked {
                FaithSupportGapCode::InvalidValue
            } else {
                FaithSupportGapCode::DeferredSource
            };
            if !gaps
                .iter()
                .any(|gap| gap.code == code && gap.key.as_deref() == Some(segment.as_str()))
            {
                gaps.push(FaithSupportGap {
                    code,
                    id: segment.clone(),
                    path: "common/static_modifiers".into(),
                    key: Some(segment.clone()),
                });
            }
        }
        gaps.sort();
        gaps.dedup();
        let net_change_micro = core
            .projected_micro
            .checked_sub(core.current_micro)
            .ok_or(FaithBlock::Overflow)?;
        Ok(FaithMonthlyBreakdown {
            country: tag.to_owned(),
            kind,
            religion,
            date,
            current_micro: core.current_micro,
            min_micro: bounds.min,
            max_micro: bounds.max,
            declared_base_micro: core.declared_base_micro,
            condition_micro: core.condition_micro,
            external_micro: core.external_micro,
            gross_income_micro: core.gross_income_micro,
            sources: detail.unwrap_or_default(),
            active_foci: state.active_foci,
            projected_foci: core.projected_foci,
            stopped_foci: core.stopped_foci,
            renewal_micro: core.renewal_micro,
            renewal_paid_micro: core.renewal_paid_micro,
            available_micro: core.available_micro,
            clipped: core.clipped,
            insufficient: core.insufficient,
            net_change_micro,
            projected_micro: core.projected_micro,
            gaps,
        })
    }

    /// 生成一次热忱焦点启停报价；不改变状态，失败且没有支付数据时不生成 expected。
    pub fn quote_fervor_focus(
        &self,
        tag: &str,
        focus_id: &str,
        active: bool,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<FervorFocusQuote, FaithBlock> {
        let (kind, resolved) = self.resolve_active_faith_ref(tag)?;
        if kind != FaithResourceKind::Fervor {
            return Err(FaithBlock::Inactive);
        }
        let bounds = resolved.bounds;
        let religion = resolved.religion.to_owned();
        let rules = &self.script_catalog.faith_rules;
        let Some(focus) = rules.foci.get(focus_id) else {
            return Err(FaithBlock::UnknownFocus);
        };
        let state = &self
            .country(tag)
            .expect("resolved faith country")
            .faith_resources;
        let truth = stored_truth_micro(state, kind, bounds)?;
        validate_focus_shape(state, kind, rules)?;
        let previously_active = state.active_foci.contains(focus_id);
        let revision = state.revision;
        let mut block = None;
        match active {
            true => {
                if !focus.is_action_supported() {
                    let has_effect_gap = !focus.unsupported_effect_keys.is_empty()
                        || focus
                            .blocking
                            .iter()
                            .any(|gap| gap.code == FaithSupportGapCode::UnsupportedEffect);
                    return Err(if has_effect_gap {
                        FaithBlock::UnsupportedEffect
                    } else {
                        FaithBlock::UnsupportedRule
                    });
                }
                let Some(cost) = focus.cost_micro.filter(|cost| *cost >= 0) else {
                    return Err(FaithBlock::InvalidValue);
                };
                if previously_active {
                    block = Some(FaithBlock::AlreadySet);
                } else if focus.potential_false {
                    block = Some(FaithBlock::ConditionFailed);
                } else {
                    let eval = Evaluator::new(self, date, humans);
                    let scope = ScopeContext::country(tag);
                    block = match eval.eval_tri(&scope, &focus.potential) {
                        TriBool::False => Some(FaithBlock::ConditionFailed),
                        TriBool::Unknown => Some(FaithBlock::UnknownCondition),
                        TriBool::True => match eval.eval_tri(&scope, &focus.trigger) {
                            TriBool::False => Some(FaithBlock::ConditionFailed),
                            TriBool::Unknown => Some(FaithBlock::UnknownCondition),
                            TriBool::True if truth < cost => Some(FaithBlock::Insufficient),
                            TriBool::True => None,
                        },
                    };
                }
            }
            false => {
                if !previously_active {
                    block = Some(FaithBlock::AlreadySet);
                }
            }
        }
        let cost_micro = focus.cost_micro.filter(|cost| *cost >= 0).unwrap_or(0);
        let expected = Some(FervorExpectation {
            focus_id: focus_id.to_owned(),
            active,
            religion: religion.clone(),
            revision,
            balance_micro: truth,
            cost_micro,
            previously_active,
        });
        Ok(FervorFocusQuote {
            country: tag.to_owned(),
            focus_id: focus_id.to_owned(),
            active,
            religion,
            revision,
            balance_micro: truth,
            min_micro: bounds.min,
            max_micro: bounds.max,
            cost_micro,
            previously_active,
            available: block.is_none(),
            block,
            expected,
        })
    }

    /// 提交一次已经通过报价与预期校验的焦点启停；只修改候选世界中的私有状态与脏域。
    pub(crate) fn apply_fervor_focus_change(
        &mut self,
        tag: &str,
        focus_id: &str,
        active: bool,
        _date: GameDate,
    ) -> Result<(), FaithBlock> {
        let (kind, resolved) = self.resolve_active_faith_ref(tag)?;
        if kind != FaithResourceKind::Fervor {
            return Err(FaithBlock::Inactive);
        }
        let bounds = resolved.bounds;
        let focus = self
            .script_catalog
            .faith_rules
            .foci
            .get(focus_id)
            .ok_or(FaithBlock::UnknownFocus)?
            .clone();
        let state = self
            .country(tag)
            .expect("resolved faith country")
            .faith_resources
            .clone();
        let truth = stored_truth_micro(&state, kind, bounds)?;
        validate_focus_shape(&state, kind, &self.script_catalog.faith_rules)?;
        let mut new_foci = state.active_foci.clone();
        let mut new_truth = truth;
        if active {
            if new_foci.contains(focus_id) {
                return Err(FaithBlock::AlreadySet);
            }
            if !focus.is_action_supported() || focus.potential_false {
                return Err(FaithBlock::UnsupportedRule);
            }
            let Some(cost) = focus.cost_micro.filter(|cost| *cost >= 0) else {
                return Err(FaithBlock::InvalidValue);
            };
            let plan = self.plan_faith_change(
                tag,
                kind,
                cost,
                FaithChangeMode::Spend,
                FaithChangeCause::FocusCommand,
            )?;
            new_truth = plan.after_micro;
            new_foci.insert(focus_id.to_owned());
        } else if !new_foci.remove(focus_id) {
            return Err(FaithBlock::AlreadySet);
        }
        let revision = state.revision.checked_add(1).ok_or(FaithBlock::Overflow)?;
        let balance = (new_truth != bounds.default).then_some(FaithBalance::new(kind, new_truth));
        let new_state = FaithResourceState::new(revision, balance, new_foci);
        if new_state == state {
            return Err(FaithBlock::AlreadySet);
        }
        self.write_faith_state(tag, new_state);
        Ok(())
    }

    /// 月结入口：Government 分支在政府进度与 B 机制端点全部提交之后调用。
    pub(crate) fn settle_monthly_faith(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        self.settle_doom(date);
        let ineligible: Vec<String> = self
            .country_entries()
            .filter(|(tag, country)| {
                (country.faith_resources().has_content() || self.church_account(tag).is_some())
                    && !self.is_playable_country(tag)
                    || country.faith_resources().current_defender_term().is_some()
                        && self.is_defender_of_faith(tag) != Ok(true)
            })
            .map(|(tag, _)| tag.clone())
            .collect();
        for tag in ineligible {
            self.reconcile_faith_eligibility(&tag, date, sink.as_deref_mut());
        }
        let rules = &self.script_catalog.faith_rules;
        if rules.features.is_empty() && rules.foci.is_empty() {
            return;
        }
        let tags: Vec<String> = self
            .country_entries()
            .filter(|(tag, country)| {
                *tag != crate::REBEL_TAG
                    && self.owned_land_provinces(tag).next().is_some()
                    && country
                        .religion
                        .as_deref()
                        .and_then(|religion| self.script_catalog.faith_rules.feature(religion))
                        .is_some_and(|feature| {
                            feature.active_resource().is_some()
                                || (country.faith_resources().has_content()
                                    && country.faith_resources().isolation_level().is_none())
                        })
            })
            .map(|(tag, _)| tag.clone())
            .collect();
        struct PlannedFaithMonth {
            tag: String,
            base_state: FaithResourceState,
            new_state: FaithResourceState,
            stops: Vec<FervorFocusStop>,
        }
        let mut plans = Vec::new();
        for tag in tags {
            let Ok((kind, resolved)) = self.resolve_active_faith_ref(&tag) else {
                continue;
            };
            let bounds = resolved.bounds;
            let religion = resolved.religion.to_owned();
            let mut detail = None;
            let core = match self.compute_faith_monthly_core(
                &tag,
                FaithMonthlyInputs {
                    kind,
                    religion: &religion,
                    bounds,
                    date,
                    humans,
                },
                &mut detail,
            ) {
                Ok(core) => core,
                Err(error) => {
                    self.push_faith_diagnostic(
                        &tag,
                        date,
                        error.error_code(),
                        format!("monthly faith settlement skipped: {error}"),
                    );
                    continue;
                }
            };
            let old_state = self
                .country(&tag)
                .expect("resolved faith country")
                .faith_resources
                .clone();
            let balance = (core.projected_micro != bounds.default)
                .then_some(FaithBalance::new(kind, core.projected_micro));
            if balance == old_state.balance && core.projected_foci == old_state.active_foci {
                continue;
            }
            let Some(revision) = old_state.revision.checked_add(1) else {
                self.push_faith_diagnostic(
                    &tag,
                    date,
                    "faith.overflow",
                    "monthly faith settlement rejected: revision overflow".into(),
                );
                continue;
            };
            plans.push(PlannedFaithMonth {
                tag,
                base_state: old_state,
                new_state: FaithResourceState::new(revision, balance, core.projected_foci),
                stops: core.stopped_foci,
            });
        }
        for plan in plans {
            let current_ok = self
                .country(&plan.tag)
                .is_some_and(|country| country.faith_resources == plan.base_state);
            if !current_ok {
                self.push_faith_diagnostic(
                    &plan.tag,
                    date,
                    "faith.stale_plan",
                    "monthly faith plan skipped: state changed before install".into(),
                );
                continue;
            }
            let validation = {
                let country = self.country(&plan.tag).expect("checked country");
                let religion = country.religion.as_deref().unwrap_or("");
                let rules = &self.script_catalog.faith_rules;
                let enabled = self.enabled_religions.contains(religion);
                validate_faith_shape(rules, Some(religion), enabled, true, &plan.new_state)
            };
            if validation.is_err() {
                self.push_faith_diagnostic(
                    &plan.tag,
                    date,
                    "faith.invalid_state",
                    "monthly faith plan rejected: invalid resulting state".into(),
                );
                continue;
            }
            if !self.write_faith_state(&plan.tag, plan.new_state) {
                continue;
            }
            if humans.is_some_and(|h| !h.contains(&plan.tag.as_str())) {
                self.choose_aspect(&plan.tag, date, humans, sink.as_deref_mut());
            }
            for stop in plan.stops {
                let country = plan.tag.clone();
                let focus_id = stop.focus_id;
                let reason = stop.reason;
                emit(sink.as_deref_mut(), date, move || {
                    EventKind::FervorFocusChanged {
                        country,
                        focus_id,
                        active: false,
                        reason,
                    }
                });
            }
        }
    }

    /// 按最终领土归属核对失地国家的信仰清理；再获地时从默认开始。
    pub fn reconcile_faith_eligibility(
        &mut self,
        tag: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> bool {
        self.release_changed_propagation_targets();
        let lost = self.reconcile_defender_of_faith_for_country(tag, date);
        if self.is_playable_country(tag) {
            return lost;
        }
        if let Some(country) = self.country_mut(tag) {
            country.faith_resources.propagation = None;
        }
        self.clear_ineligible_faith_state(tag, date, FervorFocusChangeReason::EligibilityLost, sink)
            || lost
    }

    /// 领土或属国关系变更后立即调用，防止同月恢复独立时旧任期复活。
    /// 按变更日结束失去资格的任期，刷新同教档位，返回是否撤销了头衔。
    pub fn reconcile_defender_of_faith_for_country(&mut self, tag: &str, date: GameDate) -> bool {
        let lost = self
            .faith_resources(tag)
            .and_then(FaithResourceState::current_defender_term)
            .is_some()
            && self.is_defender_of_faith(tag) != Ok(true);
        if lost {
            self.end_defender_term(tag, date);
        } else if !self.diplomacy.diplomatic_offers.is_empty() {
            // 被保卫国也可能因改宗或成为附庸而不再有资格。
            self.prune_defender_calls(date);
        }
        if let Some(religion) = self.country(tag).and_then(|c| c.religion.clone()) {
            self.refresh_defender_modifiers(&religion);
        }
        lost
    }

    /// 脚本事务写完旗或条件后复核本国活跃焦点；国门失效者按 ID 顺序停止并记原因。
    pub fn reconcile_faith_focus_gates(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> bool {
        let Ok((kind, resolved)) = self.resolve_active_faith_ref(tag) else {
            return false;
        };
        if kind != FaithResourceKind::Fervor {
            return false;
        }
        let bounds = resolved.bounds;
        let state = self
            .country(tag)
            .expect("resolved faith country")
            .faith_resources
            .clone();
        if state.active_foci.is_empty() {
            return false;
        }
        let Ok(truth) = stored_truth_micro(&state, kind, bounds) else {
            return false;
        };
        if validate_focus_shape(&state, kind, &self.script_catalog.faith_rules).is_err() {
            return false;
        }
        let rules = &self.script_catalog.faith_rules;
        let eval = Evaluator::new(self, date, humans);
        let scope = ScopeContext::country(tag);
        let mut kept = BTreeSet::new();
        let mut stopped = Vec::new();
        for id in &state.active_foci {
            let Some(focus) = rules.foci.get(id) else {
                return false;
            };
            let eligible = eval.eval_tri(&scope, &focus.potential) == TriBool::True
                && eval.eval_tri(&scope, &focus.trigger) == TriBool::True;
            if eligible {
                kept.insert(id.clone());
            } else {
                stopped.push(id.clone());
            }
        }
        if stopped.is_empty() {
            return false;
        }
        let Some(revision) = state.revision.checked_add(1) else {
            self.push_faith_diagnostic(
                tag,
                date,
                "faith.overflow",
                "focus eligibility reconciliation rejected: revision overflow".into(),
            );
            return false;
        };
        let balance = (truth != bounds.default).then_some(FaithBalance::new(kind, truth));
        let new_state = FaithResourceState::new(revision, balance, kept);
        if !self.write_faith_state(tag, new_state) {
            return false;
        }
        for focus_id in stopped {
            let country = tag.to_owned();
            emit(sink.as_deref_mut(), date, move || {
                EventKind::FervorFocusChanged {
                    country,
                    focus_id,
                    active: false,
                    reason: FervorFocusChangeReason::EligibilityLost,
                }
            });
        }
        true
    }

    /// 事务末统一复核当前有活跃焦点的国家；用于旗标/变量等写入后的最终门检查。
    pub(crate) fn reconcile_active_faith_focus_gates(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> bool {
        let tags: Vec<String> = self
            .country_entries()
            .filter(|(_, country)| !country.faith_resources().active_foci().is_empty())
            .map(|(tag, _)| tag.clone())
            .collect();
        let mut changed = false;
        for tag in tags {
            changed |= self.reconcile_faith_focus_gates(&tag, date, humans, sink.as_deref_mut());
        }
        changed
    }

    fn clear_ineligible_faith_state(
        &mut self,
        tag: &str,
        date: GameDate,
        reason: FervorFocusChangeReason,
        mut sink: Option<&mut EventSink>,
    ) -> bool {
        let Some(old_state) = self
            .country(tag)
            .map(|country| country.faith_resources.clone())
        else {
            return false;
        };
        if !old_state.has_content() && self.church_account(tag).is_none() {
            return false;
        }
        let Some(revision) = old_state.revision.checked_add(1) else {
            self.push_faith_diagnostic(
                tag,
                date,
                "faith.overflow",
                "faith state cleanup rejected: revision overflow".into(),
            );
            return false;
        };
        let new_state = FaithResourceState::new(revision, None, BTreeSet::new());
        self.clear_church(tag);
        if !self.write_faith_state(tag, new_state) {
            return false;
        }
        for focus_id in old_state.active_foci {
            let country = tag.to_owned();
            emit(sink.as_deref_mut(), date, move || {
                EventKind::FervorFocusChanged {
                    country,
                    focus_id,
                    active: false,
                    reason,
                }
            });
        }
        true
    }

    /// 国家改教的权威入口：同教保留状态，异教重置余额与焦点并只递增一次修订号。
    pub fn change_state_religion(
        &mut self,
        tag: &str,
        target: &str,
        date: GameDate,
        origin: FaithChangeOrigin,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), FaithBlock> {
        let Some(country) = self.country(tag) else {
            return Err(FaithBlock::UnknownCountry);
        };
        if target.is_empty()
            || (!self.religion_rules.faiths.contains_key(target)
                && !self
                    .script_catalog
                    .faith_rules
                    .features
                    .contains_key(target))
        {
            return Err(FaithBlock::UnknownReligion);
        }
        let old_religion = country
            .religion
            .clone()
            .filter(|religion| !religion.is_empty());
        if old_religion.as_deref() == Some(target) {
            self.country_religion_changed(tag);
            return Ok(());
        }
        let old_state = country.faith_resources.clone();
        let revision = old_state
            .revision
            .checked_add(1)
            .ok_or(FaithBlock::Overflow)?;
        let mut new_state = FaithResourceState::new(revision, None, BTreeSet::new());
        if old_religion
            .as_deref()
            .is_some_and(|id| self.uses_isolationism(id))
            || old_state.isolation.is_some()
        {
            new_state.isolation = Some(IsolationRecord::Previous);
        } else if !matches!(origin, FaithChangeOrigin::History)
            && self.is_playable_country(tag)
            && self.enabled_religions.contains(target)
            && self.uses_isolationism(target)
        {
            new_state.isolation = self
                .script_catalog
                .faith_rules
                .initial_isolationism
                .filter(|&level| {
                    (level as usize) < self.script_catalog.faith_rules.isolationism.len()
                })
                .map(IsolationRecord::Level);
        }
        let domains = self.faith_change_domains(&old_state, &new_state);
        self.end_defender_term(tag, date);
        self.clear_church(tag);
        self.clear_trade_propagation(tag);
        let country = self.country_mut(tag).expect("checked country");
        country.religion = Some(target.to_owned());
        country.faith_resources.reset_resources(new_state);
        self.reconcile_automatic_missionaries(tag);
        if let Some(religion) = old_religion {
            self.refresh_defender_modifiers(&religion);
        }
        self.refresh_defender_modifiers(target);
        self.reconcile_trading_policies(date);
        self.invalidate_government_mechanic_scope(tag);
        self.country_religion_changed(tag);
        self.court_hook(crate::script::OnAction::ReligionChange, tag, date);
        self.change_log.country(domains, tag);
        self.invalidate_daimyo_overlord(tag);
        self.clamp_country_army_morale(tag);
        for focus_id in old_state.active_foci {
            let country = tag.to_owned();
            emit(sink.as_deref_mut(), date, move || {
                EventKind::FervorFocusChanged {
                    country,
                    focus_id,
                    active: false,
                    reason: FervorFocusChangeReason::Converted,
                }
            });
        }
        // 脚本事务在所有同伴效果完成后统一复核。
        if matches!(origin, FaithChangeOrigin::Manual | FaithChangeOrigin::Rebel) {
            self.reconcile_parliament(tag, date, None, sink);
        }
        Ok(())
    }

    /// 新君继位：虔诚按旧真值乘比例，业力仅自然死亡向零平移，其余保留。
    pub(crate) fn on_ruler_changed_faith(
        &mut self,
        tag: &str,
        date: GameDate,
        cause: FaithRulerChange,
    ) {
        let Ok((kind, resolved)) = self.resolve_active_faith_ref(tag) else {
            return;
        };
        let bounds = resolved.bounds;
        let rules = self.script_catalog.faith_rules.clone();
        let old_state = self
            .country(tag)
            .expect("resolved faith country")
            .faith_resources
            .clone();
        let truth = match stored_truth_micro(&old_state, kind, bounds) {
            Ok(truth) => truth,
            Err(_) => return,
        };
        let new_truth = match kind {
            FaithResourceKind::Piety => {
                if old_state.balance.is_none() {
                    return;
                }
                let Some(ratio) = rules.params.piety.ruler_keep_ratio_micro else {
                    self.push_faith_diagnostic(
                        tag,
                        date,
                        "faith.missing_parameter",
                        "PIETY_PERCENTAGE_AT_NEW_RULER missing; ruler piety scaling skipped".into(),
                    );
                    return;
                };
                if ratio < 0 {
                    self.push_faith_diagnostic(
                        tag,
                        date,
                        "faith.invalid_parameter",
                        "PIETY_PERCENTAGE_AT_NEW_RULER invalid; ruler piety scaling skipped".into(),
                    );
                    return;
                }
                let scaled = checked_round_half_away(
                    i128::from(truth)
                        .checked_mul(i128::from(ratio))
                        .unwrap_or(0),
                    1_000_000,
                );
                let Some(scaled) = scaled else {
                    return;
                };
                scaled
                    .clamp(i128::from(bounds.min), i128::from(bounds.max))
                    .try_into()
                    .unwrap_or(truth)
            }
            FaithResourceKind::Karma => {
                if cause != FaithRulerChange::NaturalDeath {
                    return;
                }
                let Some(row) = old_state.balance else {
                    return;
                };
                let Some(restore) = rules.params.karma.restore_on_ruler_death_micro else {
                    self.push_faith_diagnostic(
                        tag,
                        date,
                        "faith.missing_parameter",
                        "KARMA_RESTORE_ON_RULER_DEATH missing; ruler karma restore skipped".into(),
                    );
                    return;
                };
                if restore < 0 {
                    self.push_faith_diagnostic(
                        tag,
                        date,
                        "faith.invalid_parameter",
                        "KARMA_RESTORE_ON_RULER_DEATH invalid; ruler karma restore skipped".into(),
                    );
                    return;
                }
                let moved = if row.micro > 0 {
                    (i128::from(row.micro) - i128::from(restore)).max(0)
                } else if row.micro < 0 {
                    (i128::from(row.micro) + i128::from(restore)).min(0)
                } else {
                    0
                };
                moved
                    .clamp(i128::from(bounds.min), i128::from(bounds.max))
                    .try_into()
                    .unwrap_or(truth)
            }
            FaithResourceKind::ChurchPower
            | FaithResourceKind::Harmony
            | FaithResourceKind::Fervor => return,
        };
        if new_truth == truth {
            return;
        }
        let Some(delta) = new_truth.checked_sub(truth) else {
            self.push_faith_diagnostic(
                tag,
                date,
                "faith.overflow",
                "ruler faith change overflowed".into(),
            );
            return;
        };
        let Ok(plan) = self.plan_faith_change(
            tag,
            kind,
            delta,
            FaithChangeMode::Adjust,
            FaithChangeCause::RulerChange,
        ) else {
            self.push_faith_diagnostic(
                tag,
                date,
                "faith.invalid_state",
                "ruler faith change rejected: state could not be planned".into(),
            );
            return;
        };
        if let Err(error) = self.install_faith_state(&plan, FaithChangeCause::RulerChange) {
            self.push_faith_diagnostic(
                tag,
                date,
                error.error_code(),
                format!("ruler faith change skipped: {error}"),
            );
        }
    }

    /// 生成一次精确的信仰资源改动计划；Adjust 截断到边界，Spend 要求足额且非负。
    pub(crate) fn plan_faith_change(
        &self,
        tag: &str,
        kind: FaithResourceKind,
        delta_micro: i64,
        mode: FaithChangeMode,
        _cause: FaithChangeCause,
    ) -> Result<FaithChangePlan, FaithBlock> {
        let resolved = self.resolve_faith_resource_ref(tag, kind)?;
        let bounds = resolved.bounds;
        let state = &self
            .country(tag)
            .expect("resolved faith country")
            .faith_resources;
        let before = stored_truth_micro(state, kind, bounds)?;
        validate_focus_shape(state, kind, &self.script_catalog.faith_rules)?;
        let direction = match mode {
            FaithChangeMode::Adjust => delta_micro,
            FaithChangeMode::Spend => {
                if delta_micro < 0 {
                    return Err(FaithBlock::InvalidValue);
                }
                if before < delta_micro {
                    return Err(FaithBlock::Insufficient);
                }
                delta_micro.checked_neg().ok_or(FaithBlock::Overflow)?
            }
        };
        let raw = i128::from(before)
            .checked_add(i128::from(direction))
            .ok_or(FaithBlock::Overflow)?;
        if mode == FaithChangeMode::Spend && raw < i128::from(bounds.min) {
            return Err(FaithBlock::Insufficient);
        }
        let clamped = raw.clamp(i128::from(bounds.min), i128::from(bounds.max));
        let after = i64::try_from(clamped).map_err(|_| FaithBlock::Overflow)?;
        let applied = after.checked_sub(before).ok_or(FaithBlock::Overflow)?;
        Ok(FaithChangePlan {
            tag: tag.to_owned(),
            kind,
            mode,
            before_micro: before,
            requested_micro: delta_micro,
            applied_micro: applied,
            after_micro: after,
            clipped: clamped != raw,
            revision: state.revision,
        })
    }

    /// 安装资源计划。虔诚行动同时记下日期，即使脚本将费用设为零也更新修订号。
    pub(crate) fn install_faith_state(
        &mut self,
        plan: &FaithChangePlan,
        cause: FaithChangeCause,
    ) -> Result<(), FaithBlock> {
        let resolved = self.resolve_faith_resource_ref(&plan.tag, plan.kind)?;
        let bounds = resolved.bounds;
        let state = self
            .country(&plan.tag)
            .ok_or(FaithBlock::UnknownCountry)?
            .faith_resources
            .clone();
        let current = stored_truth_micro(&state, plan.kind, bounds)?;
        if current != plan.before_micro || state.revision != plan.revision {
            return Err(FaithBlock::InvalidState);
        }
        if plan.after_micro.checked_sub(plan.before_micro) != Some(plan.applied_micro) {
            return Err(FaithBlock::InvalidState);
        }
        match plan.mode {
            FaithChangeMode::Adjust => {
                if plan.clipped && plan.after_micro != bounds.min && plan.after_micro != bounds.max
                {
                    return Err(FaithBlock::InvalidState);
                }
            }
            FaithChangeMode::Spend => {
                if plan.requested_micro < 0 || plan.clipped || plan.after_micro > plan.before_micro
                {
                    return Err(FaithBlock::InvalidState);
                }
            }
        }
        let mut last_used = state.piety_last_used;
        if let FaithChangeCause::PietyAction { legalism, date } = cause {
            last_used.record(legalism, date);
        } else if plan.after_micro == plan.before_micro {
            return Ok(());
        }
        let revision = state.revision.checked_add(1).ok_or(FaithBlock::Overflow)?;
        let balance = (plan.after_micro != bounds.default)
            .then_some(FaithBalance::new(plan.kind, plan.after_micro));
        let mut new_state = FaithResourceState::new(revision, balance, state.active_foci);
        new_state.piety_last_used = last_used;
        self.write_faith_state(&plan.tag, new_state);
        Ok(())
    }

    /// 普通传教完成时按省份发展度扣和谐度；仅由 province 事务入口显式调用。
    pub(super) fn charge_harmony_conversion_loss(
        &mut self,
        tag: &str,
        development: u64,
        date: GameDate,
    ) {
        let Ok((kind, _)) = self.resolve_active_faith_ref(tag) else {
            return;
        };
        if kind != FaithResourceKind::Harmony {
            return;
        }
        let Some(loss_micro) = self
            .script_catalog
            .faith_rules
            .params
            .harmony
            .loss_per_dev_converted_micro
        else {
            self.push_faith_diagnostic(
                tag,
                date,
                "faith.missing_parameter",
                "HARMONY_LOSS_PER_DEV_CONVERTED missing; conversion harmony loss skipped".into(),
            );
            return;
        };
        if loss_micro < 0 {
            self.push_faith_diagnostic(
                tag,
                date,
                "faith.invalid_parameter",
                "HARMONY_LOSS_PER_DEV_CONVERTED invalid; conversion harmony loss skipped".into(),
            );
            return;
        }
        let loss = match i128::from(loss_micro)
            .checked_mul(i128::from(development))
            .and_then(|value| i64::try_from(value).ok())
        {
            Some(loss) => loss,
            None => {
                self.push_faith_diagnostic(
                    tag,
                    date,
                    "faith.overflow",
                    "conversion harmony loss overflowed".into(),
                );
                return;
            }
        };
        let Ok(plan) = self.plan_faith_change(
            tag,
            kind,
            -loss,
            FaithChangeMode::Adjust,
            FaithChangeCause::Conversion,
        ) else {
            return;
        };
        if let Err(error) = self.install_faith_state(&plan, FaithChangeCause::Conversion) {
            self.push_faith_diagnostic(
                tag,
                date,
                error.error_code(),
                format!("conversion harmony loss skipped: {error}"),
            );
        }
    }

    /// 收集宗教被动分量与已启用热忱焦点的持续修正；只读已安装真值，不调用月结或报价。
    pub(crate) fn collect_faith_resource_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let rules = &self.script_catalog.faith_rules;
        if rules.church.aspects.is_empty()
            && rules.passive.is_empty()
            && rules.isolationism.is_empty()
            && rules.foci.is_empty()
            && rules.defender_of_faith.is_none()
        {
            return;
        }
        if !self.faith_modifier_key_relevant(key) {
            return;
        }
        self.collect_defender_modifiers(tag, key, out);
        self.collect_doom_modifiers(tag, key, out);
        self.collect_isolation_modifiers(tag, key, out);
        // 统一度只输出不参与其自身计算的修正，避免宽容度等输入递归。
        use ModifierKey::*;
        let unity_segment = match key {
            MaxAbsolutism | ChurchLoyaltyModifier | BrahminsHinduLoyaltyModifier => {
                Some("religious_unity")
            }
            GlobalUnrest | ChurchPowerModifier | YearlyDevotion => Some("inverse_religious_unity"),
            _ => None,
        };
        for id in unity_segment.into_iter().chain(["devotion"]) {
            let Some(segment) = rules.passive.get(id) else {
                continue;
            };
            if !matches!(
                segment.support.status,
                FaithSupportStatus::Supported | FaithSupportStatus::Partial
            ) || !segment.modifiers.iter().any(|(k, _)| *k == key)
            {
                continue;
            }
            let scale = match id {
                "devotion" => self.devotion_offset_milli(tag).map(|v| (v, 100_000)),
                "religious_unity" => self
                    .religious_unity_permille(tag)
                    .map(|v| (i64::from(v), 1000)),
                _ => self
                    .religious_unity_permille(tag)
                    .map(|v| (1000 - i64::from(v), 1000)),
            };
            let Some((numerator, denominator)) = scale else {
                continue;
            };
            for (declared, value) in &segment.modifiers {
                if *declared == key
                    && let Some(value) =
                        scale_faith_modifier(*value, i128::from(numerator), denominator)
                    && !modifier_value_is_zero(value)
                {
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::GovernmentBasis { id: id.into() },
                        value,
                    });
                }
            }
        }
        let Ok((kind, resolved)) = self.resolve_active_faith_ref(tag) else {
            return;
        };
        let bounds = resolved.bounds;
        let state = &self
            .country(tag)
            .expect("resolved faith country")
            .faith_resources;
        let Ok(truth) = stored_truth_micro(state, kind, bounds) else {
            return;
        };
        if kind == FaithResourceKind::Fervor && !state.active_foci.is_empty() {
            for id in &state.active_foci {
                let Some(focus) = rules.foci.get(id) else {
                    continue;
                };
                if !focus.is_action_supported() || focus.potential_false {
                    continue;
                }
                for (declared, value) in &focus.effect_modifiers {
                    if *declared != key || modifier_value_is_zero(*value) {
                        continue;
                    }
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::FervorFocus {
                            focus_id: id.clone(),
                        },
                        value: *value,
                    });
                }
            }
        }
        if kind == FaithResourceKind::ChurchPower
            && let Some(account) = self.church_account(tag)
        {
            for id in &account.selected {
                for &(k, value) in &rules.church.aspects[id].modifiers {
                    if k == key {
                        out.push(ModifierEntry {
                            scope: ModifierScope::Country,
                            source: ModifierSource::FaithResource {
                                religion: "protestant".into(),
                                kind,
                                section: id.clone(),
                            },
                            value,
                        });
                    }
                }
            }
        }
        match kind {
            FaithResourceKind::Piety | FaithResourceKind::Harmony | FaithResourceKind::Fervor => {
                let (segment, numerator, denominator) = if kind == FaithResourceKind::Fervor {
                    (
                        "fervor",
                        i128::from(truth),
                        i128::from(crate::FAITH_MICRO_PER_UNIT),
                    )
                } else if kind == FaithResourceKind::Harmony {
                    // 起始值可由内容修改，不改变 0/50/100 的低、中、高分界。
                    let midpoint = 50 * crate::FAITH_MICRO_PER_UNIT;
                    let delta = truth - midpoint;
                    if delta == 0 {
                        return;
                    }
                    (
                        if delta > 0 {
                            "high_harmony"
                        } else {
                            "low_harmony"
                        },
                        i128::from(delta.abs()),
                        i128::from(midpoint),
                    )
                } else if truth > 0 && bounds.max > 0 {
                    ("positive_piety", i128::from(truth), i128::from(bounds.max))
                } else if truth < 0 && bounds.min < 0 {
                    (
                        "negative_piety",
                        -i128::from(truth),
                        -i128::from(bounds.min),
                    )
                } else {
                    return;
                };
                let Some(passive) = rules.passive.get(segment) else {
                    return;
                };
                if !matches!(
                    passive.support.status,
                    FaithSupportStatus::Supported | FaithSupportStatus::Partial
                ) {
                    return;
                }
                let mut source = None;
                for (declared, value) in &passive.modifiers {
                    if loyalty_target(*declared) != key
                        || (*declared != key
                            && self
                                .script_state
                                .country_flags
                                .get(tag)
                                .is_some_and(|flags| flags.contains("TIM_piety_support")))
                    {
                        continue;
                    }
                    let Some(scaled) = scale_faith_modifier(*value, numerator, denominator) else {
                        continue;
                    };
                    if modifier_value_is_zero(scaled) {
                        continue;
                    }
                    let source = source.get_or_insert_with(|| ModifierSource::FaithResource {
                        religion: resolved.religion.to_owned(),
                        kind,
                        section: segment.to_owned(),
                    });
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: source.clone(),
                        value: scaled,
                    });
                }
            }
            FaithResourceKind::Karma => {
                let params = &rules.params.karma;
                let (Some(too_low), Some(too_high), Some(just_low), Some(just_high)) = (
                    params.too_low_micro,
                    params.too_high_micro,
                    params.just_right_low_micro,
                    params.just_right_high_micro,
                ) else {
                    return;
                };
                let segment = if truth < too_low {
                    "karma_too_low"
                } else if truth > too_high {
                    "karma_too_high"
                } else if truth >= just_low && truth <= just_high {
                    "karma_just_right"
                } else {
                    return;
                };
                let Some(passive) = rules.passive.get(segment) else {
                    return;
                };
                if !matches!(
                    passive.support.status,
                    FaithSupportStatus::Supported | FaithSupportStatus::Partial
                ) {
                    return;
                }
                let mut source = None;
                for (declared, value) in &passive.modifiers {
                    if *declared != key || modifier_value_is_zero(*value) {
                        continue;
                    }
                    let source = source.get_or_insert_with(|| ModifierSource::FaithResource {
                        religion: resolved.religion.to_owned(),
                        kind,
                        section: segment.to_owned(),
                    });
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: source.clone(),
                        value: *value,
                    });
                }
            }
            FaithResourceKind::ChurchPower => {}
        }
    }

    fn faith_modifier_key_relevant(&self, key: ModifierKey) -> bool {
        self.modifier_keys
            .faith
            .get_or_init(|| faith_modifier_keys_for(&self.script_catalog.faith_rules))
            .contains(&key)
    }

    pub(super) fn write_faith_state(&mut self, tag: &str, new_state: FaithResourceState) -> bool {
        let old_state = {
            let Some(country) = self.country_mut(tag) else {
                return false;
            };
            let state = &mut country.faith_resources;
            if state.revision == new_state.revision
                && state.balance == new_state.balance
                && state.active_foci == new_state.active_foci
            {
                return false;
            }
            state.reset_resources(new_state.clone())
        };
        let domains = self.faith_change_domains(&old_state, &new_state);
        self.change_log.country(domains, tag);
        if old_state.isolation != new_state.isolation {
            self.invalidate_daimyo_overlord(tag);
        }
        self.clamp_country_army_morale(tag);
        true
    }

    fn push_faith_diagnostic(&mut self, tag: &str, date: GameDate, code: &str, message: String) {
        if self.government_diagnostics().iter().any(|diagnostic| {
            diagnostic.tag == tag && diagnostic.code == code && diagnostic.message == message
        }) {
            return;
        }
        World::push_government_diagnostic(self, tag, date, code, message);
    }

    fn faith_change_domains(
        &self,
        old: &FaithResourceState,
        new: &FaithResourceState,
    ) -> DirtyDomains {
        let mut domains = DirtyDomains::FAITH | DirtyDomains::SCRIPT | DirtyDomains::MODIFIERS;
        let rules = &self.script_catalog.faith_rules;
        if old.isolation != new.isolation {
            for level in [old.isolation_level(), new.isolation_level()]
                .into_iter()
                .flatten()
            {
                if let Some(segment) = rules.isolationism.get(level as usize) {
                    for &(key, _) in &segment.modifiers {
                        domains.insert(modifier_key_domains(key));
                    }
                }
            }
            domains.insert(
                DirtyDomains::DIPLOMACY
                    | DirtyDomains::MONARCH_PWR
                    | DirtyDomains::TREASURY
                    | DirtyDomains::MILITARY
                    | DirtyDomains::GOVERNMENT_MECHANICS,
            );
        }
        if old.doom_twelfths != new.doom_twelfths {
            domains = domains
                | DirtyDomains::GOVERNMENT_MECHANICS
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::MONARCH_PWR;
        }
        let kind_of = |state: &FaithResourceState| {
            state
                .balance
                .map(FaithBalance::kind)
                .or_else(|| (!state.active_foci.is_empty()).then_some(FaithResourceKind::Fervor))
        };
        for kind in [kind_of(old), kind_of(new)].into_iter().flatten() {
            match kind {
                FaithResourceKind::Piety => {
                    domains.insert(
                        DirtyDomains::TREASURY
                            | DirtyDomains::ESTATES
                            | DirtyDomains::MANPOWER
                            | DirtyDomains::MILITARY
                            | DirtyDomains::PROVINCE_ECO,
                    );
                }
                FaithResourceKind::Karma => {
                    domains.insert(DirtyDomains::DIPLOMACY | DirtyDomains::MILITARY);
                }
                FaithResourceKind::Harmony | FaithResourceKind::Fervor => {
                    let segments: &[&str] = if kind == FaithResourceKind::Harmony {
                        &["high_harmony", "low_harmony"]
                    } else {
                        &["fervor"]
                    };
                    for id in segments {
                        if let Some(segment) = rules.passive.get(*id) {
                            for (key, _) in &segment.modifiers {
                                domains = domains | modifier_key_domains(*key);
                            }
                        }
                    }
                }
                FaithResourceKind::ChurchPower => {}
            }
        }
        if old.active_foci != new.active_foci {
            for id in old.active_foci.iter().chain(new.active_foci.iter()) {
                if let Some(focus) = rules.foci.get(id) {
                    for (key, _) in &focus.effect_modifiers {
                        domains = domains | modifier_key_domains(*key);
                    }
                }
            }
        }
        domains
    }

    fn compute_faith_monthly_core(
        &self,
        tag: &str,
        inputs: FaithMonthlyInputs<'_>,
        detail: &mut Option<Vec<FaithMonthlySource>>,
    ) -> Result<FaithMonthlyCore, FaithBlock> {
        let FaithMonthlyInputs {
            kind,
            religion,
            bounds,
            date,
            humans,
        } = inputs;
        let rules = &self.script_catalog.faith_rules;
        let state = &self
            .country(tag)
            .ok_or(FaithBlock::UnknownCountry)?
            .faith_resources;
        let current = stored_truth_micro(state, kind, bounds)?;
        validate_focus_shape(state, kind, rules)?;
        let mut income = IncomeAccumulator::new(
            kind == FaithResourceKind::Harmony,
            i128::from(date.month()),
            detail.take(),
        );
        if kind == FaithResourceKind::Harmony
            && let Some(base) = rules.params.harmony.yearly_increase_micro
            && base != 0
        {
            let source = income.detail.is_some().then_some(ModifierSource::BaseRule);
            income.push(IncomeCategory::DeclaredBase, i128::from(base), source)?;
        }
        for (segment, declared) in &rules.static_income {
            let Some(&value_micro) = declared.values.get(&kind) else {
                continue;
            };
            match declared.support.status {
                FaithSupportStatus::Blocked => return Err(FaithBlock::UnsupportedRule),
                FaithSupportStatus::Deferred => continue,
                FaithSupportStatus::Supported | FaithSupportStatus::Partial => {}
            }
            let Some(condition) = declared.condition else {
                continue;
            };
            if condition.is_deferred() {
                continue;
            }
            let Some((numerator, denominator)) = self.income_condition_factor(tag, condition, date)
            else {
                continue;
            };
            if numerator == 0 {
                continue;
            }
            let amount = checked_round_half_away(
                i128::from(value_micro)
                    .checked_mul(numerator)
                    .ok_or(FaithBlock::Overflow)?,
                denominator,
            )
            .ok_or(FaithBlock::Overflow)?;
            let category = if condition == FaithIncomeCondition::Base {
                IncomeCategory::DeclaredBase
            } else {
                IncomeCategory::Condition
            };
            let source = income
                .detail
                .is_some()
                .then(|| ModifierSource::FaithResource {
                    religion: religion.to_owned(),
                    kind,
                    section: segment.clone(),
                });
            income.push(category, amount, source)?;
        }
        // 加速以期初方向计入，普通月增减在同一期不能改变本期方向。
        if kind == FaithResourceKind::Piety && current != 0 {
            let accelerator = self
                .country_modifier_breakdown(tag, ModifierKey::MonthlyPietyAccelerator)
                .ok_or(FaithBlock::UnknownCountry)?;
            for entry in accelerator.entries {
                let ModifierValue::Flat(amount) = entry.value else {
                    return Err(FaithBlock::InvalidValue);
                };
                let micro = money_to_micro_exact(amount).ok_or(FaithBlock::InvalidValue)?;
                income.push(
                    IncomeCategory::External,
                    i128::from(micro) * i128::from(current.signum()),
                    Some(entry.source),
                )?;
            }
        }
        let income_key = faith_income_modifier_key(kind);
        let breakdown = self
            .country_modifier_breakdown(tag, income_key)
            .ok_or(FaithBlock::UnknownCountry)?;
        // Fixed-point net monarch income, then unity and additive percentage sources.
        let mut church_base = 0;
        if kind == FaithResourceKind::ChurchPower {
            let points = self
                .monthly_monarch_power(tag)
                .ok_or(FaithBlock::Inactive)?;
            // 显式反向段与其他百分比加算，清空段也要覆盖缺省统一度因子。
            let unity = if rules.passive.contains_key("inverse_religious_unity") {
                1000
            } else {
                i128::from(self.religious_unity_permille(tag).unwrap_or(0))
            };
            let rate = i128::from(rules.church.rate_micro);
            let mut total = 0;
            for (name, points) in ["ADM", "DIP", "MIL"].into_iter().zip(points) {
                let amount = i128::from(points) * rate;
                total += amount;
                income.push(
                    IncomeCategory::DeclaredBase,
                    amount,
                    Some(ModifierSource::FaithResource {
                        religion: religion.into(),
                        kind,
                        section: name.into(),
                    }),
                )?;
            }
            church_base = round_half_away(total.max(0) * unity, 1000);
            income.push(
                IncomeCategory::Condition,
                church_base - total,
                Some(ModifierSource::FaithResource {
                    religion: religion.into(),
                    kind,
                    section: "religious_unity".into(),
                }),
            )?;
        }
        for entry in breakdown.entries {
            if kind == FaithResourceKind::ChurchPower {
                let ModifierValue::Permille(rate) = entry.value else {
                    return Err(FaithBlock::InvalidValue);
                };
                income.push(
                    IncomeCategory::External,
                    round_half_away(church_base * i128::from(rate), 1000),
                    Some(entry.source),
                )?;
                continue;
            }
            let amount = match entry.value {
                ModifierValue::Flat(amount) => amount,
                ModifierValue::Permille(_) => return Err(FaithBlock::InvalidValue),
            };
            let micro = money_to_micro_exact(amount).ok_or(FaithBlock::InvalidValue)?;
            if micro == 0 {
                continue;
            }
            let source = income.detail.is_some().then_some(entry.source);
            income.push(IncomeCategory::External, i128::from(micro), source)?;
        }
        let totals = income.finish()?;
        let declared_base_micro = totals.declared_base;
        let condition_micro = totals.condition;
        let external_micro = totals.external;
        let gross_income_micro = totals.gross;
        *detail = totals.detail;
        let raw = i128::from(current)
            .checked_add(i128::from(gross_income_micro))
            .ok_or(FaithBlock::Overflow)?;
        let clamped = raw.clamp(i128::from(bounds.min), i128::from(bounds.max));
        let clipped = clamped != raw;
        let available = i64::try_from(clamped).map_err(|_| FaithBlock::Overflow)?;
        let mut stopped_foci = Vec::new();
        let mut projected_foci = BTreeSet::new();
        let mut renewal_total = 0i128;
        if kind == FaithResourceKind::Fervor && !state.active_foci.is_empty() {
            let eval = Evaluator::new(self, date, humans);
            let scope = ScopeContext::country(tag);
            for id in &state.active_foci {
                let Some(focus) = rules.foci.get(id) else {
                    return Err(FaithBlock::InvalidState);
                };
                if !focus.is_action_supported() || focus.potential_false {
                    return Err(FaithBlock::InvalidState);
                }
                let eligible = eval.eval_tri(&scope, &focus.potential) == TriBool::True
                    && eval.eval_tri(&scope, &focus.trigger) == TriBool::True;
                if !eligible {
                    stopped_foci.push(FervorFocusStop {
                        focus_id: id.clone(),
                        reason: FervorFocusChangeReason::EligibilityLost,
                    });
                    continue;
                }
                let Some(cost) = focus.cost_micro.filter(|cost| *cost >= 0) else {
                    return Err(FaithBlock::UnsupportedRule);
                };
                renewal_total = renewal_total
                    .checked_add(i128::from(cost))
                    .ok_or(FaithBlock::Overflow)?;
                projected_foci.insert(id.clone());
            }
        }
        let renewal_micro = i64::try_from(renewal_total).map_err(|_| FaithBlock::Overflow)?;
        let (renewal_paid_micro, projected_micro, insufficient) = if renewal_micro == 0 {
            (0, available, false)
        } else if available >= renewal_micro {
            (
                renewal_micro,
                available
                    .checked_sub(renewal_micro)
                    .ok_or(FaithBlock::Overflow)?,
                false,
            )
        } else {
            for id in &projected_foci {
                stopped_foci.push(FervorFocusStop {
                    focus_id: id.clone(),
                    reason: FervorFocusChangeReason::Insufficient,
                });
            }
            projected_foci.clear();
            (0, available, true)
        };
        stopped_foci.sort_by(|a, b| a.focus_id.cmp(&b.focus_id));
        Ok(FaithMonthlyCore {
            current_micro: current,
            declared_base_micro,
            condition_micro,
            external_micro,
            gross_income_micro,
            available_micro: available,
            clipped,
            renewal_micro,
            renewal_paid_micro,
            projected_micro,
            projected_foci,
            stopped_foci,
            insufficient,
        })
    }

    fn income_condition_factor(
        &self,
        tag: &str,
        condition: FaithIncomeCondition,
        date: GameDate,
    ) -> Option<(i128, i128)> {
        use FaithIncomeCondition::*;
        let country = self.country(tag)?;
        Some(match condition {
            Base => (1, 1),
            PositiveStability => (i128::from(country.stability.max(0)), 1),
            NegativeStability => (i128::from(country.stability.min(0)), 1),
            Prestige => (i128::from(country.prestige_milli), 100_000),
            ReligiousUnity => (
                i128::from(self.religious_unity_permille(tag).unwrap_or(0)),
                1_000,
            ),
            Peace => {
                if self.wars_of(tag).next().is_none() {
                    (1, 1)
                } else {
                    (0, 1)
                }
            }
            Bankruptcy => (
                if country
                    .finances
                    .bankrupt_until()
                    .is_some_and(|until| date < until)
                {
                    1
                } else {
                    0
                },
                1,
            ),
            DefenderOfFaith => (i128::from(self.is_defender_of_faith(tag).ok()?), 1),
            Devotion => (i128::from(self.devotion_offset_milli(tag)?), 100_000),
        })
    }
}

impl World {
    fn defender_rules(&self, religion: &str) -> Result<&DefenderOfFaithRules, DefenderError> {
        let rules = &self.script_catalog.faith_rules;
        let defender = rules
            .defender_of_faith
            .as_ref()
            .ok_or(DefenderError::MissingRules)?;
        let feature = rules
            .feature(religion)
            .ok_or(DefenderError::UnknownReligion)?;
        let group = rules
            .group(&feature.group)
            .ok_or(DefenderError::MissingRules)?;
        if group.defender_of_faith != Some(true) {
            return Err(DefenderError::NotAllowed);
        }
        Ok(defender)
    }

    fn defender_religion(&self, tag: &str) -> Result<&str, DefenderError> {
        self.country(tag)
            .ok_or(DefenderError::UnknownCountry)?
            .religion
            .as_deref()
            .ok_or(DefenderError::UnknownReligion)
    }

    fn check_defender_country(&self, tag: &str) -> Result<(), DefenderError> {
        if !self.is_playable_country(tag) {
            return Err(DefenderError::Landless);
        }
        if self.diplomacy.subject(tag).is_some() {
            return Err(DefenderError::Subject);
        }
        Ok(())
    }

    /// 脚本谓词查询 FROM 国家是否为现任守护者。国家不存在、国教未知、
    /// 缺少规则或教派不允许担任时返回 `Err`。在规则可用的教派中，
    /// 附庸、无地国和其他未持有者均返回 `Ok(false)`。
    /// 声称时由 `claim_defender_of_faith` 区分 `Subject` 与 `Landless`。
    pub fn is_defender_of_faith(&self, tag: &str) -> Result<bool, DefenderError> {
        let religion = self.defender_religion(tag)?;
        self.defender_rules(religion)?;
        Ok(self
            .faith_resources(tag)
            .and_then(FaithResourceState::current_defender_term)
            .is_some_and(|term| term.religion == religion && term.holder == tag)
            && self.check_defender_country(tag).is_ok())
    }

    pub fn defender_of_faith_holder(
        &self,
        religion: &str,
    ) -> Result<Option<&DefenderOfFaithTerm>, DefenderError> {
        self.defender_rules(religion)?;
        Ok(self.country_entries().find_map(|(tag, country)| {
            let term = country.faith_resources().current_defender_term()?;
            (term.religion == religion && self.is_defender_of_faith(tag) == Ok(true))
                .then_some(term)
        }))
    }

    fn current_defender_tier<'a>(
        &self,
        rules: &'a DefenderOfFaithRules,
        religion: &str,
    ) -> Option<&'a DefenderOfFaithTier> {
        let countries = self
            .landed_country_tags()
            .filter(|tag| {
                self.defender_religion(tag) == Ok(religion)
                    && self.check_defender_country(tag).is_ok()
            })
            .count();
        rules.tier(countries)
    }

    /// 按宗教 ID 查询现有独立有地国家对应的守护者档位，头衔空缺时也可查询。
    /// 未启用 Emperor、教派未启用、宗教组不允许或无匹配档位时返回 `None`。
    pub fn defender_tier_for_religion(&self, religion: &str) -> Option<u8> {
        if !self.script_catalog.enabled_dlcs.contains("Emperor")
            || !self.enabled_religions.contains(religion)
        {
            return None;
        }
        self.current_defender_tier(self.defender_rules(religion).ok()?, religion)
            .map(|tier| tier.level)
    }

    /// 只有现任持有人有档位。同教共享修正不授予头衔。
    pub fn defender_of_faith_tier(&self, tag: &str) -> Result<Option<u8>, DefenderError> {
        if !self.is_defender_of_faith(tag)? {
            return Ok(None);
        }
        let religion = self.defender_religion(tag)?;
        self.current_defender_tier(self.defender_rules(religion)?, religion)
            .map(|tier| Some(tier.level))
            .ok_or(DefenderError::MissingRules)
    }

    pub fn claim_defender_of_faith(
        &mut self,
        tag: &str,
        date: GameDate,
    ) -> Result<(), DefenderError> {
        let religion = self.defender_religion(tag)?;
        let rules = self.defender_rules(religion)?;
        self.check_defender_country(tag)?;
        let country = self.country(tag).expect("known claimant");
        let cost = rules.cost;
        let protected_until = date
            .checked_add_months(rules.protection_months)
            .ok_or(DefenderError::InvalidDate)?;
        let last = self
            .country_entries()
            .flat_map(|(_, c)| &c.faith_resources().defender_terms)
            .filter(|term| term.religion == religion)
            .max_by_key(|term| term.generation);
        let mut generation = 1;
        let mut previous = None;
        if let Some(term) = last {
            if date < term.lost_on.unwrap_or(term.acquired_on) {
                return Err(DefenderError::InvalidDate);
            }
            generation = term.generation + 1;
            if term.lost_on.is_none() {
                if self.is_defender_of_faith(&term.holder)? {
                    if term.holder == tag {
                        return Err(DefenderError::AlreadyHolder);
                    }
                    if date < term.protected_until {
                        return Err(DefenderError::Protected);
                    }
                    let incumbent = self.country(&term.holder).expect("current defender");
                    if country.prestige_milli <= incumbent.prestige_milli {
                        return Err(DefenderError::InsufficientPrestige);
                    }
                }
                previous = Some(term.holder.clone());
            }
        }
        if country.finances.treasury() < cost {
            return Err(DefenderError::InsufficientFunds);
        }
        let religion = religion.to_owned();
        let country = self.country_mut(tag).expect("known claimant");
        country.finances.spend(cost);
        country
            .faith_resources
            .defender_terms
            .push(DefenderOfFaithTerm {
                religion: religion.clone(),
                holder: tag.to_owned(),
                acquired_on: date,
                generation,
                protected_until,
                lost_on: None,
            });
        self.change_log.country(DirtyDomains::TREASURY, tag);
        // 新任先就位，再刷新旧任士气，避免共享修正在交接中短暂消失。
        if let Some(previous) = previous {
            self.end_defender_term(&previous, date);
        }
        self.refresh_defender_modifiers(&religion);
        Ok(())
    }

    /// 由战争答复在核实护教召唤与对应战争后调用。普通拒盟不走这里。
    /// 失去称号不需要扣费。重领不清除旧惩罚，下一次有效拒绝刷新同名期限。
    pub fn refuse_defender_call(&mut self, tag: &str, date: GameDate) -> Result<(), DefenderError> {
        if !self.is_defender_of_faith(tag)? {
            return Err(DefenderError::NotHolder);
        }
        let term = self
            .faith_resources(tag)
            .and_then(FaithResourceState::current_defender_term)
            .ok_or(DefenderError::NotHolder)?;
        if date < term.acquired_on {
            return Err(DefenderError::InvalidDate);
        }
        let religion = term.religion.clone();
        let id = FaithResourceRules::DEFENDER_REFUSAL;
        if let Some(days) = self.defender_rules(&religion)?.refusal_penalty_days
            && days > 0
            && !self.script_catalog.ambiguous_modifiers.contains(id)
            && self.script_catalog.modifiers.get(id).is_some_and(|def| {
                def.invalid_keys.is_empty()
                    && (!def.values.is_empty() || !def.power_values.is_empty())
            })
        {
            // AddModifier 在写入前检查截止日期；出错时原任期仍有效。
            self.script_change(
                &ScopeContext::country(tag),
                &crate::script::EffectStmt::AddModifier {
                    id: id.into(),
                    duration: Some(days),
                    hidden: false,
                },
                date,
                None,
            )
            .map_err(|err| match err {
                crate::script::ScriptError::InvalidDate => DefenderError::InvalidDate,
                _ => DefenderError::MissingRules,
            })?;
        }
        self.end_defender_term(tag, date);
        self.refresh_defender_modifiers(&religion);
        Ok(())
    }

    fn end_defender_term(&mut self, tag: &str, date: GameDate) {
        if let Some(term) = self.country_mut(tag).and_then(|country| {
            country
                .faith_resources
                .defender_terms
                .iter_mut()
                .rev()
                .find(|term| term.lost_on.is_none())
        }) {
            term.lost_on = Some(date);
            self.prune_defender_calls(date);
            self.invalidate_defender_country(tag);
        }
    }

    fn invalidate_defender_country(&mut self, tag: &str) {
        let mut domains = DirtyDomains::FAITH
            | DirtyDomains::SCRIPT
            | DirtyDomains::MODIFIERS
            | DirtyDomains::GOVERNMENT_MECHANICS;
        if let Some(rules) = &self.script_catalog.faith_rules.defender_of_faith {
            for tier in &rules.tiers {
                for (key, _) in tier.modifiers.iter().chain(&tier.same_faith_modifiers) {
                    domains.insert(modifier_key_domains(*key));
                }
            }
        }
        self.change_log.country(domains, tag);
        self.clamp_country_army_morale(tag);
    }

    fn refresh_defender_modifiers(&mut self, religion: &str) {
        let Ok(rules) = self.defender_rules(religion) else {
            return;
        };
        let shared = rules
            .tiers
            .iter()
            .any(|tier| !tier.same_faith_modifiers.is_empty());
        let tags: Vec<_> = self
            .country_entries()
            .filter(|(_, c)| {
                c.religion.as_deref() == Some(religion)
                    && (shared || c.faith_resources().current_defender_term().is_some())
            })
            .map(|(tag, _)| tag.clone())
            .collect();
        for tag in tags {
            self.invalidate_defender_country(&tag);
        }
    }

    fn collect_defender_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let Some(rules) = &self.script_catalog.faith_rules.defender_of_faith else {
            return;
        };
        let Ok(religion) = self.defender_religion(tag) else {
            return;
        };
        let own = self
            .faith_resources(tag)
            .and_then(FaithResourceState::current_defender_term);
        let term = if let Some(term) = own {
            if self.is_defender_of_faith(tag) != Ok(true) {
                return;
            }
            term
        } else {
            if !rules
                .tiers
                .iter()
                .any(|tier| tier.same_faith_modifiers.iter().any(|(k, _)| *k == key))
                || !self.is_playable_country(tag)
            {
                return;
            }
            let Ok(Some(term)) = self.defender_of_faith_holder(religion) else {
                return;
            };
            term
        };
        let Some(tier) = self.current_defender_tier(rules, religion) else {
            return;
        };
        for (scope, modifiers) in [
            ("modifier", &tier.modifiers),
            ("same_faith_modifier", &tier.same_faith_modifiers),
        ] {
            if scope == "modifier" && term.holder != tag {
                continue;
            }
            for &(declared, value) in modifiers {
                if declared == key && !modifier_value_is_zero(value) {
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::Religion {
                            id: format!(
                                "{religion}/{}/{}/{}/{scope}",
                                tier.id, term.holder, term.generation
                            ),
                        },
                        value,
                    });
                }
            }
        }
    }

    pub fn capture_defender_of_faith(&self) -> DefenderOfFaithState {
        let mut terms: Vec<_> = self
            .country_entries()
            .flat_map(|(_, c)| c.faith_resources().defender_terms.iter().cloned())
            .collect();
        terms.sort_by(|a, b| (&a.religion, a.generation).cmp(&(&b.religion, b.generation)));
        DefenderOfFaithState { terms }
    }

    /// 在归属、外交、国教与规则均已就绪后恢复。空表不补历史，也不再次扣款。
    pub fn restore_defender_of_faith(
        &mut self,
        state: DefenderOfFaithState,
        date: GameDate,
    ) -> Result<(), DefenderError> {
        let mut previous: Option<&DefenderOfFaithTerm> = None;
        for (i, term) in state.terms.iter().enumerate() {
            let invalid = |reason| DefenderError::InvalidTerm(i, reason);
            let rules = self
                .defender_rules(&term.religion)
                .map_err(|_| invalid("religion"))?;
            if self.country(&term.holder).is_none() {
                return Err(invalid("holder"));
            }
            if term.acquired_on > date
                || term
                    .lost_on
                    .is_some_and(|end| end < term.acquired_on || end > date)
                || term.acquired_on.checked_add_months(rules.protection_months)
                    != Some(term.protected_until)
            {
                return Err(invalid("dates"));
            }
            if term.lost_on.is_none()
                && (self.defender_religion(&term.holder) != Ok(&term.religion)
                    || self.check_defender_country(&term.holder).is_err())
            {
                return Err(invalid("ineligible holder"));
            }
            if previous.is_some_and(|prev| prev.religion > term.religion) {
                return Err(invalid("religion order"));
            }
            match previous.filter(|prev| prev.religion == term.religion) {
                Some(prev)
                    if prev.generation + 1 == term.generation
                        && prev.lost_on.is_some_and(|end| end <= term.acquired_on) => {}
                None if term.generation == 1 => {}
                _ => return Err(invalid("generation or overlapping terms")),
            }
            previous = Some(term);
        }
        let mut religions = BTreeSet::new();
        let old: Vec<_> = self
            .country_entries()
            .filter(|(_, c)| !c.faith_resources().defender_terms.is_empty())
            .map(|(tag, _)| tag.clone())
            .collect();
        for tag in &old {
            let country = self.country_mut(tag).expect("known holder");
            for term in country.faith_resources.defender_terms.drain(..) {
                religions.insert(term.religion);
            }
        }
        for term in state.terms {
            religions.insert(term.religion.clone());
            self.country_mut(&term.holder)
                .expect("validated holder")
                .faith_resources
                .defender_terms
                .push(term);
        }
        for tag in old {
            self.invalidate_defender_country(&tag);
        }
        for religion in religions {
            self.refresh_defender_modifiers(&religion);
        }
        Ok(())
    }
}

struct FaithMonthlyCore {
    current_micro: i64,
    declared_base_micro: i64,
    condition_micro: i64,
    external_micro: i64,
    gross_income_micro: i64,
    available_micro: i64,
    clipped: bool,
    renewal_micro: i64,
    renewal_paid_micro: i64,
    projected_micro: i64,
    projected_foci: BTreeSet<String>,
    stopped_foci: Vec<FervorFocusStop>,
    insufficient: bool,
}

struct FaithMonthlyInputs<'a> {
    kind: FaithResourceKind,
    religion: &'a str,
    bounds: ValidBounds,
    date: GameDate,
    humans: Option<&'a [&'a str]>,
}

struct IncomeTotals {
    declared_base: i64,
    condition: i64,
    external: i64,
    gross: i64,
    detail: Option<Vec<FaithMonthlySource>>,
}

#[derive(Clone, Copy)]
enum IncomeCategory {
    DeclaredBase,
    Condition,
    External,
}

struct IncomeAccumulator {
    yearly: bool,
    month: i128,
    prefix: i128,
    previous_monthly: i128,
    total: i128,
    declared_base: i128,
    condition: i128,
    external: i128,
    detail: Option<Vec<FaithMonthlySource>>,
}

impl IncomeAccumulator {
    fn new(yearly: bool, month: i128, detail: Option<Vec<FaithMonthlySource>>) -> Self {
        Self {
            yearly,
            month,
            prefix: 0,
            previous_monthly: 0,
            total: 0,
            declared_base: 0,
            condition: 0,
            external: 0,
            detail,
        }
    }

    fn push(
        &mut self,
        category: IncomeCategory,
        amount: i128,
        source: Option<ModifierSource>,
    ) -> Result<(), FaithBlock> {
        let monthly = if self.yearly {
            let prefix = self
                .prefix
                .checked_add(amount)
                .ok_or(FaithBlock::Overflow)?;
            let current = yearly_prefix_monthly(prefix, self.month).ok_or(FaithBlock::Overflow)?;
            let component = current
                .checked_sub(self.previous_monthly)
                .ok_or(FaithBlock::Overflow)?;
            self.prefix = prefix;
            self.previous_monthly = current;
            component
        } else {
            self.total = self.total.checked_add(amount).ok_or(FaithBlock::Overflow)?;
            amount
        };
        let bucket = match category {
            IncomeCategory::DeclaredBase => &mut self.declared_base,
            IncomeCategory::Condition => &mut self.condition,
            IncomeCategory::External => &mut self.external,
        };
        *bucket = bucket.checked_add(monthly).ok_or(FaithBlock::Overflow)?;
        if let (Some(detail), Some(source)) = (&mut self.detail, source)
            && monthly != 0
        {
            detail.push(FaithMonthlySource {
                source,
                amount_micro: i64::try_from(monthly).map_err(|_| FaithBlock::Overflow)?,
            });
        }
        Ok(())
    }

    fn finish(self) -> Result<IncomeTotals, FaithBlock> {
        let gross = if self.yearly {
            self.previous_monthly
        } else {
            self.total
        };
        Ok(IncomeTotals {
            declared_base: i64::try_from(self.declared_base).map_err(|_| FaithBlock::Overflow)?,
            condition: i64::try_from(self.condition).map_err(|_| FaithBlock::Overflow)?,
            external: i64::try_from(self.external).map_err(|_| FaithBlock::Overflow)?,
            gross: i64::try_from(gross).map_err(|_| FaithBlock::Overflow)?,
            detail: self.detail,
        })
    }
}

fn yearly_prefix_monthly(prefix: i128, month: i128) -> Option<i128> {
    let current = checked_round_half_away(prefix.checked_mul(month)?, 12)?;
    let previous = checked_round_half_away(prefix.checked_mul(month - 1)?, 12)?;
    current.checked_sub(previous)
}

fn checked_round_half_away(numerator: i128, denominator: i128) -> Option<i128> {
    if denominator == 0 {
        return None;
    }
    let negative = (numerator < 0) != (denominator < 0);
    let numerator = numerator.checked_abs()?;
    let denominator = denominator.checked_abs()?;
    let quotient = numerator.checked_div(denominator)?;
    let remainder = numerator.checked_rem(denominator)?;
    let magnitude = if remainder.checked_mul(2)? >= denominator {
        quotient.checked_add(1)?
    } else {
        quotient
    };
    if negative {
        magnitude.checked_neg()
    } else {
        Some(magnitude)
    }
}

fn stored_truth_micro(
    state: &FaithResourceState,
    kind: FaithResourceKind,
    bounds: ValidBounds,
) -> Result<i64, FaithBlock> {
    match state.balance {
        Some(balance) => {
            if balance.kind != kind
                || balance.micro < bounds.min
                || balance.micro > bounds.max
                || balance.micro == bounds.default
            {
                Err(FaithBlock::InvalidState)
            } else {
                Ok(balance.micro)
            }
        }
        None => Ok(bounds.default),
    }
}

fn validate_focus_shape(
    state: &FaithResourceState,
    kind: FaithResourceKind,
    rules: &FaithResourceRules,
) -> Result<(), FaithBlock> {
    if state.active_foci.is_empty() {
        return Ok(());
    }
    if kind != FaithResourceKind::Fervor {
        return Err(FaithBlock::InvalidState);
    }
    for id in &state.active_foci {
        match rules.foci.get(id) {
            Some(focus) if focus.is_action_supported() && !focus.potential_false => {}
            _ => return Err(FaithBlock::InvalidState),
        }
    }
    Ok(())
}

fn faith_income_modifier_key(kind: FaithResourceKind) -> ModifierKey {
    match kind {
        FaithResourceKind::Piety => ModifierKey::MonthlyPiety,
        FaithResourceKind::Karma => ModifierKey::MonthlyKarma,
        FaithResourceKind::Harmony => ModifierKey::YearlyHarmony,
        FaithResourceKind::Fervor => ModifierKey::MonthlyFervorIncrease,
        FaithResourceKind::ChurchPower => ModifierKey::ChurchPowerModifier,
    }
}

fn money_to_micro_exact(value: Money) -> Option<i64> {
    let scaled = value.checked_mul(Money::from(crate::FAITH_MICRO_PER_UNIT))?;
    if scaled != scaled.trunc() {
        return None;
    }
    i64::try_from(scaled).ok()
}

fn modifier_value_is_zero(value: ModifierValue) -> bool {
    match value {
        ModifierValue::Flat(amount) => amount.is_zero(),
        ModifierValue::Permille(permille) => permille == 0,
    }
}

fn scale_faith_modifier(
    value: ModifierValue,
    numerator: i128,
    denominator: i128,
) -> Option<ModifierValue> {
    match value {
        ModifierValue::Flat(amount) => {
            let micro = money_to_micro_exact(amount)?;
            let scaled =
                checked_round_half_away(i128::from(micro).checked_mul(numerator)?, denominator)?;
            let scaled = i64::try_from(scaled).ok()?;
            Some(ModifierValue::Flat(Money::new(scaled, 6)))
        }
        ModifierValue::Permille(permille) => {
            let scaled =
                checked_round_half_away(i128::from(permille).checked_mul(numerator)?, denominator)?;
            Some(ModifierValue::Permille(i64::try_from(scaled).ok()?))
        }
    }
}

fn loyalty_target(key: ModifierKey) -> ModifierKey {
    use ModifierKey::*;
    match key {
        PietyChurchLoyaltyModifier => ChurchLoyaltyModifier,
        PietyDhimmiLoyaltyModifier => DhimmiLoyaltyModifier,
        other => other,
    }
}

fn faith_modifier_keys_for(rules: &FaithResourceRules) -> BTreeSet<ModifierKey> {
    let mut keys = BTreeSet::new();
    keys.extend(
        rules
            .isolationism
            .iter()
            .flat_map(|l| l.modifiers.iter().map(|(k, _)| *k)),
    );
    if let Some(defender) = &rules.defender_of_faith {
        for tier in &defender.tiers {
            keys.extend(
                tier.modifiers
                    .iter()
                    .chain(&tier.same_faith_modifiers)
                    .map(|(key, _)| *key),
            );
        }
    }
    for segment in [
        "doom",
        "devotion",
        "religious_unity",
        "inverse_religious_unity",
        "fervor",
        "high_harmony",
        "low_harmony",
        "positive_piety",
        "negative_piety",
        "karma_just_right",
        "karma_too_high",
        "karma_too_low",
    ] {
        if let Some(passive) = rules.passive.get(segment)
            && matches!(
                passive.support.status,
                FaithSupportStatus::Supported | FaithSupportStatus::Partial
            )
        {
            keys.extend(
                passive
                    .modifiers
                    .iter()
                    .map(|(key, _)| loyalty_target(*key)),
            );
        }
    }
    for a in rules.church.aspects.values() {
        keys.extend(a.modifiers.iter().map(|(k, _)| *k));
    }
    for focus in rules.foci.values() {
        if focus.is_action_supported() && !focus.potential_false {
            keys.extend(focus.effect_modifiers.iter().map(|(key, _)| *key));
        }
    }
    keys
}

fn modifier_key_domains(key: ModifierKey) -> DirtyDomains {
    use ModifierKey::*;
    match key {
        LandMoraleModifier
        | NavalMoraleModifier
        | Discipline
        | InfantryPower
        | CavalryPower
        | ArtilleryPower
        | Defensiveness
        | LandForcelimitFlat
        | LandForcelimitModifier
        | NavalForcelimitFlat
        | NavalForcelimitModifier
        | ManpowerRecoverySpeed
        | GlobalManpowerModifier
        | GlobalManpower => DirtyDomains::MILITARY | DirtyDomains::MANPOWER,
        TradeEfficiency
        | GlobalTradePower
        | GoodsProducedModifier
        | GoodsProducedFlat
        | GlobalTariffs
        | VassalIncome
        | ProductionEfficiency
        | LocalProductionEfficiency => {
            DirtyDomains::TRADE | DirtyDomains::TREASURY | DirtyDomains::PROVINCE_ECO
        }
        GlobalTaxModifier
        | GlobalTaxIncome
        | DevelopmentCost
        | LocalDevelopmentCost
        | TechnologyCost
        | IdeaCost
        | BuildCost
        | BuildTime
        | StabilityCostModifier
        | AllPowerCost
        | WarExhaustion
        | MonthlyAutonomyChange
        | LocalAutonomyEffect
        | GlobalAutonomy
        | HarshTreatmentCost
        | CoreCreationCost
        | YearsOfNationalism => DirtyDomains::TREASURY | DirtyDomains::PROVINCE_ECO,
        GlobalUnrest | LocalUnrest => DirtyDomains::REBELS | DirtyDomains::PROVINCE_ECO,
        AllEstateLoyaltyEquilibrium | AllEstateInfluenceModifier => DirtyDomains::ESTATES,
        DiplomaticReputation
        | ImproveRelationModifier
        | DiplomaticUpkeep
        | DiplomaticAnnexationCost
        | AeImpact => DirtyDomains::DIPLOMACY,
        EmbracementCost => DirtyDomains::INSTITUTIONS,
        ToleranceOwn
        | ToleranceHeretic
        | ToleranceHeathen
        | GlobalMissionaryStrength
        | GlobalHereticMissionaryStrength => DirtyDomains::PROVINCE_ECO,
        _ => DirtyDomains::EMPTY,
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

impl World {
    pub(super) fn migrate_defender(&mut self, m: &crate::identity::Move) {
        for term in &mut self
            .country_mut(&m.new.tag)
            .unwrap()
            .faith_resources
            .defender_terms
        {
            if term.lost_on.is_none() {
                m.tag(&mut term.holder)
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/faith_defender_tests.rs"]
mod defender_tests;

#[cfg(test)]
#[path = "../../tests/unit/world/faith_piety_tests.rs"]
mod piety_tests;
