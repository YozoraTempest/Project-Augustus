// SPDX-License-Identifier: GPL-3.0-only

//! 天朝只读规则。场景历史只作装配输入，不随模拟日期更新。

use crate::{
    GameDate, Money,
    script::{EffectStmt, TriggerExpr, WeightSpec},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialRules {
    #[serde(default)]
    pub mandate_war: Option<MandateWarRules>,
    pub enabled: bool,
    pub parameters: CelestialParameters,
    pub decrees: Vec<CelestialDeclaration>,
    pub reforms: Vec<CelestialDeclaration>,
    /// 通过后会触发尚不支持的效果的条件。仅允许不受本次支付和登记影响的条件。
    #[serde(default)]
    pub reform_hook_limits: Vec<TriggerExpr>,
    pub static_modifiers: Vec<CelestialDeclaration>,
    pub triggered_modifiers: Vec<CelestialDeclaration>,
    /// 已建成奇观的生效档位，保留省作用域的使用条件。
    pub projects: Vec<(u32, CelestialDeclaration)>,
}

/// 只保留完整可结算的夺位条款。开战条件与成交时执行的效果分开。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MandateWarRules {
    /// 是否达到声明的最低意愿并优先于一般索地。缺少 AI 参数只会关闭主动争位。
    pub ai_prefers_mandate: bool,
    pub war_goal: String,
    pub war_name: Option<String>,
    pub prerequisites: TriggerExpr,
    pub cost_milli: i64,
    pub prestige_milli: i32,
    pub mandate: Money,
    pub meritocracy: Money,
    pub lost_rank: Option<u8>,
    pub lost: Vec<EffectStmt>,
    pub gained: Vec<EffectStmt>,
}

/// 保留原始点数和正负号。缺失或非法的参数不可作为零参与结算。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialParameters {
    pub default_mandate: Option<Money>,
    pub mandate_threshold: Option<Money>,
    pub yearly_per_stability: Option<Money>,
    pub yearly_per_prosperous_state: Option<Money>,
    pub yearly_per_hundred_devastation: Option<Money>,
    pub yearly_per_hundred_tributary_dev: Option<Money>,
    pub yearly_per_hundred_nontributary_dev: Option<Money>,
    pub yearly_per_five_loans: Option<Money>,
    pub defending_gain: Option<Money>,
    pub refused_call_loss: Option<Money>,
    pub reform_cost: Option<Money>,
    pub reform_stability_cost: Option<Money>,
    pub reform_min_mandate: Option<Money>,
    pub strengthen_government_cost: Option<u32>,
    pub strengthen_government_meritocracy: Option<Money>,
    pub strengthen_government_legitimacy: Option<Money>,
    pub strengthen_government_republican_tradition: Option<Money>,
    pub strengthen_government_devotion: Option<Money>,
    pub strengthen_government_horde_unity: Option<Money>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialDeclaration {
    pub id: String,
    pub cost: Option<Money>,
    pub duration_days: Option<u32>,
    /// 重复条件、互斥项、效果与权重按原声明顺序保留。
    pub clauses: Vec<CelestialClause>,
    /// 内容缺口阻断消费。即使无缺口仍须世界层校验资格与支付条件。
    pub gaps: Vec<CelestialGap>,
    /// AI 权重的缺口不限制玩家操作。
    pub ai_gaps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CelestialClause {
    Potential(TriggerExpr),
    Trigger(TriggerExpr),
    DisabledBy(String),
    Modifier {
        scope: CelestialScope,
        value: CelestialModifier,
    },
    Effect(Vec<EffectStmt>),
    RemovedEffect(Vec<EffectStmt>),
    Ai(WeightSpec),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CelestialScope {
    Country,
    Member,
    Emperor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CelestialGap {
    InvalidField(String),
    UnsupportedField(String),
    UnsupportedCondition(String),
    UnsupportedModifier(String),
    UnsupportedHook(String),
    ReformNotImplemented,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CelestialAssemblyReport {
    pub layers: Vec<String>,
    pub files: Vec<CelestialFile>,
    pub opening: CelestialOpening,
}

/// 包括空文件和被后续同名声明替换的来源，序号从一开始。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CelestialFile {
    pub path: String,
    pub layer: String,
    pub empty: bool,
    pub declarations: Vec<(usize, String)>,
}

/// 仅供初始化与诊断。读档复用内容时不能从这里恢复当前持有者。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CelestialOpening {
    pub as_of: Option<GameDate>,
    pub layer: Option<String>,
    pub date: Option<GameDate>,
    pub candidate: Option<String>,
    pub eligible: bool,
    pub issues: Vec<CelestialHistoryIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CelestialHistoryIssue {
    MissingFile,
    NoRecord,
    Conflict(GameDate),
    UnknownCountry,
    Landless,
    Rebel,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CelestialModifier {
    MonthlyMandate(Money),
    YearlyMeritocracy(Money),
    Mapped(crate::ModifierKey, crate::ModifierValue),
    Unmapped(String, Option<String>),
}

pub(crate) fn deserialize_reforms<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<std::collections::BTreeSet<String>, D::Error> {
    let mut ids = std::collections::BTreeSet::new();
    for id in Vec::<String>::deserialize(d)? {
        if !ids.insert(id) {
            return Err(serde::de::Error::custom("duplicate celestial reform"));
        }
    }
    Ok(ids)
}

/// 帝位随国家身份保留。开局史料不参与这个运行态的恢复。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CelestialSeat {
    #[default]
    Disabled,
    Vacant,
    Held {
        holder: String,
        mandate: CelestialAccount,
        #[serde(default)]
        decree: Option<Box<ActiveCelestialDecree>>,
    },
    Dismantled,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialState {
    /// 即使旧任复位，前一任期的战争也不能再次索取帝位。
    pub reign: u64,
    pub seat: CelestialSeat,
    #[serde(deserialize_with = "deserialize_reforms")]
    pub passed_reforms: std::collections::BTreeSet<String>,
    /// 失去政府资格时封存。重新合资格只能取回原余额。
    #[serde(deserialize_with = "crate::unique_map::deserialize")]
    pub meritocracy: std::collections::BTreeMap<String, CelestialAccount>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialAccount {
    pub balance: Money,
    pub remainder: Money,
    pub last_month: Option<CelestialMonth>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CelestialSource {
    PositiveStability,
    TributaryDevelopment,
    ProsperousStates,
    DevastatedDevelopment,
    LoanGroups,
    Modifier(crate::ModifierSource),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialContribution {
    pub source: CelestialSource,
    pub units: Money,
    pub rate: Money,
    pub yearly: bool,
}

impl CelestialContribution {
    pub fn amount(&self) -> Money {
        self.units * self.rate
    }
}

/// 余数以年化点数记录，年项合并后每月只除一次十二。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialMonth {
    pub date: GameDate,
    pub opening: Money,
    pub sources: Vec<CelestialContribution>,
    pub carried: Money,
    pub change: Money,
    pub credited: Money,
    pub closing: Money,
    pub remainder: Money,
}

impl CelestialMonth {
    pub(crate) fn calculate(
        date: GameDate,
        opening: Money,
        carried: Money,
        sources: Vec<CelestialContribution>,
    ) -> Self {
        let annual = sources.iter().fold(carried, |sum, s| {
            sum + if s.yearly {
                s.amount()
            } else {
                s.amount() * Money::from(12)
            }
        });
        let residue = annual % Money::new(12, 6);
        let change = (annual - residue) / Money::from(12);
        let closing = (opening + change).clamp(Money::ZERO, Money::from(100));
        let remainder = if (closing.is_zero() && residue < Money::ZERO)
            || (closing == Money::from(100) && residue > Money::ZERO)
        {
            Money::ZERO
        } else {
            residue
        };
        Self {
            date,
            opening,
            sources,
            carried,
            change,
            credited: closing - opening,
            closing,
            remainder,
        }
    }
}

/// 在行区间为 [issued_on, expires_on)，修正始终来自当前内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveCelestialDecree {
    pub decree_id: String,
    pub issued_on: GameDate,
    pub expires_on: GameDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialReformQuote {
    pub reign: u64,
    pub country: String,
    pub reform_id: String,
    pub date: GameDate,
    pub monarch: crate::CourtPerson,
    #[serde(deserialize_with = "deserialize_reforms")]
    pub passed_reforms: std::collections::BTreeSet<String>,
    pub mandate: Money,
    pub min_mandate: Money,
    pub cost: Money,
    pub mandate_after: Money,
    pub stability: i8,
    pub stability_cost: i8,
    pub stability_after: i8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialDecreeQuote {
    pub reign: u64,
    pub country: String,
    pub decree_id: String,
    pub date: GameDate,
    pub meritocracy: Money,
    pub cost: Money,
    pub expires_on: GameDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrengthenResource {
    Legitimacy,
    RepublicanTradition,
    Devotion,
    HordeUnity,
    Meritocracy,
    RevolutionaryZeal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrengthenGovernmentQuote {
    pub reign: u64,
    pub country: String,
    pub date: GameDate,
    pub resource: StrengthenResource,
    pub balance: Money,
    pub military_power: u32,
    pub cost: u32,
    pub gain: Money,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[error("{}", self.error_code())]
pub enum CelestialBlock {
    NotEmperor,
    NoMeritocracy,
    ActiveDecree,
    UnsupportedDecree,
    InsufficientMeritocracy,
    MissingParameters,
    FullMeritocracy,
    FullGovernmentResource(StrengthenResource),
    InsufficientMilitaryPower,
    NoMonarch,
    UnsupportedReform,
    AlreadyPassed,
    ReformConditions,
    ReformConflict,
    UnsupportedReformHook,
    BelowReformMinimum,
    InsufficientMandate,
    InsufficientStability,
    StaleQuote,
}

impl CelestialBlock {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::NotEmperor => "celestial.not_emperor",
            Self::NoMeritocracy => "celestial.no_meritocracy",
            Self::ActiveDecree => "celestial.active_decree",
            Self::UnsupportedDecree => "celestial.unsupported_decree",
            Self::InsufficientMeritocracy => "celestial.insufficient_meritocracy",
            Self::MissingParameters => "celestial.missing_parameters",
            Self::FullMeritocracy => "celestial.full_meritocracy",
            Self::FullGovernmentResource(_) => "celestial.full_government_resource",
            Self::InsufficientMilitaryPower => "celestial.insufficient_military_power",
            Self::NoMonarch => "celestial.no_monarch",
            Self::UnsupportedReform => "celestial.unsupported_reform",
            Self::AlreadyPassed => "celestial.already_passed",
            Self::ReformConditions => "celestial.reform_conditions",
            Self::ReformConflict => "celestial.reform_conflict",
            Self::UnsupportedReformHook => "celestial.unsupported_reform_hook",
            Self::BelowReformMinimum => "celestial.below_reform_minimum",
            Self::InsufficientMandate => "celestial.insufficient_mandate",
            Self::InsufficientStability => "celestial.insufficient_stability",
            Self::StaleQuote => "celestial.stale_quote",
        }
    }
}
