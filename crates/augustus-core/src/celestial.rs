// SPDX-License-Identifier: GPL-3.0-only

//! 天朝只读规则。场景历史只作装配输入，不随模拟日期更新。

use crate::{
    GameDate, Money,
    script::{EffectStmt, TriggerExpr, WeightSpec},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialRules {
    pub enabled: bool,
    pub parameters: CelestialParameters,
    pub decrees: Vec<CelestialDeclaration>,
    pub reforms: Vec<CelestialDeclaration>,
    pub static_modifiers: Vec<CelestialDeclaration>,
    pub triggered_modifiers: Vec<CelestialDeclaration>,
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

/// 帝位随国家身份保留。开局史料不参与这个运行态的恢复。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CelestialSeat {
    #[default]
    Disabled,
    Vacant,
    Held {
        holder: String,
        mandate: CelestialAccount,
    },
    Dismantled,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialState {
    pub seat: CelestialSeat,
    /// 失去政府资格时封存。重新合资格只能取回原余额。
    pub meritocracy: std::collections::BTreeMap<String, CelestialAccount>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialAccount {
    pub balance: Money,
}
