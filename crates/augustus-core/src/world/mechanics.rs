// SPDX-License-Identifier: GPL-3.0-only

//! 政府机制的私有国家状态与共享结构校验。
//!
//! 本模块在状态层固定稀疏台账、定点单位与不变量；月结、资源写入、报价和
//! 交互事务由后续实现接入同一结构校验，存档与网络补丁共用这里的规则。

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::government::{
    DEFAULT_MODIFIER_END_MILLI, PowerModifierKind, PowerModifierValueKind, SupportGapCode,
};
use crate::script::{Evaluator, ScopeContext, TriBool};
use crate::unique_map::UniqueMap;
use crate::{
    DirtyDomains as D, EventSink, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, Money,
};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::government::mechanics::power_calibration_block;
use crate::government::{GovernmentMechanicDef, GovernmentRules, MechanicPower};
use crate::{
    Country, GameDate, InteractionExpectation, InteractionPaymentExpectation,
    POWER_MICRO_PER_POINT, POWER_MILLI_PER_POINT, World,
};

/// 每毫点资源对应的微点数（1 毫点 = 1000 微点）。
pub const POWER_MICRO_PER_MILLI: i64 = POWER_MICRO_PER_POINT / POWER_MILLI_PER_POINT;
/// 余数绝对值上界（不含）：余数表示不足 1 毫点的微点尾数。
pub const POWER_REMAINDER_LIMIT: i64 = POWER_MICRO_PER_MILLI;

/// 君主技能换算为每月资源微点的引擎系数。
///
/// 蓝图 §3.3 要求以原版实机差分确认斜率后再启用；当前尚未获得实机证据，
/// 因此不猜测系数。月增分解显式报告 `ruler_unverified`，基础与脚本写入照常结算。
pub const RULER_MONTHLY_MICRO_PER_SKILL: Option<i64> = None;

/// 单个政府资源的离散写入种类；Set/Add/Spend/Freeze/Unfreeze/Reset/Monthly 分开处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerChange {
    /// 增量写入（毫点），正增量按同一资源当前 Gain 修正结算一次。
    AddMilli(i64),
    /// 明确覆盖为指定值（毫点），余数清零。
    SetMilli(i64),
    /// 严格支付指定价格（毫点），余额真值不足时失败且不修改状态。
    SpendMilli(i64),
    /// 冻结：后续月增不落地，Set/Add/Spend 被拒绝。
    Freeze,
    Unfreeze,
    /// 生命周期重置到声明初值，保留冻结标志，不触发端点。
    Reset,
    /// 月结写入（微点增量），冻结时实际为 0。
    MonthlyMicro(i64),
    /// 增量写入（毫点），不施加资源收益修正。
    AddUnscaledMilli(i64),
}

/// 云端点边沿。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerEdge {
    Max,
    Min,
}

/// 稳定的政府机制阻断码，脚本与命令只暴露这一层。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MechanicBlock {
    NoPermission,
    UnknownCountry,
    UnknownMechanic,
    UnknownPower,
    AmbiguousPower,
    UnknownInteraction,
    AmbiguousInteraction,
    InvalidScope,
    Inactive,
    UnknownGate,
    Unsupported,
    UnsupportedTrigger,
    UnsupportedEffect,
    UnsupportedCost,
    MissingCooldownSemantics,
    TriggerFailed,
    Cooldown,
    Frozen,
    InsufficientPower,
    Overflow,
    Cycle,
    StaleQuote,
    InvalidState,
    UncalibratedGain,
    EndpointFailed,
}

impl MechanicBlock {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::NoPermission => "mechanic.no_permission",
            Self::UnknownCountry => "mechanic.unknown_country",
            Self::UnknownMechanic => "mechanic.unknown_mechanic",
            Self::UnknownPower => "mechanic.unknown_power",
            Self::AmbiguousPower => "mechanic.ambiguous_power",
            Self::UnknownInteraction => "mechanic.unknown_interaction",
            Self::AmbiguousInteraction => "mechanic.ambiguous_interaction",
            Self::InvalidScope => "mechanic.invalid_scope",
            Self::Inactive => "mechanic.inactive",
            Self::UnknownGate => "mechanic.unknown_gate",
            Self::Unsupported => "mechanic.unsupported_effect",
            Self::UnsupportedTrigger => "mechanic.unsupported_trigger",
            Self::UnsupportedEffect => "mechanic.unsupported_effect",
            Self::UnsupportedCost => "mechanic.unsupported_cost",
            Self::MissingCooldownSemantics => "mechanic.missing_cooldown_semantics",
            Self::TriggerFailed => "mechanic.trigger_failed",
            Self::Cooldown => "mechanic.cooldown",
            Self::Frozen => "mechanic.frozen",
            Self::InsufficientPower => "mechanic.insufficient_power",
            Self::Overflow => "mechanic.overflow",
            Self::Cycle => "mechanic.cycle",
            Self::StaleQuote => "mechanic.stale_quote",
            Self::InvalidState => "mechanic.invalid_state",
            Self::UncalibratedGain => "mechanic.uncalibrated_gain",
            Self::EndpointFailed => "mechanic.endpoint_failed",
        }
    }
}

/// 政府机制读写与结算的详细错误；脚本层映射为稳定的 [`MechanicBlock`]。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MechanicError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("unknown government mechanic `{mechanic}`")]
    UnknownMechanic { mechanic: String },
    #[error("mechanic `{mechanic}` has no power `{power}`")]
    UnknownPower { mechanic: String, power: String },
    #[error("mechanic `{mechanic}` has ambiguous power `{power}`")]
    AmbiguousPower { mechanic: String, power: String },
    #[error("mechanic `{mechanic}` has no interaction `{interaction}`")]
    UnknownInteraction {
        mechanic: String,
        interaction: String,
    },
    #[error("mechanic `{mechanic}` has ambiguous interaction `{interaction}`")]
    AmbiguousInteraction {
        mechanic: String,
        interaction: String,
    },
    #[error("government mechanic scope is invalid")]
    InvalidScope,
    #[error("mechanic `{mechanic}` power `{power}` is inactive")]
    Inactive { mechanic: String, power: String },
    #[error("mechanic `{mechanic}` power `{power}` has an unknown gate")]
    UnknownGate { mechanic: String, power: String },
    #[error("mechanic `{mechanic}` power `{power}` has unsupported capability {first:?}")]
    Unsupported {
        mechanic: String,
        power: String,
        first: SupportGapCode,
    },
    #[error("mechanic `{mechanic}` power `{power}` is frozen")]
    Frozen { mechanic: String, power: String },
    #[error(
        "insufficient power: required {required_milli} milli, available {available_micro} micro"
    )]
    InsufficientPower {
        required_milli: i64,
        available_micro: i64,
    },
    #[error("government mechanic arithmetic overflowed")]
    Overflow,
    #[error("government mechanic interaction has no permission")]
    NoPermission,
    #[error("mechanic `{mechanic}` power `{power}` evaluation cycle")]
    Cycle { mechanic: String, power: String },
    #[error("mechanic `{mechanic}` interaction `{interaction}` trigger is not satisfied")]
    TriggerFailed {
        mechanic: String,
        interaction: String,
    },
    #[error("mechanic `{mechanic}` interaction `{interaction}` is on cooldown until {ready_on}")]
    Cooldown {
        mechanic: String,
        interaction: String,
        ready_on: GameDate,
    },
    #[error("mechanic `{mechanic}` interaction `{interaction}` quote is stale")]
    StaleQuote {
        mechanic: String,
        interaction: String,
    },
    #[error("mechanic `{mechanic}` interaction `{interaction}` is blocked: {block:?}")]
    Blocked {
        mechanic: String,
        interaction: String,
        block: MechanicBlock,
    },
    #[error("mechanic `{mechanic}` interaction `{interaction}` produced no observable change")]
    NoObservableEffect {
        mechanic: String,
        interaction: String,
    },
    #[error("mechanic `{mechanic}` power `{power}` has uncalibrated gain combination")]
    UncalibratedGain { mechanic: String, power: String },
    #[error("invalid government mechanic state: {0}")]
    InvalidState(String),
    #[error("mechanic endpoint failed: {detail}")]
    EndpointFailed { detail: String },
}

impl MechanicError {
    pub fn block(&self) -> MechanicBlock {
        match self {
            Self::UnknownCountry => MechanicBlock::UnknownCountry,
            Self::UnknownMechanic { .. } => MechanicBlock::UnknownMechanic,
            Self::UnknownPower { .. } => MechanicBlock::UnknownPower,
            Self::AmbiguousPower { .. } => MechanicBlock::AmbiguousPower,
            Self::UnknownInteraction { .. } => MechanicBlock::UnknownInteraction,
            Self::AmbiguousInteraction { .. } => MechanicBlock::AmbiguousInteraction,
            Self::InvalidScope => MechanicBlock::InvalidScope,
            Self::Inactive { .. } => MechanicBlock::Inactive,
            Self::UnknownGate { .. } => MechanicBlock::UnknownGate,
            Self::Unsupported { first, .. } => match first {
                SupportGapCode::UnsupportedTrigger | SupportGapCode::UnknownGate => {
                    MechanicBlock::UnsupportedTrigger
                }
                SupportGapCode::UnsupportedEffect
                | SupportGapCode::UnsupportedEvent
                | SupportGapCode::UnverifiedEvent
                | SupportGapCode::CyclicEvent
                | SupportGapCode::EmptyEffect
                | SupportGapCode::UnknownReference => MechanicBlock::UnsupportedEffect,
                SupportGapCode::MissingCostAmount
                | SupportGapCode::NegativeCost
                | SupportGapCode::UnsupportedCost => MechanicBlock::UnsupportedCost,
                SupportGapCode::AmbiguousCooldownToken => MechanicBlock::AmbiguousInteraction,
                SupportGapCode::MissingCooldownSemantics => MechanicBlock::MissingCooldownSemantics,
                _ => MechanicBlock::Unsupported,
            },
            Self::Frozen { .. } => MechanicBlock::Frozen,
            Self::InsufficientPower { .. } => MechanicBlock::InsufficientPower,
            Self::Overflow => MechanicBlock::Overflow,
            Self::NoPermission => MechanicBlock::NoPermission,
            Self::Cycle { .. } => MechanicBlock::Cycle,
            Self::TriggerFailed { .. } => MechanicBlock::TriggerFailed,
            Self::Cooldown { .. } => MechanicBlock::Cooldown,
            Self::StaleQuote { .. } => MechanicBlock::StaleQuote,
            Self::Blocked { block, .. } => *block,
            Self::NoObservableEffect { .. } => MechanicBlock::UnsupportedEffect,
            Self::UncalibratedGain { .. } => MechanicBlock::UncalibratedGain,
            Self::InvalidState(_) => MechanicBlock::InvalidState,
            Self::EndpointFailed { .. } => MechanicBlock::EndpointFailed,
        }
    }

    pub fn error_code(&self) -> &'static str {
        self.block().error_code()
    }
}

/// 单个资源在权威世界中的只读余额视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PowerBalanceView {
    pub country: String,
    pub mechanic_id: String,
    pub power_id: String,
    pub value_milli: i64,
    pub remainder_micro: i16,
    pub frozen: bool,
    pub min_milli: i64,
    pub max_milli: i64,
    pub default_milli: i64,
}

/// 月增分项中的一条真实来源修正。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PowerMonthlySource {
    pub source: ModifierSource,
    pub kind: PowerModifierValueKind,
    pub amount_micro: i64,
}

/// 当月月增的完整只读分解；报价、月结与测试共用同一函数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PowerMonthlyBreakdown {
    pub country: String,
    pub mechanic_id: String,
    pub power_id: String,
    pub balance: PowerBalanceView,
    pub base_micro: i64,
    pub ruler_micro: i64,
    pub ruler_unverified: bool,
    pub development_micro: i64,
    pub monthly_sources_micro: i64,
    pub suppressed_monthly_sources_micro: i64,
    pub raw_monthly_micro: i64,
    /// 冻结或硬边界截断后的实际写入增量。
    pub monthly_micro: i64,
    pub projected_value_milli: i64,
    pub projected_remainder_micro: i16,
    pub held_frozen: bool,
    pub capped: bool,
    pub increases_with_global: bool,
    pub gain_micro: i64,
    pub sources: Vec<PowerMonthlySource>,
    pub edge: Option<PowerEdge>,
}

/// 一次资源写入的结果与端点边沿。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PowerChangeOutcome {
    pub balance: PowerBalanceView,
    pub old_value_milli: i64,
    pub old_remainder_micro: i16,
    pub new_value_milli: i64,
    pub new_remainder_micro: i16,
    pub changed: bool,
    pub edge: Option<PowerEdge>,
}

/// 交互动作的只读权威报价；查询、合法动作与提交共用同一函数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentInteractionQuote {
    pub country: String,
    pub mechanic_id: String,
    pub interaction_id: String,
    pub eligible: Option<bool>,
    pub supported: bool,
    pub available: bool,
    pub block: Option<MechanicBlock>,
    pub expected: Option<InteractionExpectation>,
    pub cost_type: Option<String>,
    pub cost_milli: Option<i64>,
    pub affordable: Option<bool>,
    pub ready_on: Option<GameDate>,
    pub cooldown_years: Option<u32>,
    pub cooldown_desc: Option<String>,
    /// 动作效果类别范围（有序去重），不包含条件树或原始参数。
    pub effect_keys: Vec<String>,
    pub missing: Vec<String>,
}

/// 月结前为单个国家计划的稀疏写入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedPowerWrite {
    pub mechanic_id: String,
    pub power_id: String,
    pub value_milli: i64,
    pub remainder_micro: i16,
    pub frozen: bool,
}

thread_local! {
    static MECHANIC_WINDOW_STACK: RefCell<Vec<(String, String, String, usize)>> =
        const { RefCell::new(Vec::new()) };
}

fn round_half_away(numerator: i128, denominator: i128) -> Option<i128> {
    if denominator == 0 {
        return None;
    }
    let negative = (numerator < 0) ^ (denominator < 0);
    let n = numerator.checked_abs()?;
    let d = denominator.checked_abs()?;
    let quotient = n.checked_div(d)?;
    let remainder = n.checked_rem(d)?;
    let magnitude = if remainder.checked_mul(2)? >= d {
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

fn truth_micro(balance: PowerBalance) -> Option<i128> {
    i128::from(balance.value_milli)
        .checked_mul(i128::from(POWER_MICRO_PER_MILLI))?
        .checked_add(i128::from(balance.remainder_micro))
}

fn store_from_truth(truth: i128, _frozen: bool) -> Option<(i64, i16)> {
    let value = truth.checked_div(i128::from(POWER_MICRO_PER_MILLI))?;
    let remainder = truth.checked_rem(i128::from(POWER_MICRO_PER_MILLI))?;
    Some((i64::try_from(value).ok()?, i16::try_from(remainder).ok()?))
}

fn bounds_truth(power: &MechanicPower) -> Option<(i128, i128)> {
    let min = power.effective_min();
    let max = power.max;
    if min > max {
        return None;
    }
    Some((
        i128::from(min).checked_mul(i128::from(POWER_MICRO_PER_MILLI))?,
        i128::from(max).checked_mul(i128::from(POWER_MICRO_PER_MILLI))?,
    ))
}

fn money_to_micro(value: Money) -> Option<i128> {
    let mantissa = value.mantissa();
    let scale = value.scale();
    if scale <= 6 {
        mantissa.checked_mul(10i128.pow(6 - scale))
    } else {
        Some(mantissa / 10i128.pow(scale - 6))
    }
}

fn money_from_micro(micro: i128) -> Option<Money> {
    i64::try_from(micro).ok().map(|value| Money::new(value, 6))
}

fn scale_flat(value: Money, ratio_num: i128, ratio_den: i128) -> Option<Money> {
    let micro = money_to_micro(value)?;
    let scaled = round_half_away(micro.checked_mul(ratio_num)?, ratio_den)?;
    money_from_micro(scaled)
}

fn scale_permille(value: i64, ratio_num: i128, ratio_den: i128) -> Option<i64> {
    let scaled = round_half_away(i128::from(value).checked_mul(ratio_num)?, ratio_den)?;
    i64::try_from(scaled).ok()
}

fn scale_power_amount(amount: i64, ratio_num: i128, ratio_den: i128) -> Option<i64> {
    let scaled = round_half_away(i128::from(amount).checked_mul(ratio_num)?, ratio_den)?;
    i64::try_from(scaled).ok()
}

fn scale_modifier_value(
    value: ModifierValue,
    ratio_num: i128,
    ratio_den: i128,
) -> Option<ModifierValue> {
    match value {
        ModifierValue::Flat(amount) => Some(ModifierValue::Flat(scale_flat(
            amount, ratio_num, ratio_den,
        )?)),
        ModifierValue::Permille(permille) => Some(ModifierValue::Permille(scale_permille(
            permille, ratio_num, ratio_den,
        )?)),
    }
}

fn window_ratio(
    modifier: &crate::government::PowerModifier,
    balance: PowerBalance,
) -> Option<(i128, i128)> {
    let truth = truth_micro(balance)?;
    let start = i128::from(modifier.start_value.unwrap_or(0))
        .checked_mul(i128::from(POWER_MICRO_PER_MILLI))?;
    let end = i128::from(modifier.end_value.unwrap_or(DEFAULT_MODIFIER_END_MILLI))
        .checked_mul(i128::from(POWER_MICRO_PER_MILLI))?;
    match modifier.kind {
        PowerModifierKind::Range => {
            if start > end {
                return None;
            }
            (truth >= start && truth <= end).then_some((1, 1))
        }
        PowerModifierKind::Scaled | PowerModifierKind::ReverseScaled => {
            if start == end {
                return None;
            }
            let low = start.min(end);
            let high = start.max(end);
            if modifier.extend_beyond_value == Some(false) && (truth < low || truth > high) {
                return Some((0, 1));
            }
            let mut numerator = truth.checked_sub(start)?;
            let mut denominator = end.checked_sub(start)?;
            if denominator < 0 {
                numerator = numerator.checked_neg()?;
                denominator = denominator.checked_neg()?;
            }
            let clamped = numerator.clamp(0, denominator);
            if modifier.kind == PowerModifierKind::ReverseScaled {
                Some((denominator.checked_sub(clamped)?, denominator))
            } else {
                Some((clamped, denominator))
            }
        }
    }
}

/// 单个政府资源的余额、微点余数与冻结标志。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowerBalance {
    /// 千分点余额（1 点 = 1000 毫点）。
    pub value_milli: i64,
    /// 不足 1 毫点的微点尾数，绝对值必须小于 1000。
    pub remainder_micro: i16,
    /// 冻结时禁止写入且月增不落地。
    pub frozen: bool,
}

impl PowerBalance {
    pub const fn new(value_milli: i64, remainder_micro: i16, frozen: bool) -> Self {
        Self {
            value_milli,
            remainder_micro,
            frozen,
        }
    }

    /// 精确真值（微点）；乘法溢出时返回 `None`。
    pub fn truth_micro(self) -> Option<i64> {
        self.value_milli
            .checked_mul(POWER_MICRO_PER_MILLI)?
            .checked_add(i64::from(self.remainder_micro))
    }

    /// 是否与声明初值三元组相同（此类行不得写入稀疏台账）。
    pub fn is_declared_default(self, power: &MechanicPower) -> bool {
        self.value_milli == power.effective_default() && self.remainder_micro == 0 && !self.frozen
    }
}

/// 国家私有的政府机制台账。仅保存偏离声明初值的值、非零余数、冻结项和期限。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct GovernmentMechanicState {
    pub powers: BTreeMap<String, BTreeMap<String, PowerBalance>>,
    pub cooldowns: BTreeMap<String, GameDate>,
    pub interaction_serial: u64,
}

impl GovernmentMechanicState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 迁移产生的空行必须同时满足空表与零序号。
    pub fn is_empty(&self) -> bool {
        self.powers.is_empty() && self.cooldowns.is_empty() && self.interaction_serial == 0
    }

    /// 只读查询某个资源的稀疏余额行；缺行由调用方按声明初值解释。
    pub fn power(&self, mechanic_id: &str, power_id: &str) -> Option<&PowerBalance> {
        self.powers.get(mechanic_id)?.get(power_id)
    }

    /// 只读查询某个冷却键的可用日期。
    pub fn cooldown(&self, token: &str) -> Option<GameDate> {
        self.cooldowns.get(token).copied()
    }
}

impl<'de> Deserialize<'de> for GovernmentMechanicState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct StateVisitor;

        impl<'de> Visitor<'de> for StateVisitor {
            type Value = GovernmentMechanicState;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a government mechanic state map")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut powers: Option<BTreeMap<String, BTreeMap<String, PowerBalance>>> = None;
                let mut cooldowns: Option<BTreeMap<String, GameDate>> = None;
                let mut interaction_serial: Option<u64> = None;
                while let Some(key) = access.next_key::<String>()? {
                    match key.as_str() {
                        "powers" => {
                            if powers.is_some() {
                                return Err(de::Error::duplicate_field("powers"));
                            }
                            let UniqueMap(groups) =
                                access.next_value::<UniqueMap<UniqueMap<PowerBalance>>>()?;
                            powers = Some(
                                groups
                                    .into_iter()
                                    .map(|(mechanic, UniqueMap(powers))| (mechanic, powers))
                                    .collect(),
                            );
                        }
                        "cooldowns" => {
                            if cooldowns.is_some() {
                                return Err(de::Error::duplicate_field("cooldowns"));
                            }
                            let UniqueMap(rows) = access.next_value::<UniqueMap<GameDate>>()?;
                            cooldowns = Some(rows);
                        }
                        "interaction_serial" => {
                            if interaction_serial.is_some() {
                                return Err(de::Error::duplicate_field("interaction_serial"));
                            }
                            interaction_serial = Some(access.next_value::<u64>()?);
                        }
                        other => {
                            return Err(de::Error::unknown_field(
                                other,
                                &["powers", "cooldowns", "interaction_serial"],
                            ));
                        }
                    }
                }
                Ok(GovernmentMechanicState {
                    powers: powers.ok_or_else(|| de::Error::missing_field("powers"))?,
                    cooldowns: cooldowns.ok_or_else(|| de::Error::missing_field("cooldowns"))?,
                    interaction_serial: interaction_serial
                        .ok_or_else(|| de::Error::missing_field("interaction_serial"))?,
                })
            }
        }

        deserializer.deserialize_struct(
            "GovernmentMechanicState",
            &["powers", "cooldowns", "interaction_serial"],
            StateVisitor,
        )
    }
}

/// 政府机制私有台账的结构校验失败原因。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MechanicStateError {
    #[error("government mechanic state references unknown mechanic `{0}`")]
    UnknownMechanic(String),
    #[error("government mechanic `{mechanic}` references unknown power `{power}`")]
    UnknownPower { mechanic: String, power: String },
    #[error("government mechanic `{mechanic}` references ambiguous power `{power}`")]
    AmbiguousPower { mechanic: String, power: String },
    #[error("government mechanic `{0}` has an empty power table")]
    EmptyPowerTable(String),
    #[error("government mechanic `{mechanic}` power `{power}` is out of declared bounds")]
    OutOfRange { mechanic: String, power: String },
    #[error("government mechanic `{mechanic}` power `{power}` has a non-canonical remainder")]
    InvalidRemainder { mechanic: String, power: String },
    #[error("government mechanic `{mechanic}` power `{power}` stores a redundant default row")]
    RedundantDefaultRow { mechanic: String, power: String },
    #[error("cooldown token `{0}` is not declared by any interaction")]
    UnknownCooldownToken(String),
    #[error("cooldown token `{0}` has no positive-year declaration")]
    CooldownWithoutPositiveSource(String),
    #[error("cooldown token `{0}` has an expired or unreachable ready date")]
    InvalidCooldownDate(String),
}

/// 校验政府机制私有台账的结构与不变量。
///
/// 校验只读取声明与状态，不评估 `available`、授予或触发条件；失去资格后保留的
/// 休眠行在定义仍然有效时合法。`date` 是当前已提交日界，冷却必须严格晚于该日，
/// 且不得晚于该 token 最大有效声明年限推得的日期。
pub fn validate_mechanic_state(
    rules: &GovernmentRules,
    state: &GovernmentMechanicState,
    date: GameDate,
) -> Result<(), MechanicStateError> {
    for (mechanic_id, powers) in &state.powers {
        if powers.is_empty() {
            return Err(MechanicStateError::EmptyPowerTable(mechanic_id.clone()));
        }
        let Some(def) = rules.mechanic(mechanic_id) else {
            return Err(MechanicStateError::UnknownMechanic(mechanic_id.clone()));
        };
        for (power_id, balance) in powers {
            validate_power_balance(mechanic_id, power_id, def, *balance)?;
        }
    }
    if state.cooldowns.is_empty() {
        return Ok(());
    }
    let mut declared: BTreeSet<&str> = BTreeSet::new();
    let mut max_years: BTreeMap<&str, u32> = BTreeMap::new();
    for mechanic in rules.mechanics.values() {
        for interaction in &mechanic.interactions {
            let token = interaction
                .cooldown_token
                .as_deref()
                .unwrap_or(interaction.id.as_str());
            declared.insert(token);
            if let Some(years) = interaction.cooldown_years.filter(|&years| years > 0) {
                max_years
                    .entry(token)
                    .and_modify(|current| *current = (*current).max(years))
                    .or_insert(years);
            }
        }
    }
    for (token, ready_on) in &state.cooldowns {
        if !declared.contains(token.as_str()) {
            return Err(MechanicStateError::UnknownCooldownToken(token.clone()));
        }
        let Some(&years) = max_years.get(token.as_str()) else {
            return Err(MechanicStateError::CooldownWithoutPositiveSource(
                token.clone(),
            ));
        };
        let months = years
            .checked_mul(12)
            .ok_or_else(|| MechanicStateError::InvalidCooldownDate(token.clone()))?;
        let Some(latest) = date.checked_add_months(months) else {
            // 日历末端溢出时只允许到日历最后一天。
            let latest = GameDate::new(i16::MAX, 12, 31).expect("valid calendar end");
            if *ready_on <= date || *ready_on > latest {
                return Err(MechanicStateError::InvalidCooldownDate(token.clone()));
            }
            continue;
        };
        if *ready_on <= date || *ready_on > latest {
            return Err(MechanicStateError::InvalidCooldownDate(token.clone()));
        }
    }
    Ok(())
}

fn validate_power_balance(
    mechanic_id: &str,
    power_id: &str,
    def: &GovernmentMechanicDef,
    balance: PowerBalance,
) -> Result<(), MechanicStateError> {
    let Some(power) = def.power(power_id) else {
        return Err(if def.is_ambiguous_power(power_id) {
            MechanicStateError::AmbiguousPower {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
            }
        } else {
            MechanicStateError::UnknownPower {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
            }
        });
    };
    let remainder = i64::from(balance.remainder_micro);
    let limit = POWER_REMAINDER_LIMIT - 1;
    let invalid_remainder = || MechanicStateError::InvalidRemainder {
        mechanic: mechanic_id.to_owned(),
        power: power_id.to_owned(),
    };
    if !(-limit..=limit).contains(&remainder) {
        return Err(invalid_remainder());
    }
    // 非零商与余数不得异号；零商允许正负余数。
    if balance.value_milli != 0 && remainder != 0 && (balance.value_milli < 0) != (remainder < 0) {
        return Err(invalid_remainder());
    }
    let min = power.effective_min();
    let max = power.max;
    let out_of_range = || MechanicStateError::OutOfRange {
        mechanic: mechanic_id.to_owned(),
        power: power_id.to_owned(),
    };
    if min > max {
        return Err(out_of_range());
    }
    let min_truth = min
        .checked_mul(POWER_MICRO_PER_MILLI)
        .ok_or_else(out_of_range)?;
    let max_truth = max
        .checked_mul(POWER_MICRO_PER_MILLI)
        .ok_or_else(out_of_range)?;
    let truth = balance.truth_micro().ok_or_else(out_of_range)?;
    if truth < min_truth || truth > max_truth {
        return Err(out_of_range());
    }
    if balance.is_declared_default(power) {
        return Err(MechanicStateError::RedundantDefaultRow {
            mechanic: mechanic_id.to_owned(),
            power: power_id.to_owned(),
        });
    }
    Ok(())
}

impl World {
    /// 只读查看某国的政府机制私有台账。
    pub fn government_mechanics(&self, tag: &str) -> Option<&GovernmentMechanicState> {
        self.country(tag).map(Country::government_mechanics)
    }

    fn stored_power_balance(
        &self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        power: &MechanicPower,
    ) -> PowerBalance {
        self.country(tag)
            .and_then(|country| country.government_mechanics.power(mechanic_id, power_id))
            .copied()
            .unwrap_or_else(|| PowerBalance::new(power.effective_default(), 0, false))
    }

    fn require_power_support(
        &self,
        mechanic_id: &str,
        power_id: &str,
        power: &MechanicPower,
    ) -> Result<(), MechanicError> {
        let report = self
            .script_catalog
            .runtime_power_support(mechanic_id, power_id);
        if !report.supported {
            return Err(MechanicError::Unsupported {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
                first: report.first_block.unwrap_or(SupportGapCode::UnsupportedKey),
            });
        }
        if let Some(first) = power_calibration_block(power) {
            return Err(MechanicError::Unsupported {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
                first,
            });
        }
        Ok(())
    }

    fn eligible_power_balance(
        &self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        power: &MechanicPower,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<PowerBalance, MechanicError> {
        match self.has_government_mechanic_at(tag, mechanic_id, date, humans) {
            Some(true) => Ok(self.stored_power_balance(tag, mechanic_id, power_id, power)),
            Some(false) => Err(MechanicError::Inactive {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
            }),
            None => Err(MechanicError::UnknownGate {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
            }),
        }
    }

    fn balance_view(
        &self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        power: &MechanicPower,
        balance: PowerBalance,
    ) -> PowerBalanceView {
        PowerBalanceView {
            country: tag.to_owned(),
            mechanic_id: mechanic_id.to_owned(),
            power_id: power_id.to_owned(),
            value_milli: balance.value_milli,
            remainder_micro: balance.remainder_micro,
            frozen: balance.frozen,
            min_milli: power.effective_min(),
            max_milli: power.max,
            default_milli: power.effective_default(),
        }
    }

    fn write_power_row(
        &mut self,
        tag: &str,
        mechanic_id: &str,
        power: &MechanicPower,
        balance: PowerBalance,
    ) {
        let Some(country) = self.countries.get_mut(tag) else {
            return;
        };
        let state = &mut country.government_mechanics;
        if balance.is_declared_default(power) {
            if let Some(powers) = state.powers.get_mut(mechanic_id) {
                powers.remove(&power.id);
                if powers.is_empty() {
                    state.powers.remove(mechanic_id);
                }
            }
        } else {
            state
                .powers
                .entry(mechanic_id.to_owned())
                .or_default()
                .insert(power.id.clone(), balance);
        }
    }

    /// 只读获取某国某资源的权威余额；未授予或未知资格返回明确阻断。
    pub fn power_balance(
        &self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<PowerBalanceView, MechanicError> {
        self.country(tag).ok_or(MechanicError::UnknownCountry)?;
        let catalog = self.script_catalog.clone();
        let rules = &catalog.government_rules;
        let (_, power) = lookup_power(rules, mechanic_id, power_id)?;
        let power = power.clone();
        self.require_power_support(mechanic_id, power_id, &power)?;
        let balance =
            self.eligible_power_balance(tag, mechanic_id, power_id, &power, date, humans)?;
        Ok(self.balance_view(tag, mechanic_id, power_id, &power, balance))
    }

    pub(super) fn owned_land_development(&self, tag: &str) -> Result<i64, MechanicError> {
        let mut total: i64 = 0;
        for id in self.owned_land_provinces(tag) {
            let development = self
                .province(id)
                .and_then(|province| province.development.total())
                .unwrap_or(0);
            total = total
                .checked_add(i64::try_from(development).map_err(|_| MechanicError::Overflow)?)
                .ok_or(MechanicError::Overflow)?;
        }
        Ok(total)
    }

    pub(super) fn country_power_basis(
        &self,
        tag: &str,
        id: &str,
        date: GameDate,
    ) -> Option<(Money, ModifierSource)> {
        use ModifierSource as S;
        let c = self.country(tag)?;
        if let Some(&basis) = self.script_catalog.country_power_bases.get(id) {
            let ratio = self.live_power_ratio(tag, id, basis)?;
            return (!ratio.is_zero()).then(|| (ratio, S::GovernmentBasis { id: id.into() }));
        }
        let level = c.stability;
        let basis = match id {
            "doom" => (
                Money::new(self.doom_micro(tag)?, 8),
                S::GovernmentBasis { id: id.into() },
            ),
            "knowledge_sharing" if self.sharing_institution(tag, date).is_some() => {
                (Money::ONE, S::GovernmentBasis { id: id.into() })
            }
            "war_exhaustion" => (
                Money::new(c.war_exhaustion_milli.into(), 3),
                S::WarExhaustion,
            ),
            "stability" => (Money::from(level), S::Stability { level }),
            "absolutism"
                if c.absolutism_milli > 0
                    && self.is_absolutism_active()
                    && !self.uses_revolutionary_zeal(tag) =>
            {
                (
                    Money::new(c.absolutism_milli.into(), 5),
                    S::Absolutism {
                        permille: c.absolutism_milli / 100,
                    },
                )
            }
            "in_golden_era"
                if self
                    .ages
                    .countries
                    .get(tag)?
                    .golden_age_until
                    .is_some_and(|until| date < until) =>
            {
                (Money::ONE, S::GoldenEra)
            }
            "positive_stability" if level > 0 => (Money::from(level), S::Stability { level }),
            "negative_stability" if level < 0 => (Money::from(level), S::Stability { level }),
            "prestige" => (Money::new(c.prestige_milli.into(), 5), S::Prestige),
            "legitimacy"
                if !self.uses_meritocracy(tag) && self.active_government_asset(tag).is_none() =>
            {
                (
                    Money::new(i64::from(c.legitimacy_milli) - 50_000, 5),
                    S::Legitimacy,
                )
            }
            "ruler_adm" | "ruler_dip" | "ruler_mil" => {
                let monarch = c.monarch.as_ref()?;
                let skill = match id {
                    "ruler_adm" => monarch.adm,
                    "ruler_dip" => monarch.dip,
                    _ => monarch.mil,
                };
                (Money::from(skill), S::GovernmentBasis { id: id.into() })
            }
            "power_projection" => (
                Money::new(self.power_projection(tag).into(), 2),
                S::PowerProjection,
            ),
            "devotion" => (
                Money::new(self.devotion_offset_milli(tag)?, 5),
                S::GovernmentBasis { id: id.into() },
            ),
            "horde_unity" | "country_development" => {
                let (ModifierKey::YearlyHordeUnity, milli) = self.active_government_balance(tag)?
                else {
                    return None;
                };
                let ratio = if id == "horde_unity" {
                    Money::new(i64::from(milli) - 50_000, 5)
                } else {
                    let scale = self.government_progress_rules().development_scale;
                    if scale <= 0 {
                        return None;
                    }
                    Money::from(self.owned_land_development(tag).ok()?) / Money::from(scale)
                };
                (ratio, S::GovernmentBasis { id: id.into() })
            }
            "republican_tradition" | "inverse_republican_tradition" => {
                let (key, milli) = self.active_government_balance(tag)?;
                let ratio = Money::new(milli.into(), 5);
                let weight = match (id, key) {
                    ("republican_tradition", ModifierKey::YearlyRepublicanTradition) => ratio,
                    ("inverse_republican_tradition", ModifierKey::YearlyRepublicanTradition) => {
                        Money::ONE - ratio
                    }
                    _ => return None,
                };
                (weight, S::GovernmentBasis { id: id.into() })
            }
            "inflation" => (c.finances.inflation, S::Inflation),
            "corruption" => (
                self.corruption(tag)? / Money::from(100),
                S::Celestial { id: id.into() },
            ),
            "bankruptcy"
                if c.finances
                    .bankrupt_until()
                    .is_some_and(|until| date < until) =>
            {
                (Money::ONE, S::Bankruptcy)
            }
            "war" if self.wars_of(tag).next().is_some() => (Money::ONE, S::WarStatus),
            "peace" if self.wars_of(tag).next().is_none() => (Money::ONE, S::PeaceStatus),
            _ => return None,
        };
        (!basis.0.is_zero()).then_some(basis)
    }

    fn live_power_ratio(
        &self,
        tag: &str,
        id: &str,
        basis: crate::script::CountryPowerBasis,
    ) -> Option<Money> {
        use crate::script::CountryPowerBasis::*;
        match basis {
            OtherGroupProvinces => {
                let count = self
                    .owned_land_provinces(tag)
                    .filter(|&id| self.culture_status(id) == Some(crate::CultureStatus::OtherGroup))
                    .count();
                Some(Money::from(count))
            }
            ReligiousUnity => Some(Money::new(self.religious_unity_permille(tag)?.into(), 3)),
            // Emperor 档位声明与旧静态段互斥，即使持有头衔也不能借用旧段数值。
            DefenderOfFaith if self.script_catalog.enabled_dlcs.contains("Emperor") => None,
            DefenderOfFaith => self.is_defender_of_faith(tag).ok()?.then_some(Money::ONE),
            ToleranceOwn => self.country_tolerances(tag)[0],
            OverlordBenefit => Some(Money::from(self.overlord_benefit_count(tag, id))),
            TradeLeagueMembers => Some(Money::from(
                self.diplomacy.trade_league_members(tag).count(),
            )),
            AverageAutonomy | InverseAverageAutonomy => {
                let average = self.country_autonomy(tag).ok()?;
                let ratio = Money::from(average.numerator) / Money::from(average.denominator);
                Some(if basis == AverageAutonomy {
                    ratio
                } else {
                    Money::ONE - ratio
                })
            }
            AverageSubjectLibertyDesire | InverseOverseasSubjectLibertyDesire => {
                let inverse = basis == InverseOverseasSubjectLibertyDesire;
                let continent = |country: &str| {
                    let capital = self.country(country)?.capital?;
                    self.script_geography.get(&capital)?.continent.as_deref()
                };
                let mut count = 0u64;
                let mut sum = 0u64;
                let mut strengths = None;
                for (subject, tie) in &self.diplomacy.subjects {
                    if tie.overlord != tag || (inverse && continent(tag)? == continent(subject)?) {
                        continue;
                    }
                    let armies = strengths.get_or_insert_with(|| self.diplomatic_army_strength());
                    sum += u64::from(self.liberty_desire_with_strengths(subject, armies)?);
                    count += 1;
                }
                // 没有符合条件的属国时没有平均值，反向项也不凭空发放。
                let ratio = Money::from(sum).checked_div(Money::from(count * 100))?;
                Some(if inverse { Money::ONE - ratio } else { ratio })
            }
        }
    }

    fn power_modifier_totals(
        &self,
        tag: &str,
        settling: bool,
        power_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(i64, i64, Vec<PowerMonthlySource>), MechanicError> {
        let catalog = self.script_catalog.clone();
        let rules = &catalog.government_rules;
        let mut monthly: i128 = 0;
        let mut gain: i128 = 0;
        let mut sources = Vec::new();
        let add_value = |value: &crate::government::PowerModifierValue,
                         source: ModifierSource,
                         monthly: &mut i128,
                         gain: &mut i128,
                         sources: &mut Vec<PowerMonthlySource>|
         -> Result<(), MechanicError> {
            if value.power_id != power_id {
                return Ok(());
            }
            match value.kind {
                PowerModifierValueKind::Monthly => {
                    *monthly = monthly
                        .checked_add(i128::from(value.amount))
                        .ok_or(MechanicError::Overflow)?;
                }
                PowerModifierValueKind::Gain => {
                    *gain = gain
                        .checked_add(i128::from(value.amount))
                        .ok_or(MechanicError::Overflow)?;
                }
            }
            if value.amount != 0 {
                sources.push(PowerMonthlySource {
                    source,
                    kind: value.kind,
                    amount_micro: value.amount,
                });
            }
            Ok(())
        };
        if let Some(list) = self.script_state.country_modifiers.get(tag) {
            for modifier in list {
                if modifier.expires_on.is_some_and(|expires| date >= expires) {
                    continue;
                }
                let Some(def) = catalog.modifiers.get(&modifier.id) else {
                    continue;
                };
                let source = ModifierSource::TimedModifier {
                    id: modifier.id.clone(),
                };
                for value in &def.power_values {
                    add_value(value, source.clone(), &mut monthly, &mut gain, &mut sources)?;
                }
            }
        }
        if let Some(def) = catalog.modifiers.get("trade_company_strong")
            && !catalog.ambiguous_modifiers.contains("trade_company_strong")
            && def.power_values.iter().any(|v| v.power_id == power_id)
        {
            for region in self.strong_company_regions(tag) {
                for value in &def.power_values {
                    add_value(
                        value,
                        ModifierSource::TradeCompanyStrong {
                            region: region.clone(),
                        },
                        &mut monthly,
                        &mut gain,
                        &mut sources,
                    )?;
                }
            }
        }
        if matches!(
            power_id,
            "blood" | "persian_influence" | "arabic_trade_influence_power"
        ) {
            let mut apply = |source, amount| {
                add_value(
                    &crate::PowerModifierValue {
                        power_id: power_id.into(),
                        kind: PowerModifierValueKind::Monthly,
                        amount,
                    },
                    source,
                    &mut monthly,
                    &mut gain,
                    &mut sources,
                )
            };
            if power_id == "blood"
                && catalog.enabled_dlcs.contains("Rights of Man")
                && let Some(ruler) = self.officeholder(tag, super::court::Role::Ruler)
            {
                for id in ruler.office.traits.keys() {
                    if let Some(ModifierValue::Flat(rate)) = catalog
                        .ruler_personalities
                        .entries
                        .get(id)
                        .and_then(|entry| entry.modifiers.get(&ModifierKey::MonthlyBlood))
                    {
                        let amount = rate
                            .checked_mul(Money::from(POWER_MICRO_PER_POINT))
                            .and_then(|n| n.round().try_into().ok())
                            .ok_or(MechanicError::Overflow)?;
                        apply(ModifierSource::GovernmentBasis { id: id.clone() }, amount)?;
                    }
                }
            }
            if power_id == "persian_influence"
                && self.has_government_mechanic_at(tag, "persian_influence_mechanic", date, humans)
                    == Some(true)
            {
                for (kind, skill) in self.employed_advisor_levels(tag, date) {
                    if let Some(rate) = catalog.persian_advisors.get(kind) {
                        let amount = rate
                            .checked_mul(skill.into())
                            .ok_or(MechanicError::Overflow)?;
                        apply(ModifierSource::Advisor { id: kind.into() }, amount)?;
                    }
                }
                let mut ideas = ModifierAccumulator::new(ModifierKey::MonthlyPersianInfluence);
                self.collect_idea_modifiers(tag, ModifierKey::MonthlyPersianInfluence, &mut ideas);
                for row in ideas.finish().entries {
                    if let ModifierValue::Flat(rate) = row.value {
                        let amount = rate
                            .checked_mul(Money::from(POWER_MICRO_PER_POINT))
                            .and_then(|n| n.round().try_into().ok())
                            .ok_or(MechanicError::Overflow)?;
                        apply(row.source, amount)?;
                    }
                }
            }
            if matches!(power_id, "arabic_trade_influence_power" | "blood")
                && let Some(flags) = self.script_state.country_flags.get(tag)
            {
                let advisors = if power_id == "blood" {
                    &catalog.blood_advisors
                } else {
                    &catalog.trade_advisors
                };
                for (kind, skill) in self.employed_advisor_levels(tag, date) {
                    if let Some((flag, amount)) = advisors.get(kind)
                        && flags.contains(flag)
                    {
                        apply(
                            ModifierSource::Advisor { id: kind.into() },
                            amount
                                .checked_mul(skill.into())
                                .ok_or(MechanicError::Overflow)?,
                        )?;
                    }
                }
                if power_id == "arabic_trade_influence_power"
                    && let Some(state) = self.estates.countries.get(tag)
                {
                    for privilege in state.slots.values().flat_map(|slot| &slot.privileges) {
                        if let Some((flag, amount)) = catalog.trade_privileges.get(&privilege.id)
                            && flags.contains(flag)
                        {
                            apply(
                                ModifierSource::EstatePrivilege {
                                    privilege_id: privilege.id.clone(),
                                },
                                *amount,
                            )?;
                        }
                    }
                }
            }
        }
        if power_id == "russian_modernization"
            && self.has_government_mechanic_at(tag, "russian_modernization_mechanic", date, humans)
                == Some(true)
        {
            if let Some(state) = self.estates.countries.get(tag) {
                for privilege in state.slots.values().flat_map(|slot| &slot.privileges) {
                    if let Some(values) = catalog.modernization_privileges.get(&privilege.id) {
                        for value in values {
                            add_value(
                                value,
                                ModifierSource::EstatePrivilege {
                                    privilege_id: privilege.id.clone(),
                                },
                                &mut monthly,
                                &mut gain,
                                &mut sources,
                            )?;
                        }
                    }
                }
            }
            for (kind, amount) in self.foreign_advisor_growth(tag, date) {
                let value = crate::government::PowerModifierValue {
                    power_id: power_id.into(),
                    kind: PowerModifierValueKind::Monthly,
                    amount: amount.ok_or(MechanicError::Overflow)?,
                };
                add_value(
                    &value,
                    ModifierSource::Advisor { id: kind.into() },
                    &mut monthly,
                    &mut gain,
                    &mut sources,
                )?;
            }
        }
        if let Some(ids) = self.script_index.country_powers.get(power_id) {
            for id in ids {
                let Some((ratio, source)) = self.country_power_basis(tag, id, date) else {
                    continue;
                };
                for value in catalog.modifiers[id]
                    .power_values
                    .iter()
                    .filter(|v| v.power_id == power_id)
                {
                    let mut scaled = value.clone();
                    scaled.amount = Money::from(value.amount)
                        .checked_mul(ratio)
                        .and_then(|n| n.round().try_into().ok())
                        .ok_or(MechanicError::Overflow)?;
                    add_value(
                        &scaled,
                        source.clone(),
                        &mut monthly,
                        &mut gain,
                        &mut sources,
                    )?;
                }
            }
        }
        if let Some(ids) = self.script_index.tradition_powers.get(power_id)
            && let Some(state) = self.traditions(tag)
        {
            for id in ids {
                let Some(def) = catalog.modifiers.get(id) else {
                    continue;
                };
                let Some(balance_micro) = state.power_basis(id, settling.then_some(date)) else {
                    continue;
                };
                for value in &def.power_values {
                    if value.power_id != power_id || value.kind != PowerModifierValueKind::Monthly {
                        continue;
                    }
                    let mut scaled = value.clone();
                    // 传统这一来源先向零截到毫点；其他来源与账户余数仍按微点。
                    scaled.amount =
                        super::tradition::tradition_monthly_power(value.amount, balance_micro);
                    add_value(
                        &scaled,
                        ModifierSource::Tradition {
                            id: id.clone(),
                            balance_micro,
                        },
                        &mut monthly,
                        &mut gain,
                        &mut sources,
                    )?;
                }
            }
        }
        if let Some(penalty) = catalog.modifiers.get("over_extension")
            && !catalog.ambiguous_modifiers.contains("over_extension")
            && penalty.power_values.iter().any(|v| v.power_id == power_id)
        {
            let permille = self
                .country_overextension_permille(tag)
                .ok_or(MechanicError::UnknownCountry)?;
            for value in penalty
                .power_values
                .iter()
                .filter(|v| v.power_id == power_id)
            {
                let mut scaled = value.clone();
                scaled.amount = scale_power_amount(value.amount, i128::from(permille), 1_000)
                    .ok_or(MechanicError::Overflow)?;
                add_value(
                    &scaled,
                    ModifierSource::Overextension { permille },
                    &mut monthly,
                    &mut gain,
                    &mut sources,
                )?;
            }
        }
        if let Some(penalty) = self.capacity_penalty_definition()
            && penalty.power_values.iter().any(|v| v.power_id == power_id)
        {
            // 超限比例同时缩放月增和主动增益，后者不参与月增抑制。
            let ratio = self.capacity_excess_ratio(tag);
            for value in penalty
                .power_values
                .iter()
                .filter(|v| v.power_id == power_id)
            {
                let mut scaled = value.clone();
                scaled.amount = Money::from(value.amount)
                    .checked_mul(ratio)
                    .ok_or(MechanicError::Overflow)?
                    .round()
                    .try_into()
                    .map_err(|_| MechanicError::Overflow)?;
                add_value(
                    &scaled,
                    ModifierSource::OverGoverningCapacity,
                    &mut monthly,
                    &mut gain,
                    &mut sources,
                )?;
            }
        }
        for (value, source) in self.collect_government_power_values(tag, date, humans) {
            add_value(&value, source, &mut monthly, &mut gain, &mut sources)?;
        }
        let referenced = self.referenced_government_mechanics(tag);
        for (mid, def) in &rules.mechanics {
            if !referenced.contains(mid) {
                continue;
            }
            if self.has_government_mechanic_at(tag, mid, date, humans) != Some(true) {
                continue;
            }
            for power in &def.powers {
                if def.is_ambiguous_power(&power.id) {
                    continue;
                }
                if !power.modifiers.iter().any(|modifier| {
                    modifier
                        .power_values
                        .iter()
                        .any(|value| value.power_id == power_id)
                }) {
                    continue;
                }
                if !catalog.runtime_power_support(mid, &power.id).supported {
                    continue;
                }
                if power_calibration_block(power).is_some() {
                    continue;
                }
                let balance = self.stored_power_balance(tag, mid, &power.id, power);
                for (window_index, modifier) in power.modifiers.iter().enumerate() {
                    if !modifier
                        .power_values
                        .iter()
                        .any(|value| value.power_id == power_id)
                    {
                        continue;
                    }
                    let guard = (tag.to_owned(), mid.clone(), power.id.clone(), window_index);
                    if MECHANIC_WINDOW_STACK.with(|stack| stack.borrow().contains(&guard)) {
                        return Err(MechanicError::Cycle {
                            mechanic: mid.clone(),
                            power: power_id.to_owned(),
                        });
                    }
                    MECHANIC_WINDOW_STACK.with(|stack| stack.borrow_mut().push(guard.clone()));
                    let ratio = (|| -> Result<Option<(i128, i128)>, MechanicError> {
                        let eval = Evaluator::new(self, date, humans);
                        if eval.eval_tri(&ScopeContext::country(tag), &modifier.trigger)
                            != TriBool::True
                        {
                            return Ok(None);
                        }
                        window_ratio(modifier, balance).map(Some).ok_or_else(|| {
                            MechanicError::InvalidState("invalid modifier window".into())
                        })
                    })();
                    MECHANIC_WINDOW_STACK.with(|stack| {
                        let mut stack = stack.borrow_mut();
                        if let Some(position) = stack.iter().rposition(|entry| entry == &guard) {
                            stack.remove(position);
                        }
                    });
                    let Some((ratio_num, ratio_den)) = ratio? else {
                        continue;
                    };
                    let source = ModifierSource::GovernmentPower {
                        mechanic_id: mid.clone(),
                        power_id: power.id.clone(),
                    };
                    for value in &modifier.power_values {
                        if value.power_id != power_id {
                            continue;
                        }
                        // 基础军事化的负向自身衰减按毫点截断。其他窗口保持微点精度。
                        let amount = if power.id == "militarized_society"
                            && power_id == power.id
                            && modifier.kind == PowerModifierKind::Scaled
                            && value.kind == PowerModifierValueKind::Monthly
                            && value.amount < 0
                        {
                            let scaled = i128::from(value.amount)
                                .checked_mul(ratio_num)
                                .ok_or(MechanicError::Overflow)?
                                / ratio_den;
                            i64::try_from(scaled).map_err(|_| MechanicError::Overflow)?
                                / POWER_MICRO_PER_MILLI
                                * POWER_MICRO_PER_MILLI
                        } else {
                            scale_power_amount(value.amount, ratio_num, ratio_den)
                                .ok_or(MechanicError::Overflow)?
                        };
                        if amount == 0 {
                            continue;
                        }
                        match value.kind {
                            PowerModifierValueKind::Monthly => {
                                monthly = monthly
                                    .checked_add(i128::from(amount))
                                    .ok_or(MechanicError::Overflow)?;
                            }
                            PowerModifierValueKind::Gain => {
                                gain = gain
                                    .checked_add(i128::from(amount))
                                    .ok_or(MechanicError::Overflow)?;
                            }
                        }
                        sources.push(PowerMonthlySource {
                            source: source.clone(),
                            kind: value.kind,
                            amount_micro: amount,
                        });
                    }
                }
            }
        }

        Ok((
            i64::try_from(monthly).map_err(|_| MechanicError::Overflow)?,
            i64::try_from(gain).map_err(|_| MechanicError::Overflow)?,
            sources,
        ))
    }

    /// 当月月增分解；只读、不修改状态，供月结、报价与诊断共用。
    pub fn power_monthly_breakdown(
        &self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<PowerMonthlyBreakdown, MechanicError> {
        self.monthly_breakdown(tag, mechanic_id, power_id, date, humans, false)
    }

    fn monthly_breakdown(
        &self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        settling: bool,
    ) -> Result<PowerMonthlyBreakdown, MechanicError> {
        self.country(tag).ok_or(MechanicError::UnknownCountry)?;
        let catalog = self.script_catalog.clone();
        let rules = &catalog.government_rules;
        let (_, power) = lookup_power(rules, mechanic_id, power_id)?;
        let power = power.clone();
        self.require_power_support(mechanic_id, power_id, &power)?;
        let balance =
            self.eligible_power_balance(tag, mechanic_id, power_id, &power, date, humans)?;
        let (min_truth, max_truth) = bounds_truth(&power)
            .ok_or_else(|| MechanicError::InvalidState("invalid power bounds".into()))?;
        let old_truth = truth_micro(balance).ok_or(MechanicError::Overflow)?;
        let base = i128::from(power.effective_base_monthly_growth());
        let mut ruler_unverified = false;
        let ruler = if let Some(kind) = power.monarch_power {
            let skill = self
                .country(tag)
                .and_then(|country| country.monarch.as_ref())
                .map(|monarch| match kind {
                    crate::MonarchPowerKind::Adm => monarch.adm,
                    crate::MonarchPowerKind::Dip => monarch.dip,
                    crate::MonarchPowerKind::Mil => monarch.mil,
                });
            match (skill, RULER_MONTHLY_MICRO_PER_SKILL) {
                (Some(skill), Some(coefficient)) => i128::from(skill)
                    .checked_mul(i128::from(coefficient))
                    .ok_or(MechanicError::Overflow)?,
                _ => {
                    ruler_unverified = true;
                    0
                }
            }
        } else {
            0
        };
        let mut development = 0i128;
        if let Some(coefficient) = power.development_scaled_monthly_growth {
            if coefficient < 0 {
                return Err(MechanicError::Unsupported {
                    mechanic: mechanic_id.to_owned(),
                    power: power_id.to_owned(),
                    first: SupportGapCode::UnverifiedDevelopmentScaling,
                });
            }
            let scale = self.government_progress_rules().development_scale;
            if scale <= 0 {
                return Err(MechanicError::InvalidState(
                    "COUNTRY_DEVELOPMENT_SCALE must be positive".into(),
                ));
            }
            let development_total = self.owned_land_development(tag)?;
            development = round_half_away(
                i128::from(coefficient)
                    .checked_mul(i128::from(development_total))
                    .ok_or(MechanicError::Overflow)?,
                i128::from(scale),
            )
            .ok_or(MechanicError::Overflow)?;
        } else if power.development_scaled_capped_monthly_growth.is_some() {
            return Err(MechanicError::Unsupported {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
                first: SupportGapCode::UnverifiedDevelopmentScaling,
            });
        }
        let (monthly_total, gain, sources) =
            self.power_modifier_totals(tag, settling, power_id, date, humans)?;
        let increases_with_global = power.increases_with_global != Some(false);
        let (included_monthly, suppressed_monthly) = if increases_with_global {
            (i128::from(monthly_total), 0)
        } else {
            (0, i128::from(monthly_total))
        };
        let raw = base
            .checked_add(ruler)
            .and_then(|value| value.checked_add(development))
            .and_then(|value| value.checked_add(included_monthly))
            .ok_or(MechanicError::Overflow)?;
        let (new_truth, capped) = if balance.frozen {
            (old_truth, false)
        } else {
            let candidate = old_truth.checked_add(raw).ok_or(MechanicError::Overflow)?;
            let clamped = candidate.clamp(min_truth, max_truth);
            (clamped, clamped != candidate)
        };
        let monthly_micro = new_truth
            .checked_sub(old_truth)
            .ok_or(MechanicError::Overflow)?;
        let (projected_value_milli, projected_remainder_micro) =
            store_from_truth(new_truth, balance.frozen).ok_or(MechanicError::Overflow)?;
        let edge = if balance.frozen {
            None
        } else {
            edge_between(old_truth, new_truth, min_truth, max_truth)
        };
        Ok(PowerMonthlyBreakdown {
            country: tag.to_owned(),
            mechanic_id: mechanic_id.to_owned(),
            power_id: power_id.to_owned(),
            balance: self.balance_view(tag, mechanic_id, power_id, &power, balance),
            base_micro: i64::try_from(base).map_err(|_| MechanicError::Overflow)?,
            ruler_micro: i64::try_from(ruler).map_err(|_| MechanicError::Overflow)?,
            ruler_unverified,
            development_micro: i64::try_from(development).map_err(|_| MechanicError::Overflow)?,
            monthly_sources_micro: i64::try_from(included_monthly)
                .map_err(|_| MechanicError::Overflow)?,
            suppressed_monthly_sources_micro: i64::try_from(suppressed_monthly)
                .map_err(|_| MechanicError::Overflow)?,
            raw_monthly_micro: i64::try_from(raw).map_err(|_| MechanicError::Overflow)?,
            monthly_micro: i64::try_from(monthly_micro).map_err(|_| MechanicError::Overflow)?,
            projected_value_milli,
            projected_remainder_micro,
            held_frozen: balance.frozen,
            capped,
            increases_with_global,
            gain_micro: gain,
            sources,
            edge,
        })
    }

    /// 该机制键是否可能由当前政体生效层中的机制修正产生；不做分配，仅用于热路径预筛。
    fn referenced_mechanic_modifier_matches(&self, tag: &str, key: ModifierKey) -> bool {
        let rules = &self.script_catalog.government_rules;
        let Some(government) = self
            .country(tag)
            .and_then(|country| country.government.as_ref())
        else {
            return false;
        };
        let Some(government_def) = rules.government(&government.kind) else {
            return false;
        };
        let matches = |reform_id: &str| -> bool {
            let Some(reform) = rules.reform(reform_id) else {
                return false;
            };
            reform
                .government_abilities
                .iter()
                .chain(
                    reform
                        .conditionals
                        .iter()
                        .flat_map(|conditional| conditional.government_abilities.iter()),
                )
                .any(|ability| {
                    rules.mechanic(ability).is_some_and(|mechanic| {
                        mechanic.powers.iter().any(|power| {
                            !mechanic.is_ambiguous_power(&power.id)
                                && power.modifiers.iter().any(|modifier| {
                                    modifier
                                        .values
                                        .iter()
                                        .any(|(modifier_key, _)| *modifier_key == key)
                                })
                        })
                    })
                })
        };
        if rules.default_reform.as_deref().is_some_and(&matches) {
            return true;
        }
        if government_def.basic_reform.as_deref().is_some_and(&matches) {
            return true;
        }
        if government.legacy.as_deref().is_some_and(&matches) {
            return true;
        }
        for (index, slot) in government.slots.iter().enumerate() {
            if index == 0 && government.legacy.is_some() {
                continue;
            }
            if slot.as_deref().is_some_and(&matches) {
                return true;
            }
        }
        false
    }

    /// 将已资格且能结算的机制窗口修正加入国家修正收集；只读旧余额，不反调月增。
    pub(crate) fn collect_mechanic_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        if !self.script_index.mechanic_keys.contains(&key) {
            return;
        }
        let rules = &self.script_catalog.government_rules;
        // 绝大多数机制没有该键的修正窗口；先做无分配资格声明预筛，避免每国每键重复扫描与求值。
        if !self.referenced_mechanic_modifier_matches(tag, key) {
            return;
        }
        let date = self.government_eval_date();
        let referenced = self.referenced_government_mechanics(tag);
        if referenced.is_empty() {
            return;
        }
        for (mid, def) in &rules.mechanics {
            if !referenced.contains(mid) {
                continue;
            }
            // 先确认该机制确有当前键可输出的受支持窗口，再求资格与触发器。
            let has_key_window = def.powers.iter().any(|power| {
                !def.is_ambiguous_power(&power.id)
                    && self
                        .script_catalog
                        .runtime_power_support(mid, &power.id)
                        .supported
                    && power_calibration_block(power).is_none()
                    && power.modifiers.iter().any(|modifier| {
                        modifier
                            .values
                            .iter()
                            .any(|(modifier_key, _)| *modifier_key == key)
                    })
            });
            if !has_key_window {
                continue;
            }
            if self.has_government_mechanic_at(tag, mid, date, None) != Some(true) {
                continue;
            }
            for power in &def.powers {
                if def.is_ambiguous_power(&power.id) {
                    continue;
                }
                if !power
                    .modifiers
                    .iter()
                    .any(|modifier| modifier.values.iter().any(|(k, _)| *k == key))
                {
                    continue;
                }
                if !self
                    .script_catalog
                    .runtime_power_support(mid, &power.id)
                    .supported
                {
                    continue;
                }
                if power_calibration_block(power).is_some() {
                    continue;
                }
                let balance = self.stored_power_balance(tag, mid, &power.id, power);
                let source = ModifierSource::GovernmentPower {
                    mechanic_id: mid.clone(),
                    power_id: power.id.clone(),
                };
                for (window_index, modifier) in power.modifiers.iter().enumerate() {
                    if !modifier.values.iter().any(|(k, _)| *k == key) {
                        continue;
                    }
                    let guard = (tag.to_owned(), mid.clone(), power.id.clone(), window_index);
                    if MECHANIC_WINDOW_STACK.with(|stack| stack.borrow().contains(&guard)) {
                        continue;
                    }
                    MECHANIC_WINDOW_STACK.with(|stack| stack.borrow_mut().push(guard.clone()));
                    let ratio = {
                        let eval = Evaluator::new(self, date, None);
                        if eval.eval_tri(&ScopeContext::country(tag), &modifier.trigger)
                            == TriBool::True
                        {
                            window_ratio(modifier, balance)
                        } else {
                            None
                        }
                    };
                    MECHANIC_WINDOW_STACK.with(|stack| {
                        let mut stack = stack.borrow_mut();
                        if let Some(position) = stack.iter().rposition(|entry| entry == &guard) {
                            stack.remove(position);
                        }
                    });
                    let Some((ratio_num, ratio_den)) = ratio else {
                        continue;
                    };
                    for (declared_key, value) in &modifier.values {
                        if *declared_key != key {
                            continue;
                        }
                        let Some(scaled) = scale_modifier_value(*value, ratio_num, ratio_den)
                        else {
                            continue;
                        };
                        if modifier_value_is_zero(scaled) {
                            continue;
                        }
                        out.push(ModifierEntry {
                            scope: ModifierScope::Country,
                            source: source.clone(),
                            value: scaled,
                        });
                    }
                }
            }
        }
    }

    /// 只读交互报价：资格、支持性、触发、冷却、资源与严格可负担性一次求出。
    ///
    /// 提交事务复用同一函数对照 `expected`：过期令牌规范化为 `ready_on = None`，
    /// 触发条件按扣款前状态求值，效果在扣款后执行。
    pub fn quote_government_interaction(
        &self,
        tag: &str,
        mechanic_id: &str,
        interaction_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<GovernmentInteractionQuote, MechanicError> {
        self.country(tag).ok_or(MechanicError::UnknownCountry)?;
        let catalog = self.script_catalog.clone();
        let rules = &catalog.government_rules;
        let (_, interaction) = lookup_interaction(rules, mechanic_id, interaction_id)?;
        let interaction = interaction.clone();
        let support = catalog.runtime_interaction_support(mechanic_id, interaction_id);
        let mut missing: Vec<String> = support
            .gaps
            .iter()
            .map(|gap| format!("{:?}", gap.code))
            .collect();
        let eligible = self.has_government_mechanic_at(tag, mechanic_id, date, humans);
        let token = interaction
            .cooldown_token
            .as_deref()
            .unwrap_or(interaction.id.as_str());
        let ready_on = self
            .country(tag)
            .and_then(|country| country.government_mechanics.cooldown(token))
            .filter(|&ready_on| date < ready_on);
        let mut block = None;
        let mut affordable = None;
        let mut expected = None;
        let mut effect_keys = Vec::new();
        for effect in &interaction.effect {
            effect.collect_effect_keys(&mut effect_keys);
        }
        let uses_subjects = effect_keys.iter().any(|key| {
            matches!(
                *key,
                "add_subjects_development_ducats" | "add_subjects_development_manpower"
            )
        });
        let effect_keys = effect_keys.into_iter().map(str::to_owned).collect();
        if eligible == Some(false) {
            block = Some(MechanicBlock::Inactive);
        } else if eligible.is_none() {
            block = Some(MechanicBlock::UnknownGate);
        } else if !support.supported {
            block = Some(block_from_support_gap(
                support
                    .first_block
                    .unwrap_or(SupportGapCode::UnsupportedKey),
            ));
        } else {
            let trigger = Evaluator::new(self, date, humans)
                .eval_tri(&ScopeContext::country(tag), &interaction.trigger);
            let mut payment_balance: Option<PowerBalance> = None;
            let payment = match (interaction.cost_type.as_deref(), interaction.cost) {
                (Some(cost_type), Some(cost_milli)) => {
                    let (_, power) = lookup_power(rules, mechanic_id, cost_type)?;
                    let balance = self.stored_power_balance(tag, mechanic_id, cost_type, power);
                    payment_balance = Some(balance);
                    InteractionPaymentExpectation::Power {
                        power_id: cost_type.to_owned(),
                        cost_milli,
                        balance_milli: balance.value_milli,
                        remainder_micro: balance.remainder_micro,
                    }
                }
                (Some(_), None) if interaction.military_purchase(mechanic_id).is_some() => {
                    InteractionPaymentExpectation::None
                }
                (None, None) => InteractionPaymentExpectation::None,
                _ => {
                    missing.push("unsupported_cost".into());
                    block = Some(MechanicBlock::UnsupportedCost);
                    InteractionPaymentExpectation::None
                }
            };
            let government_kind = self
                .country(tag)
                .and_then(|country| country.government.as_ref())
                .map(|government| government.kind.clone())
                .unwrap_or_default();
            let serial = self
                .country(tag)
                .map(|country| country.government_mechanics.interaction_serial)
                .unwrap_or(0);
            expected = Some(InteractionExpectation {
                government_kind,
                serial,
                payment,
                token: token.to_owned(),
                ready_on,
                cooldown_years: interaction.cooldown_years.unwrap_or(0),
                subject_reward: if uses_subjects {
                    let mut contributors = Vec::new();
                    let development = self
                        .direct_subject_development(tag, date)
                        .map(|(subject, value)| {
                            contributors.push(subject.to_owned());
                            value
                        })
                        .sum();
                    // 扣费触发的资源端点也可能改旗标或关系，不能把扣费前的分支当成确定收益。
                    let reward = if interaction.cost_type.is_none() {
                        Evaluator::new(self, date, humans).subject_reward(
                            tag,
                            development,
                            &interaction.effect,
                        )?
                    } else {
                        None
                    };
                    Some(Box::new(crate::SubjectRewardExpectation {
                        country: tag.into(),
                        mechanic_id: mechanic_id.into(),
                        interaction_id: interaction_id.into(),
                        contributors,
                        development,
                        reward,
                    }))
                } else {
                    None
                },
            });
            if trigger != TriBool::True {
                if trigger == TriBool::Unknown {
                    missing.push("unknown_trigger".into());
                }
                block = Some(MechanicBlock::TriggerFailed);
            } else if ready_on.is_some() {
                block = Some(MechanicBlock::Cooldown);
            } else if let Some(balance) = payment_balance {
                let cost_milli = interaction.cost.unwrap_or(0);
                let truth = truth_micro(balance).unwrap_or(0);
                let cost_truth = i128::from(cost_milli)
                    .checked_mul(i128::from(POWER_MICRO_PER_MILLI))
                    .unwrap_or(i128::MAX);
                if balance.frozen {
                    affordable = Some(false);
                    block = Some(MechanicBlock::Frozen);
                } else if truth < cost_truth {
                    affordable = Some(false);
                    block = Some(MechanicBlock::InsufficientPower);
                } else {
                    affordable = Some(true);
                }
            }
        }
        let available = block.is_none();
        Ok(GovernmentInteractionQuote {
            country: tag.to_owned(),
            mechanic_id: mechanic_id.to_owned(),
            interaction_id: interaction_id.to_owned(),
            eligible,
            supported: support.supported,
            available,
            block,
            expected,
            cost_type: interaction.cost_type.clone(),
            cost_milli: interaction.cost,
            affordable,
            ready_on,
            cooldown_years: interaction.cooldown_years,
            cooldown_desc: interaction.cooldown_desc.clone(),
            effect_keys,
            missing,
        })
    }

    /// 构造期写入共享冷却令牌（供开局装配与后续交互事务复用）；到期清理由日初节点处理。
    pub fn with_government_cooldown(mut self, tag: &str, token: &str, ready_on: GameDate) -> Self {
        if let Some(country) = self.countries.get_mut(tag) {
            country
                .government_mechanics
                .cooldowns
                .insert(token.to_owned(), ready_on);
        }
        self
    }

    /// 只读查询共享冷却；以 `date < ready_on` 判断阻断，不依赖清理已经执行。
    pub fn government_cooldown(&self, tag: &str, token: &str, date: GameDate) -> Option<GameDate> {
        self.country(tag)?
            .government_mechanics
            .cooldown(token)
            .filter(|&ready_on| date < ready_on)
    }

    /// 内部唯一写入路径：所有离散操作共用同一 checked 定点运算与稀疏存储规则。
    pub(crate) fn apply_government_power_change_raw(
        &mut self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        change: PowerChange,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<PowerChangeOutcome, MechanicError> {
        self.country(tag).ok_or(MechanicError::UnknownCountry)?;
        let catalog = self.script_catalog.clone();
        let rules = &catalog.government_rules;
        let (_, power) = lookup_power(rules, mechanic_id, power_id)?;
        let power = power.clone();
        self.require_power_support(mechanic_id, power_id, &power)?;
        let current =
            self.eligible_power_balance(tag, mechanic_id, power_id, &power, date, humans)?;
        let (min_truth, max_truth) = bounds_truth(&power)
            .ok_or_else(|| MechanicError::InvalidState("invalid power bounds".into()))?;
        let old_truth = truth_micro(current).ok_or(MechanicError::Overflow)?;
        let mut new_frozen = current.frozen;
        let new_truth = match change {
            PowerChange::AddMilli(delta) | PowerChange::AddUnscaledMilli(delta) => {
                if current.frozen {
                    return Err(MechanicError::Frozen {
                        mechanic: mechanic_id.to_owned(),
                        power: power_id.to_owned(),
                    });
                }
                let delta_micro = i128::from(delta)
                    .checked_mul(i128::from(POWER_MICRO_PER_MILLI))
                    .ok_or(MechanicError::Overflow)?;
                let mut scaled = delta_micro;
                if delta != 0 && matches!(change, PowerChange::AddMilli(_)) {
                    let (_, gain, _) =
                        self.power_modifier_totals(tag, false, power_id, date, humans)?;
                    if gain < 0 || (delta < 0 && gain != 0) {
                        return Err(MechanicError::UncalibratedGain {
                            mechanic: mechanic_id.to_owned(),
                            power: power_id.to_owned(),
                        });
                    }
                    if delta > 0 && gain > 0 {
                        let multiplier = 1_000_000i128
                            .checked_add(i128::from(gain))
                            .ok_or(MechanicError::Overflow)?;
                        scaled = round_half_away(
                            delta_micro
                                .checked_mul(multiplier)
                                .ok_or(MechanicError::Overflow)?,
                            1_000_000,
                        )
                        .ok_or(MechanicError::Overflow)?;
                    }
                }
                old_truth
                    .checked_add(scaled)
                    .ok_or(MechanicError::Overflow)?
                    .clamp(min_truth, max_truth)
            }
            PowerChange::SetMilli(value) => {
                if current.frozen {
                    return Err(MechanicError::Frozen {
                        mechanic: mechanic_id.to_owned(),
                        power: power_id.to_owned(),
                    });
                }
                i128::from(value)
                    .clamp(i128::from(power.effective_min()), i128::from(power.max))
                    .checked_mul(i128::from(POWER_MICRO_PER_MILLI))
                    .ok_or(MechanicError::Overflow)?
            }
            PowerChange::SpendMilli(cost) => {
                if current.frozen {
                    return Err(MechanicError::Frozen {
                        mechanic: mechanic_id.to_owned(),
                        power: power_id.to_owned(),
                    });
                }
                if cost < 0 {
                    return Err(MechanicError::InvalidState("negative power cost".into()));
                }
                let cost_micro = i128::from(cost)
                    .checked_mul(i128::from(POWER_MICRO_PER_MILLI))
                    .ok_or(MechanicError::Overflow)?;
                if old_truth < cost_micro {
                    return Err(MechanicError::InsufficientPower {
                        required_milli: cost,
                        available_micro: i64::try_from(old_truth).unwrap_or(i64::MAX),
                    });
                }
                old_truth
                    .checked_sub(cost_micro)
                    .ok_or(MechanicError::Overflow)?
                    .clamp(min_truth, max_truth)
            }
            PowerChange::Freeze => {
                new_frozen = true;
                old_truth
            }
            PowerChange::Unfreeze => {
                new_frozen = false;
                old_truth
            }
            PowerChange::Reset => i128::from(power.effective_default())
                .clamp(i128::from(power.effective_min()), i128::from(power.max))
                .checked_mul(i128::from(POWER_MICRO_PER_MILLI))
                .ok_or(MechanicError::Overflow)?,
            PowerChange::MonthlyMicro(delta) => {
                if current.frozen {
                    old_truth
                } else {
                    old_truth
                        .checked_add(i128::from(delta))
                        .ok_or(MechanicError::Overflow)?
                        .clamp(min_truth, max_truth)
                }
            }
        };
        let (value_milli, remainder_micro) =
            store_from_truth(new_truth, new_frozen).ok_or(MechanicError::Overflow)?;
        let new_balance = PowerBalance::new(value_milli, remainder_micro, new_frozen);
        let changed = new_balance != current;
        let edge = if changed {
            edge_between(old_truth, new_truth, min_truth, max_truth)
        } else {
            None
        };
        if changed {
            self.write_power_row(tag, mechanic_id, &power, new_balance);
            let mut domains = D::GOVERNMENT_MECHANICS | D::SCRIPT;
            if power_has_passive_modifiers(&power) {
                domains.insert(D::MODIFIERS);
            }
            self.change_log.country(domains, tag);
        }
        Ok(PowerChangeOutcome {
            balance: self.balance_view(tag, mechanic_id, power_id, &power, new_balance),
            old_value_milli: current.value_milli,
            old_remainder_micro: current.remainder_micro,
            new_value_milli: value_milli,
            new_remainder_micro: remainder_micro,
            changed,
            edge,
        })
    }

    /// 新君继位时转交宫廷将领身份，仅重置声明 `reset_on_new_ruler=yes` 的有效资源，保留冻结与冷却。
    pub(crate) fn on_ruler_changed(&mut self, tag: &str, date: GameDate) {
        if self.country(tag).is_none() {
            return;
        }
        self.succeed_court_officers(tag);
        let catalog = self.script_catalog.clone();
        let rules = &catalog.government_rules;
        let mut candidates = Vec::new();
        for (mid, def) in &rules.mechanics {
            for power in &def.powers {
                if power.reset_on_new_ruler == Some(true) && !def.is_ambiguous_power(&power.id) {
                    candidates.push((mid.clone(), power.id.clone()));
                }
            }
        }
        let mut changed_any = false;
        let mut modifiers_changed = false;
        for (mid, pid) in candidates {
            let Some(power) = rules.mechanic(&mid).and_then(|def| def.power(&pid)) else {
                continue;
            };
            let power = power.clone();
            if self.has_government_mechanic_at(tag, &mid, date, None) != Some(true) {
                continue;
            }
            if !catalog.runtime_power_support(&mid, &pid).supported {
                continue;
            }
            let current = self.stored_power_balance(tag, &mid, &pid, &power);
            let default_milli = power
                .effective_default()
                .clamp(power.effective_min(), power.max);
            let reset = PowerBalance::new(default_milli, 0, current.frozen);
            if reset != current {
                self.write_power_row(tag, &mid, &power, reset);
                changed_any = true;
                if power_has_passive_modifiers(&power) {
                    modifiers_changed = true;
                }
            }
        }
        if changed_any {
            let mut domains = D::GOVERNMENT_MECHANICS | D::SCRIPT;
            if modifiers_changed {
                domains.insert(D::MODIFIERS);
            }
            self.change_log.country(domains, tag);
        }
    }

    /// 写入月结计划（仅修改已计算的稀疏行与脏域，不再重算增量或触发端点）。
    pub(crate) fn install_monthly_plan(&mut self, tag: &str, writes: &[PlannedPowerWrite]) -> bool {
        if writes.is_empty() {
            return false;
        }
        let catalog = self.script_catalog.clone();
        let rules = &catalog.government_rules;
        let mut modifiers_changed = false;
        for write in writes {
            let Some(power) = rules
                .mechanic(&write.mechanic_id)
                .and_then(|def| def.power(&write.power_id))
            else {
                continue;
            };
            if power_has_passive_modifiers(power) {
                modifiers_changed = true;
            }
            let balance = PowerBalance::new(write.value_milli, write.remainder_micro, write.frozen);
            self.write_power_row(tag, &write.mechanic_id, power, balance);
        }
        let mut domains = D::GOVERNMENT_MECHANICS | D::SCRIPT;
        if modifiers_changed {
            domains.insert(D::MODIFIERS);
        }
        self.change_log.country(domains, tag);
        true
    }

    /// 月结入口：Government 分支在 `settle_monthly_government` 之后、Hre 之前调用。
    pub(crate) fn settle_monthly_mechanics(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        if self.government_rules().mechanics.is_empty() {
            return;
        }
        let tags: Vec<String> = self
            .country_entries()
            .filter(|(tag, _)| {
                *tag != crate::REBEL_TAG && self.owned_land_provinces(tag).next().is_some()
            })
            .map(|(tag, _)| tag.clone())
            .collect();
        struct CountryPlan {
            tag: String,
            writes: Vec<PlannedPowerWrite>,
            endpoints: Vec<(String, String, PowerEdge)>,
        }
        let mut plans = Vec::new();
        for tag in tags {
            let catalog = self.script_catalog.clone();
            let rules = &catalog.government_rules;
            let referenced = self.referenced_government_mechanics(&tag);
            if referenced.is_empty() {
                continue;
            }
            let mut writes = Vec::new();
            let mut endpoints = Vec::new();
            for (mid, def) in &rules.mechanics {
                if !referenced.contains(mid) {
                    continue;
                }
                match self.has_government_mechanic_at(&tag, mid, date, humans) {
                    Some(true) => {}
                    Some(false) => continue,
                    None => {
                        self.push_government_diagnostic(
                            &tag,
                            date,
                            "mechanic.unknown_gate",
                            format!("monthly mechanic `{mid}` skipped: unknown gate"),
                        );
                        continue;
                    }
                }
                for power in &def.powers {
                    if def.is_ambiguous_power(&power.id) {
                        continue;
                    }
                    if !catalog.runtime_power_support(mid, &power.id).supported {
                        continue;
                    }
                    if power_calibration_block(power).is_some() {
                        continue;
                    }
                    let breakdown =
                        match self.monthly_breakdown(&tag, mid, &power.id, date, humans, true) {
                            Ok(breakdown) => breakdown,
                            Err(error) => {
                                self.push_government_diagnostic(
                                    &tag,
                                    date,
                                    error.error_code(),
                                    format!(
                                        "monthly mechanic `{mid}` power `{}` skipped: {error}",
                                        power.id
                                    ),
                                );
                                continue;
                            }
                        };
                    if breakdown.held_frozen {
                        continue;
                    }
                    if breakdown.monthly_micro == 0
                        && breakdown.projected_value_milli == breakdown.balance.value_milli
                        && breakdown.projected_remainder_micro == breakdown.balance.remainder_micro
                    {
                        continue;
                    }
                    writes.push(PlannedPowerWrite {
                        mechanic_id: mid.clone(),
                        power_id: power.id.clone(),
                        value_milli: breakdown.projected_value_milli,
                        remainder_micro: breakdown.projected_remainder_micro,
                        frozen: breakdown.balance.frozen,
                    });
                    if let Some(edge) = breakdown.edge {
                        let effects = match edge {
                            PowerEdge::Max => &power.on_max_reached,
                            PowerEdge::Min => &power.on_min_reached,
                        };
                        if !effects.is_empty() {
                            endpoints.push((mid.clone(), power.id.clone(), edge));
                        }
                    }
                }
            }
            if !writes.is_empty() || !endpoints.is_empty() {
                plans.push(CountryPlan {
                    tag,
                    writes,
                    endpoints,
                });
            }
        }
        for plan in plans {
            if plan.endpoints.is_empty() {
                self.install_monthly_plan(&plan.tag, &plan.writes);
            } else if let Err(error) =
                crate::script::exec::settle_monthly_mechanic_plan_with_endpoints(
                    self,
                    date,
                    humans,
                    sink.as_deref_mut(),
                    &plan.tag,
                    &plan.writes,
                    &plan.endpoints,
                )
            {
                self.push_government_diagnostic(
                    &plan.tag,
                    date,
                    "mechanic.endpoint_failed",
                    format!("monthly mechanic batch rolled back: {}", error.error_code()),
                );
            }
        }
    }

    /// 脚本触发器求值：已知未授予返回 false，未知 ID/未支持/未知资格返回 None。
    pub(crate) fn eval_has_government_power(
        &self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        at_least_milli: i64,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Option<bool> {
        self.country(tag)?;
        let catalog = self.script_catalog.clone();
        let rules = &catalog.government_rules;
        let power = rules.mechanic(mechanic_id)?.power(power_id)?;
        if !catalog
            .runtime_power_support(mechanic_id, power_id)
            .supported
            || power_calibration_block(power).is_some()
        {
            return None;
        }
        match self.has_government_mechanic_at(tag, mechanic_id, date, humans)? {
            false => Some(false),
            true => {
                let balance = self.stored_power_balance(tag, mechanic_id, power_id, power);
                let truth = truth_micro(balance)?;
                let threshold =
                    i128::from(at_least_milli).checked_mul(i128::from(POWER_MICRO_PER_MILLI))?;
                Some(truth >= threshold)
            }
        }
    }

    /// 冻结触发器求值：语义与资源读相同。
    pub(crate) fn eval_government_power_frozen(
        &self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Option<bool> {
        self.country(tag)?;
        let catalog = self.script_catalog.clone();
        let rules = &catalog.government_rules;
        let power = rules.mechanic(mechanic_id)?.power(power_id)?;
        if !catalog
            .runtime_power_support(mechanic_id, power_id)
            .supported
            || power_calibration_block(power).is_some()
        {
            return None;
        }
        match self.has_government_mechanic_at(tag, mechanic_id, date, humans)? {
            false => Some(false),
            true => Some(
                self.stored_power_balance(tag, mechanic_id, power_id, power)
                    .frozen,
            ),
        }
    }
}

fn lookup_power<'a>(
    rules: &'a GovernmentRules,
    mechanic_id: &str,
    power_id: &str,
) -> Result<(&'a GovernmentMechanicDef, &'a MechanicPower), MechanicError> {
    let def = rules
        .mechanic(mechanic_id)
        .ok_or_else(|| MechanicError::UnknownMechanic {
            mechanic: mechanic_id.to_owned(),
        })?;
    if def.is_ambiguous_power(power_id) {
        return Err(MechanicError::AmbiguousPower {
            mechanic: mechanic_id.to_owned(),
            power: power_id.to_owned(),
        });
    }
    let power = def
        .power(power_id)
        .ok_or_else(|| MechanicError::UnknownPower {
            mechanic: mechanic_id.to_owned(),
            power: power_id.to_owned(),
        })?;
    Ok((def, power))
}

fn lookup_interaction<'a>(
    rules: &'a GovernmentRules,
    mechanic_id: &str,
    interaction_id: &str,
) -> Result<
    (
        &'a GovernmentMechanicDef,
        &'a crate::government::MechanicInteraction,
    ),
    MechanicError,
> {
    let def = rules
        .mechanic(mechanic_id)
        .ok_or_else(|| MechanicError::UnknownMechanic {
            mechanic: mechanic_id.to_owned(),
        })?;
    if def.is_ambiguous_interaction(interaction_id) {
        return Err(MechanicError::AmbiguousInteraction {
            mechanic: mechanic_id.to_owned(),
            interaction: interaction_id.to_owned(),
        });
    }
    let interaction =
        def.interaction(interaction_id)
            .ok_or_else(|| MechanicError::UnknownInteraction {
                mechanic: mechanic_id.to_owned(),
                interaction: interaction_id.to_owned(),
            })?;
    Ok((def, interaction))
}

fn block_from_support_gap(code: SupportGapCode) -> MechanicBlock {
    match code {
        SupportGapCode::UnknownGate => MechanicBlock::UnknownGate,
        SupportGapCode::UnknownMechanic => MechanicBlock::UnknownMechanic,
        SupportGapCode::UnknownPower => MechanicBlock::UnknownPower,
        SupportGapCode::AmbiguousPower => MechanicBlock::AmbiguousPower,
        SupportGapCode::UnknownInteraction => MechanicBlock::UnknownInteraction,
        SupportGapCode::AmbiguousInteraction | SupportGapCode::AmbiguousCooldownToken => {
            MechanicBlock::AmbiguousInteraction
        }
        SupportGapCode::UnsupportedTrigger => MechanicBlock::UnsupportedTrigger,
        SupportGapCode::MissingCooldownSemantics => MechanicBlock::MissingCooldownSemantics,
        SupportGapCode::MissingCostAmount
        | SupportGapCode::NegativeCost
        | SupportGapCode::CostWithoutType
        | SupportGapCode::UnsupportedCost => MechanicBlock::UnsupportedCost,
        _ => MechanicBlock::UnsupportedEffect,
    }
}

fn edge_between(
    old_truth: i128,
    new_truth: i128,
    min_truth: i128,
    max_truth: i128,
) -> Option<PowerEdge> {
    if old_truth < max_truth && new_truth == max_truth {
        Some(PowerEdge::Max)
    } else if old_truth > min_truth && new_truth == min_truth {
        Some(PowerEdge::Min)
    } else {
        None
    }
}

fn power_has_passive_modifiers(power: &MechanicPower) -> bool {
    power
        .modifiers
        .iter()
        .any(|modifier| !modifier.values.is_empty() || !modifier.power_values.is_empty())
}

fn modifier_value_is_zero(value: ModifierValue) -> bool {
    match value {
        ModifierValue::Flat(amount) => amount.is_zero(),
        ModifierValue::Permille(permille) => permille == 0,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/mechanics.rs"]
mod tests;
