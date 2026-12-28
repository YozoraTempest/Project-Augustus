// SPDX-License-Identifier: GPL-3.0-only

//! 国家政策声明层与私有状态壳：不可变规则、静态参数、支持性分类、纯三值门求值
//! 以及国家政策状态与槽位来源诊断的数据模型；World 运行方法见 `world::policies`。

use crate::script::{EffectStmt, TriBool, TriggerExpr};
use crate::{GameDate, ModifierKey, ModifierValue, MonarchPowerKind};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// 支持性缺口所属脚本域前缀；政策缺口不得借用其他域前缀。
pub const POLICY_SUPPORT_DOMAIN: &str = "policy";

/// 本阶段尚未校准、仅报告不假设的全局模型项。
pub const POLICY_DEFERRED_MODELS: [&str; 4] = [
    "free_policy_priority",
    "first_month_prepay",
    "policy_arrears",
    "tax_order",
];

/// 支持性缺口的稳定分类；序列化名与 `as_str` 都归属 policy 域。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySupportGapCode {
    UnsupportedTrigger,
    UnsupportedEffect,
    UnsupportedModifier,
    MissingConsumer,
    MissingReference,
    UnresolvedReference,
    UnknownGate,
    UnsupportedScope,
    InvalidParameter,
    MissingParameter,
    UnverifiedModel,
    SpecialVariant,
}

impl PolicySupportGapCode {
    pub const ALL: [Self; 12] = [
        Self::UnsupportedTrigger,
        Self::UnsupportedEffect,
        Self::UnsupportedModifier,
        Self::MissingConsumer,
        Self::MissingReference,
        Self::UnresolvedReference,
        Self::UnknownGate,
        Self::UnsupportedScope,
        Self::InvalidParameter,
        Self::MissingParameter,
        Self::UnverifiedModel,
        Self::SpecialVariant,
    ];

    /// 稳定字符串码，统一带 `policy.` 前缀。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedTrigger => "policy.unsupported_trigger",
            Self::UnsupportedEffect => "policy.unsupported_effect",
            Self::UnsupportedModifier => "policy.unsupported_modifier",
            Self::MissingConsumer => "policy.missing_consumer",
            Self::MissingReference => "policy.missing_reference",
            Self::UnresolvedReference => "policy.unresolved_reference",
            Self::UnknownGate => "policy.unknown_gate",
            Self::UnsupportedScope => "policy.unsupported_scope",
            Self::InvalidParameter => "policy.invalid_parameter",
            Self::MissingParameter => "policy.missing_parameter",
            Self::UnverifiedModel => "policy.unverified_model",
            Self::SpecialVariant => "policy.special_variant",
        }
    }

    /// 这些缺口都影响声明合法性、收益、价格或可用性，默认阻断。
    pub const fn is_blocking(self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySupportStatus {
    Supported,
    Partial,
    Blocked,
    Deferred,
}

impl PolicySupportStatus {
    pub fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Blocked, _) | (_, Self::Blocked) => Self::Blocked,
            (Self::Deferred, _) | (_, Self::Deferred) => Self::Deferred,
            (Self::Partial, _) | (_, Self::Partial) => Self::Partial,
            _ => Self::Supported,
        }
    }
}

/// 可定位到具体政策/参数/来源的支持性缺口。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PolicySupportGap {
    pub code: PolicySupportGapCode,
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl PolicySupportGap {
    pub fn new(
        code: PolicySupportGapCode,
        id: impl Into<String>,
        path: impl Into<String>,
        key: Option<&str>,
    ) -> Self {
        Self {
            code,
            id: id.into(),
            path: path.into(),
            key: key.map(str::to_owned),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn domain(&self) -> &'static str {
        POLICY_SUPPORT_DOMAIN
    }

    pub fn code_str(&self) -> &'static str {
        self.code.as_str()
    }
}

/// 一项声明/对象的有序支持性结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySupport {
    pub status: PolicySupportStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<PolicySupportGap>,
}

impl Default for PolicySupport {
    fn default() -> Self {
        Self::new()
    }
}

impl PolicySupport {
    pub fn new() -> Self {
        Self {
            status: PolicySupportStatus::Supported,
            gaps: Vec::new(),
        }
    }

    pub fn add_gap(&mut self, gap: PolicySupportGap) {
        self.gaps.push(gap);
    }

    pub fn add(
        &mut self,
        code: PolicySupportGapCode,
        id: impl Into<String>,
        path: impl Into<String>,
        key: Option<&str>,
    ) {
        self.gaps.push(PolicySupportGap::new(code, id, path, key));
    }

    /// 归并状态、排序去重缺口；不丢弃诊断明细之外的任何语义原因。
    pub fn finalize(&mut self) {
        self.gaps.sort();
        self.gaps.dedup();
        let any_blocking = self.gaps.iter().any(|gap| {
            gap.code != PolicySupportGapCode::UnresolvedReference && gap.code.is_blocking()
        });
        let any_unresolved = self
            .gaps
            .iter()
            .any(|gap| gap.code == PolicySupportGapCode::UnresolvedReference);
        self.status = if any_blocking {
            PolicySupportStatus::Blocked
        } else if any_unresolved {
            PolicySupportStatus::Deferred
        } else if self.gaps.is_empty() {
            PolicySupportStatus::Supported
        } else {
            PolicySupportStatus::Partial
        };
    }

    pub fn is_supported(&self) -> bool {
        self.status == PolicySupportStatus::Supported
            && self.gaps.iter().all(|gap| !gap.code.is_blocking())
    }

    pub fn has_blocking(&self) -> bool {
        self.gaps.iter().any(|gap| gap.code.is_blocking())
    }

    pub fn has_code(&self, code: PolicySupportGapCode) -> bool {
        self.gaps.iter().any(|gap| gap.code == code)
    }

    pub fn has_gap(&self, code: PolicySupportGapCode, key: Option<&str>) -> bool {
        self.gaps
            .iter()
            .any(|gap| gap.code == code && gap.key.as_deref() == key)
    }

    pub fn first_blocking_code(&self) -> Option<PolicySupportGapCode> {
        self.gaps
            .iter()
            .find(|gap| gap.code.is_blocking())
            .map(|gap| gap.code)
    }
}

/// 静态参数所在作用域：全局或每君主点数系。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyParamScope {
    Global,
    PerKind,
}

/// 六个政策静态参数及其中性声明字段名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyParamField {
    PossiblePerKind,
    FreePerKind,
    AlternativeFree,
    TotalLimit,
    MonthlyCost,
    MinimumYears,
}

impl PolicyParamField {
    pub const ALL: [Self; 6] = [
        Self::PossiblePerKind,
        Self::FreePerKind,
        Self::AlternativeFree,
        Self::TotalLimit,
        Self::MonthlyCost,
        Self::MinimumYears,
    ];

    pub const fn field_name(self) -> &'static str {
        match self {
            Self::PossiblePerKind => "possible_per_kind",
            Self::FreePerKind => "free_per_kind",
            Self::AlternativeFree => "alternative_free",
            Self::TotalLimit => "total_limit",
            Self::MonthlyCost => "monthly_cost",
            Self::MinimumYears => "minimum_years",
        }
    }

    pub const fn define_key(self) -> &'static str {
        match self {
            Self::PossiblePerKind => "BASE_POSSIBLE_POLICIES",
            Self::FreePerKind => "BASE_FREE_POLICIES",
            Self::AlternativeFree => "FREE_POLICIES_PER_CATEGORY",
            Self::TotalLimit => "MAX_ACTIVE_POLICIES",
            Self::MonthlyCost => "POLICY_COST",
            Self::MinimumYears => "MINIMUM_POLICY_TIME",
        }
    }

    pub const fn scope(self) -> PolicyParamScope {
        match self {
            Self::PossiblePerKind | Self::FreePerKind | Self::AlternativeFree => {
                PolicyParamScope::PerKind
            }
            Self::TotalLimit | Self::MonthlyCost | Self::MinimumYears => PolicyParamScope::Global,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyParamState {
    Present,
    Missing,
    Invalid,
}

/// 单个静态参数的读取结果与来源；保留缺失/非法区别。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyParamRecord {
    pub field: PolicyParamField,
    pub key: String,
    pub section: String,
    pub scope: PolicyParamScope,
    pub state: PolicyParamState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<u32>,
    pub path: String,
}

/// 六个静态参数的原始声明值；本阶段不做默认推断或计费公式。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub possible_per_kind: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_per_kind: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternative_free: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_cost: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_years: Option<u32>,
}

impl PolicyParams {
    pub fn value(&self, field: PolicyParamField) -> Option<u32> {
        match field {
            PolicyParamField::PossiblePerKind => self.possible_per_kind,
            PolicyParamField::FreePerKind => self.free_per_kind,
            PolicyParamField::AlternativeFree => self.alternative_free,
            PolicyParamField::TotalLimit => self.total_limit,
            PolicyParamField::MonthlyCost => self.monthly_cost,
            PolicyParamField::MinimumYears => self.minimum_years,
        }
    }
}

/// 已接入消费的政策修正语义域。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyConsumer {
    GlobalTax,
    MonthlyAutonomy,
    ProductionEfficiency,
    TradeEfficiency,
    GoodsProduced,
    ArtilleryPower,
    InfantryPower,
    Discipline,
    AdvisorPool,
    AdvisorCost,
    YearlyCorruption,
    MovementSpeed,
    LandAttrition,
    ReinforceSpeed,
    ShockDamage,
    FireDamage,
    ShipDurability,
    CaptureShipChance,
    CavalryCost,
    InfantryCost,
    GlobalRegimentCost,
    NavalMaintenanceModifier,
    GlobalShipCost,
    GlobalShipRecruitSpeed,
    RecoverNavyMoraleSpeed,
    SunkShipMoraleHitRecieved,
    VassalForcelimitBonus,
    HostileAttrition,
    ReligiousUnity,
    SpyOffence,
    GlobalSpyDefence,
    Missionaries,
    ChurchLoyaltyModifier,
    NoblesLoyaltyModifier,
    HeirChance,
    ChurchPowerModifier,
    LocalProsperityGrowth,
    LocalMonthlyDevastation,
    DevelopmentCostInPrimaryCulture,
}

impl PolicyConsumer {
    pub const ALL: [Self; 39] = [
        Self::GlobalTax,
        Self::MonthlyAutonomy,
        Self::ProductionEfficiency,
        Self::TradeEfficiency,
        Self::GoodsProduced,
        Self::ArtilleryPower,
        Self::InfantryPower,
        Self::Discipline,
        Self::AdvisorPool,
        Self::AdvisorCost,
        Self::YearlyCorruption,
        Self::MovementSpeed,
        Self::LandAttrition,
        Self::ReinforceSpeed,
        Self::ShockDamage,
        Self::FireDamage,
        Self::ShipDurability,
        Self::CaptureShipChance,
        Self::CavalryCost,
        Self::InfantryCost,
        Self::GlobalRegimentCost,
        Self::NavalMaintenanceModifier,
        Self::GlobalShipCost,
        Self::GlobalShipRecruitSpeed,
        Self::RecoverNavyMoraleSpeed,
        Self::SunkShipMoraleHitRecieved,
        Self::VassalForcelimitBonus,
        Self::HostileAttrition,
        Self::ReligiousUnity,
        Self::SpyOffence,
        Self::GlobalSpyDefence,
        Self::Missionaries,
        Self::ChurchLoyaltyModifier,
        Self::NoblesLoyaltyModifier,
        Self::HeirChance,
        Self::ChurchPowerModifier,
        Self::LocalProsperityGrowth,
        Self::LocalMonthlyDevastation,
        Self::DevelopmentCostInPrimaryCulture,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GlobalTax => "world.politics.tax",
            Self::MonthlyAutonomy => "world.politics.autonomy",
            Self::ProductionEfficiency => "world.economy.production",
            Self::TradeEfficiency => "world.trade.efficiency",
            Self::GoodsProduced => "world.economy.goods",
            Self::ArtilleryPower => "world.combat.artillery",
            Self::InfantryPower => "world.combat.infantry",
            Self::AdvisorPool => "world.advisors.pool",
            Self::AdvisorCost => "world.advisors.cost",
            Self::YearlyCorruption => "world.corruption.yearly",
            Self::MovementSpeed => "world.movement_speed",
            Self::LandAttrition => "world.land_attrition",
            Self::ReinforceSpeed => "world.reinforce_speed",
            Self::ShockDamage => "world.shock_damage",
            Self::FireDamage => "world.fire_damage",
            Self::ShipDurability => "world.ship_durability",
            Self::CaptureShipChance => "world.capture_ship_chance",
            Self::CavalryCost => "world.cavalry_cost",
            Self::InfantryCost => "world.infantry_cost",
            Self::GlobalRegimentCost => "world.global_regiment_cost",
            Self::NavalMaintenanceModifier => "world.naval_maintenance_modifier",
            Self::GlobalShipCost => "world.global_ship_cost",
            Self::GlobalShipRecruitSpeed => "world.global_ship_recruit_speed",
            Self::RecoverNavyMoraleSpeed => "world.recover_navy_morale_speed",
            Self::SunkShipMoraleHitRecieved => "world.sunk_ship_morale_hit_recieved",
            Self::VassalForcelimitBonus => "world.vassal_forcelimit_bonus",
            Self::HostileAttrition => "world.hostile_attrition",
            Self::ReligiousUnity => "world.religious_unity",
            Self::SpyOffence => "world.spy_offence",
            Self::GlobalSpyDefence => "world.global_spy_defence",
            Self::Missionaries => "world.missionaries",
            Self::ChurchLoyaltyModifier => "world.church_loyalty_modifier",
            Self::NoblesLoyaltyModifier => "world.nobles_loyalty_modifier",
            Self::HeirChance => "world.heir_chance",
            Self::ChurchPowerModifier => "world.church_power_modifier",
            Self::LocalProsperityGrowth => "world.local_prosperity_growth",
            Self::LocalMonthlyDevastation => "world.local_monthly_devastation",
            Self::DevelopmentCostInPrimaryCulture => "world.development_cost_in_primary_culture",
            Self::Discipline => "world.combat.discipline",
        }
    }

    pub fn for_modifier(key: ModifierKey) -> Option<Self> {
        Some(match key {
            ModifierKey::GlobalTaxModifier => Self::GlobalTax,
            ModifierKey::GlobalAutonomy => Self::MonthlyAutonomy,
            ModifierKey::ProductionEfficiency => Self::ProductionEfficiency,
            ModifierKey::TradeEfficiency => Self::TradeEfficiency,
            ModifierKey::GoodsProducedModifier => Self::GoodsProduced,
            ModifierKey::ArtilleryPower => Self::ArtilleryPower,
            ModifierKey::InfantryPower => Self::InfantryPower,
            ModifierKey::AdvisorPool => Self::AdvisorPool,
            ModifierKey::AdvisorCost => Self::AdvisorCost,
            ModifierKey::YearlyCorruption => Self::YearlyCorruption,
            ModifierKey::MovementSpeed => Self::MovementSpeed,
            ModifierKey::LandAttrition => Self::LandAttrition,
            ModifierKey::ReinforceSpeed => Self::ReinforceSpeed,
            ModifierKey::ShockDamage => Self::ShockDamage,
            ModifierKey::FireDamage => Self::FireDamage,
            ModifierKey::ShipDurability => Self::ShipDurability,
            ModifierKey::CaptureShipChance => Self::CaptureShipChance,
            ModifierKey::CavalryCost => Self::CavalryCost,
            ModifierKey::InfantryCost => Self::InfantryCost,
            ModifierKey::GlobalRegimentCost => Self::GlobalRegimentCost,
            ModifierKey::NavalMaintenanceModifier => Self::NavalMaintenanceModifier,
            ModifierKey::GlobalShipCost => Self::GlobalShipCost,
            ModifierKey::GlobalShipRecruitSpeed => Self::GlobalShipRecruitSpeed,
            ModifierKey::RecoverNavyMoraleSpeed => Self::RecoverNavyMoraleSpeed,
            ModifierKey::SunkShipMoraleHitRecieved => Self::SunkShipMoraleHitRecieved,
            ModifierKey::VassalForcelimitBonus => Self::VassalForcelimitBonus,
            ModifierKey::HostileAttrition => Self::HostileAttrition,
            ModifierKey::ReligiousUnity => Self::ReligiousUnity,
            ModifierKey::SpyOffence => Self::SpyOffence,
            ModifierKey::GlobalSpyDefence => Self::GlobalSpyDefence,
            ModifierKey::Missionaries => Self::Missionaries,
            ModifierKey::ChurchLoyaltyModifier => Self::ChurchLoyaltyModifier,
            ModifierKey::NoblesLoyaltyModifier => Self::NoblesLoyaltyModifier,
            ModifierKey::HeirChance => Self::HeirChance,
            ModifierKey::ChurchPowerModifier => Self::ChurchPowerModifier,
            ModifierKey::LocalProsperityGrowth => Self::LocalProsperityGrowth,
            ModifierKey::LocalMonthlyDevastation => Self::LocalMonthlyDevastation,
            ModifierKey::DevelopmentCostInPrimaryCulture => Self::DevelopmentCostInPrimaryCulture,
            ModifierKey::Discipline => Self::Discipline,
            _ => return None,
        })
    }
}

/// 声明修正项的状态；保留原始脚本键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyModifierState {
    Consumed,
    MissingConsumer,
    UnmappedKey,
    InvalidValue,
}

/// 政策直接修正项：原键保留，能链接时附现有枚举值与消费域。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyModifier {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<ModifierKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<ModifierValue>,
    pub state: PolicyModifierState,
}

impl PolicyModifier {
    pub fn consumer(&self) -> Option<PolicyConsumer> {
        self.target.and_then(PolicyConsumer::for_modifier)
    }

    pub fn is_consumed(&self) -> bool {
        self.state == PolicyModifierState::Consumed
    }
}

/// 声明结构分类：G 条件组缺失、U 缺键、C 超首批、P 首批，未链接理念组时为 Unresolved。
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PolicyClass {
    MissingIdeaGroup,
    UnmappedModifier,
    BeyondFirstBatch,
    FirstBatch,
    #[default]
    Unresolved,
}

impl PolicyClass {
    /// 与逐条核对索引一致的稳定短码。
    pub const fn code(self) -> &'static str {
        match self {
            Self::MissingIdeaGroup => "G",
            Self::UnmappedModifier => "U",
            Self::BeyondFirstBatch => "C",
            Self::FirstBatch => "P",
            Self::Unresolved => "?",
        }
    }

    pub const fn is_first_batch(self) -> bool {
        matches!(self, Self::FirstBatch)
    }
}

/// 纯声明事实下的两门三值求值输入；不读取 World。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PolicyGateFacts {
    pub known_groups: BTreeSet<String>,
    pub selected_groups: BTreeSet<String>,
    pub completed_groups: BTreeSet<String>,
    pub enabled_dlcs: BTreeSet<String>,
}

impl PolicyGateFacts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_groups(
        known: impl IntoIterator<Item = impl Into<String>>,
        selected: impl IntoIterator<Item = impl Into<String>>,
        completed: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            known_groups: known.into_iter().map(Into::into).collect(),
            selected_groups: selected.into_iter().map(Into::into).collect(),
            completed_groups: completed.into_iter().map(Into::into).collect(),
            enabled_dlcs: BTreeSet::new(),
        }
    }
}

/// 只按声明常量与已知理念组事实求值；其他触发器一律返回 Unknown，绝不降为 False。
pub fn evaluate_policy_gate(trigger: &TriggerExpr, facts: &PolicyGateFacts) -> TriBool {
    use TriggerExpr::*;
    match trigger {
        Always(value) => TriBool::from(*value),
        Not(inner) => !evaluate_policy_gate(inner, facts),
        ScriptDescription(_, inner) | HiddenTrigger(inner) => evaluate_policy_gate(inner, facts),
        And(terms) => {
            let mut result = TriBool::True;
            for term in terms {
                match evaluate_policy_gate(term, facts) {
                    TriBool::False => return TriBool::False,
                    TriBool::Unknown => result = TriBool::Unknown,
                    TriBool::True => {}
                }
            }
            result
        }
        Or(terms) => {
            let mut result = TriBool::False;
            for term in terms {
                match evaluate_policy_gate(term, facts) {
                    TriBool::True => return TriBool::True,
                    TriBool::Unknown => result = TriBool::Unknown,
                    TriBool::False => {}
                }
            }
            result
        }
        HasIdeaGroup(group) => {
            if facts.selected_groups.contains(group) {
                TriBool::True
            } else if facts.known_groups.contains(group) {
                TriBool::False
            } else {
                TriBool::Unknown
            }
        }
        FullIdeaGroup(group) => {
            if facts.completed_groups.contains(group) {
                TriBool::True
            } else if facts.known_groups.contains(group) {
                TriBool::False
            } else {
                TriBool::Unknown
            }
        }
        HasDlc(id) => {
            if facts.enabled_dlcs.contains(id) {
                TriBool::True
            } else {
                TriBool::Unknown
            }
        }
        // 政策启用状态不在纯门事实快照内；政策声明自身不得用状态触发器作门。
        HasActivePolicy(_) => TriBool::Unknown,
        _ => TriBool::Unknown,
    }
}

/// 一条有效政策声明的不可变语义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDef {
    pub id: String,
    pub power: MonarchPowerKind,
    pub potential: TriggerExpr,
    pub allow: TriggerExpr,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<PolicyModifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect: Vec<EffectStmt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_effect: Vec<EffectStmt>,
    #[serde(default)]
    pub effect_declared: bool,
    #[serde(default)]
    pub removed_effect_declared: bool,
    #[serde(default)]
    pub class: PolicyClass,
    pub support: PolicySupport,
}

impl PolicyDef {
    pub fn evaluate_potential(&self, facts: &PolicyGateFacts) -> TriBool {
        evaluate_policy_gate(&self.potential, facts)
    }

    pub fn evaluate_allow(&self, facts: &PolicyGateFacts) -> TriBool {
        evaluate_policy_gate(&self.allow, facts)
    }

    pub fn is_supported(&self) -> bool {
        self.support.is_supported()
    }

    /// 可作为运行期触发器目标的有效声明：支持性无阻断且两个钩子为空。
    pub fn is_executable(&self) -> bool {
        self.support.is_supported()
            && !self.support.gaps.iter().any(|gap| {
                gap.code != crate::PolicySupportGapCode::UnresolvedReference
                    && gap.code.is_blocking()
            })
            && self.effect.is_empty()
            && self.removed_effect.is_empty()
            && self.modifiers.iter().all(|modifier| {
                modifier.is_consumed()
                    && modifier.value.is_some()
                    && modifier.target.is_some_and(policy_modifier_is_supported)
            })
    }

    pub fn is_first_batch(&self) -> bool {
        self.class == PolicyClass::FirstBatch
    }
}

/// 缺少必需字段或结构为特殊变体的禁用声明；不塞入默认字段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDisabledDef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<MonarchPowerKind>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub missing_fields: BTreeSet<String>,
    pub support: PolicySupport,
}

/// 全部不可变政策规则：静态参数、有效定义与禁用目录。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyRules {
    #[serde(default)]
    pub params: PolicyParams,
    #[serde(default)]
    pub definitions: BTreeMap<String, PolicyDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub disabled: BTreeMap<String, PolicyDisabledDef>,
    /// 理念来源槽位键的坏值诊断；只阻断实际生效且依赖该项的国家。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slot_value_issues: Vec<PolicySlotValueIssue>,
}

impl PolicyRules {
    pub fn definition(&self, id: &str) -> Option<&PolicyDef> {
        self.definitions.get(id)
    }

    pub fn disabled_definition(&self, id: &str) -> Option<&PolicyDisabledDef> {
        self.disabled.get(id)
    }

    pub fn is_known(&self, id: &str) -> bool {
        self.definitions.contains_key(id) || self.disabled.contains_key(id)
    }
}

/// 一条已启用国家政策的持久事实：首次启用日。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ActivePolicy {
    started_on: GameDate,
}

impl ActivePolicy {
    pub const fn new(started_on: GameDate) -> Self {
        Self { started_on }
    }

    pub const fn started_on(&self) -> GameDate {
        self.started_on
    }
}

impl<'de> Deserialize<'de> for ActivePolicy {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        const FIELDS: &[&str] = &["started_on"];
        struct ActivePolicyVisitor;

        impl<'de> Visitor<'de> for ActivePolicyVisitor {
            type Value = ActivePolicy;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an active policy object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut started_on: Option<GameDate> = None;
                while let Some(key) = access.next_key::<String>()? {
                    match key.as_str() {
                        "started_on" => {
                            if started_on.is_some() {
                                return Err(de::Error::duplicate_field("started_on"));
                            }
                            started_on = Some(access.next_value()?);
                        }
                        other => return Err(de::Error::unknown_field(other, FIELDS)),
                    }
                }
                Ok(ActivePolicy {
                    started_on: started_on.ok_or_else(|| de::Error::missing_field("started_on"))?,
                })
            }
        }

        deserializer.deserialize_struct("ActivePolicy", FIELDS, ActivePolicyVisitor)
    }
}

struct UniqueActiveMap(BTreeMap<String, ActivePolicy>);

impl<'de> Deserialize<'de> for UniqueActiveMap {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ActiveMapVisitor;

        impl<'de> Visitor<'de> for ActiveMapVisitor {
            type Value = UniqueActiveMap;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a sorted map of unique active policies")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut map = BTreeMap::new();
                let mut previous: Option<String> = None;
                while let Some(key) = access.next_key::<String>()? {
                    if let Some(previous) = &previous
                        && key <= *previous
                    {
                        return Err(de::Error::custom(
                            "active policy identifiers must be sorted and unique",
                        ));
                    }
                    let value = access.next_value::<ActivePolicy>()?;
                    previous = Some(key.clone());
                    map.insert(key, value);
                }
                Ok(UniqueActiveMap(map))
            }
        }

        deserializer.deserialize_map(ActiveMapVisitor)
    }
}

/// 国家私有政策状态：单调修订号与按 ID 排序的已启用项；当前版本字段缺一不可。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PolicyState {
    revision: u64,
    active: BTreeMap<String, ActivePolicy>,
}

impl PolicyState {
    pub fn new(revision: u64, active: BTreeMap<String, ActivePolicy>) -> Self {
        Self { revision, active }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn active(&self) -> &BTreeMap<String, ActivePolicy> {
        &self.active
    }

    pub fn started_on(&self, id: &str) -> Option<GameDate> {
        self.active.get(id).map(ActivePolicy::started_on)
    }

    /// 语义为空且修订号为零的规范空壳；旧档迁移只产生这种形状。
    pub fn is_empty(&self) -> bool {
        self.revision == 0 && self.active.is_empty()
    }

    pub fn has_content(&self) -> bool {
        !self.active.is_empty()
    }
}

impl<'de> Deserialize<'de> for PolicyState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        const FIELDS: &[&str] = &["revision", "active"];
        struct StateVisitor;

        impl<'de> Visitor<'de> for StateVisitor {
            type Value = PolicyState;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a policy state object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut revision: Option<u64> = None;
                let mut active: Option<BTreeMap<String, ActivePolicy>> = None;
                while let Some(key) = access.next_key::<String>()? {
                    match key.as_str() {
                        "revision" => {
                            if revision.is_some() {
                                return Err(de::Error::duplicate_field("revision"));
                            }
                            revision = Some(access.next_value()?);
                        }
                        "active" => {
                            if active.is_some() {
                                return Err(de::Error::duplicate_field("active"));
                            }
                            let UniqueActiveMap(map) = access.next_value()?;
                            active = Some(map);
                        }
                        other => return Err(de::Error::unknown_field(other, FIELDS)),
                    }
                }
                Ok(PolicyState {
                    revision: revision.ok_or_else(|| de::Error::missing_field("revision"))?,
                    active: active.ok_or_else(|| de::Error::missing_field("active"))?,
                })
            }
        }

        deserializer.deserialize_struct("PolicyState", FIELDS, StateVisitor)
    }
}

/// 政策容量、资格、报价、维持与恢复共用的稳定阻断码，统一带 `policy.` 前缀。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum PolicyBlock {
    #[error("country is outside the policy scope")]
    UnknownCountry,
    #[error("unknown policy")]
    Unknown,
    #[error("policy declaration or rule is unsupported")]
    Unsupported,
    #[error("policy is not visible for this country")]
    NotVisible,
    #[error("policy idea requirements are not complete")]
    IdeasIncomplete,
    #[error("no policy slot is available in this category")]
    NoSlot,
    #[error("total active policy limit is reached")]
    TotalLimit,
    #[error("policy minimum duration has not elapsed")]
    Locked,
    #[error("insufficient monarch power for the policy charge")]
    Insufficient,
    #[error("policy quote is stale")]
    StaleQuote,
    #[error("policy is already active")]
    AlreadyActive,
    #[error("policy is not active")]
    NotActive,
    #[error("policy arithmetic or date overflowed")]
    Overflow,
    #[error("invalid policy scope")]
    InvalidScope,
    #[error("required policy parameter is missing")]
    MissingParameter,
    #[error("invalid policy parameter or slot value")]
    InvalidParameter,
    #[error("invalid policy state")]
    InvalidState,
    #[error("invalid policy date or start date")]
    InvalidDate,
}

impl PolicyBlock {
    pub const fn error_code(self) -> &'static str {
        match self {
            Self::UnknownCountry | Self::InvalidScope => "policy.invalid_scope",
            Self::Unknown => "policy.unknown",
            Self::Unsupported => "policy.unsupported",
            Self::NotVisible => "policy.not_visible",
            Self::IdeasIncomplete => "policy.ideas_incomplete",
            Self::NoSlot => "policy.no_slot",
            Self::TotalLimit => "policy.total_limit",
            Self::Locked => "policy.locked",
            Self::Insufficient => "policy.insufficient",
            Self::StaleQuote => "policy.stale_quote",
            Self::AlreadyActive => "policy.already_active",
            Self::NotActive => "policy.not_active",
            Self::Overflow => "policy.overflow",
            Self::MissingParameter => "policy.missing_parameter",
            Self::InvalidParameter => "policy.invalid_parameter",
            Self::InvalidState => "policy.invalid_state",
            Self::InvalidDate => "policy.invalid_date",
        }
    }
}

/// 槽位来源 8 键同时属于政策规则与修正枚举。
pub const POLICY_SLOT_MODIFIER_KEYS: [ModifierKey; 8] = [
    ModifierKey::PossiblePolicy,
    ModifierKey::PossibleAdmPolicy,
    ModifierKey::PossibleDipPolicy,
    ModifierKey::PossibleMilPolicy,
    ModifierKey::FreePolicy,
    ModifierKey::FreeAdmPolicy,
    ModifierKey::FreeDipPolicy,
    ModifierKey::FreeMilPolicy,
];

/// 有实际消费者与变化域的政策修正键；其余声明键不构成可执行修正。
pub fn policy_modifier_is_supported(key: ModifierKey) -> bool {
    PolicyConsumer::for_modifier(key).is_some()
}

pub fn policy_slot_key_info(
    key: &str,
) -> Option<(ModifierKey, PolicySlotSourceKind, Option<MonarchPowerKind>)> {
    Some(match key {
        "possible_policy" => (
            ModifierKey::PossiblePolicy,
            PolicySlotSourceKind::Possible,
            None,
        ),
        "possible_adm_policy" => (
            ModifierKey::PossibleAdmPolicy,
            PolicySlotSourceKind::Possible,
            Some(MonarchPowerKind::Adm),
        ),
        "possible_dip_policy" => (
            ModifierKey::PossibleDipPolicy,
            PolicySlotSourceKind::Possible,
            Some(MonarchPowerKind::Dip),
        ),
        "possible_mil_policy" => (
            ModifierKey::PossibleMilPolicy,
            PolicySlotSourceKind::Possible,
            Some(MonarchPowerKind::Mil),
        ),
        "free_policy" => (ModifierKey::FreePolicy, PolicySlotSourceKind::Free, None),
        "free_adm_policy" => (
            ModifierKey::FreeAdmPolicy,
            PolicySlotSourceKind::Free,
            Some(MonarchPowerKind::Adm),
        ),
        "free_dip_policy" => (
            ModifierKey::FreeDipPolicy,
            PolicySlotSourceKind::Free,
            Some(MonarchPowerKind::Dip),
        ),
        "free_mil_policy" => (
            ModifierKey::FreeMilPolicy,
            PolicySlotSourceKind::Free,
            Some(MonarchPowerKind::Mil),
        ),
        _ => return None,
    })
}

/// 坏槽位来源值所属的已装配来源；未绑定国家的原始声明不进入运行态阻断。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum PolicySlotSourceRef {
    NationalTraditions {
        tag: String,
        pack: String,
    },
    NationalIdea {
        tag: String,
        pack: String,
        idea: String,
    },
    NationalAmbition {
        tag: String,
        pack: String,
    },
    Idea {
        group: String,
        idea: String,
    },
    IdeaGroupBonus {
        group: String,
    },
}

/// 某来源上非法槽位值（非整数、比例或损坏脚本）的保留诊断与依赖记录。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PolicySlotValueIssue {
    pub source: PolicySlotSourceRef,
    pub key: ModifierKey,
    pub script_key: String,
    pub raw: String,
    pub detail: String,
}

/// 声明来源定位：层、相对文件与文件内序号。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PolicySourceRecord {
    pub id: String,
    pub layer: String,
    pub path: String,
    pub ordinal: usize,
}

/// 整项覆盖记录：后项赢家、被遮蔽前项、差异字段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyOverrideRecord {
    pub id: String,
    pub winner: PolicySourceRecord,
    pub shadowed: PolicySourceRecord,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflict_fields: Vec<String>,
}

/// 最终胜出的禁用声明记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDisabledRecord {
    pub id: String,
    pub source: PolicySourceRecord,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_fields: Vec<String>,
    pub support: PolicySupport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyReferenceKind {
    IdeaGate,
    EventActivePolicy,
    EffectModifier,
    EffectEvent,
}

/// 政策相关引用记录；不参与运行态或内容指纹。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyReferenceRecord {
    pub kind: PolicyReferenceKind,
    pub target: String,
    pub source: String,
    pub path: String,
    pub layer: String,
    pub ordinal: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub resolved: bool,
    pub supported: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySlotSourceKind {
    Possible,
    Free,
}

/// 槽位来源 8 键的按目录/键引用计数；本阶段只报告不接入运行态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySlotSourceRecord {
    pub directory: String,
    pub key: String,
    pub kind: PolicySlotSourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<MonarchPowerKind>,
    pub count: usize,
    pub tracked: bool,
}

/// 单个来源目录的槽位键汇总。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PolicySlotSourceSummary {
    pub directory: String,
    pub tracked: bool,
    pub files: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyClassTally {
    pub g: usize,
    pub u: usize,
    pub c: usize,
    pub p: usize,
    pub unresolved: usize,
}

impl PolicyClassTally {
    pub fn add(&mut self, class: PolicyClass) {
        match class {
            PolicyClass::MissingIdeaGroup => self.g += 1,
            PolicyClass::UnmappedModifier => self.u += 1,
            PolicyClass::BeyondFirstBatch => self.c += 1,
            PolicyClass::FirstBatch => self.p += 1,
            PolicyClass::Unresolved => self.unresolved += 1,
        }
    }

    pub fn total(&self) -> usize {
        self.g + self.u + self.c + self.p + self.unresolved
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyPowerClassCounts {
    pub adm: PolicyClassTally,
    pub dip: PolicyClassTally,
    pub mil: PolicyClassTally,
}

impl PolicyPowerClassCounts {
    pub fn add(&mut self, power: MonarchPowerKind, class: PolicyClass) {
        match power {
            MonarchPowerKind::Adm => self.adm.add(class),
            MonarchPowerKind::Dip => self.dip.add(class),
            MonarchPowerKind::Mil => self.mil.add(class),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyAssemblyCounts {
    pub declarations: usize,
    pub unique_ids: usize,
    pub definitions: usize,
    pub disabled: usize,
    pub overrides: usize,
    pub empty_effect_hooks: usize,
    pub empty_removed_effect_hooks: usize,
    pub missing_effect_hooks: usize,
    pub missing_removed_effect_hooks: usize,
    pub modifier_entries: usize,
    pub mapped_modifiers: usize,
    pub unmapped_modifiers: usize,
    pub distinct_unmapped_modifier_keys: usize,
    pub missing_consumer_modifiers: usize,
    pub invalid_modifiers: usize,
    pub has_idea_group_references: usize,
    pub full_idea_group_references: usize,
    pub missing_gate_references: usize,
    pub unresolved_gate_references: usize,
    pub event_references: usize,
    pub slot_source_references: usize,
    pub slot_source_tracked: usize,
    pub slot_source_untracked: usize,
    pub references: usize,
    pub param_gaps: usize,
    pub ai_blocks: usize,
    pub ai_modifiers: usize,
    pub ai_gaps: usize,
}

/// 装配报告：来源、覆盖、参数、引用、槽位来源与缺口；跳过内容指纹与序列化。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyAssemblyReport {
    #[serde(default)]
    pub counts: PolicyAssemblyCounts,
    #[serde(default)]
    pub sources: Vec<PolicySourceRecord>,
    #[serde(default)]
    pub effective_sources: BTreeMap<String, PolicySourceRecord>,
    #[serde(default)]
    pub overrides: Vec<PolicyOverrideRecord>,
    #[serde(default)]
    pub disabled: Vec<PolicyDisabledRecord>,
    #[serde(default)]
    pub references: Vec<PolicyReferenceRecord>,
    /// 编译期由事件与脚本触发词目录扫描得到的基础引用。
    #[serde(default)]
    pub event_references: Vec<PolicyReferenceRecord>,
    /// 编译期政策声明基础缺口，链接阶段按当前依赖重新合成。
    #[serde(default)]
    pub base_gaps: BTreeMap<String, Vec<PolicySupportGap>>,
    #[serde(default)]
    pub params: Vec<PolicyParamRecord>,
    #[serde(default)]
    pub param_gaps: Vec<PolicySupportGap>,
    #[serde(default)]
    pub slot_sources: Vec<PolicySlotSourceRecord>,
    #[serde(default)]
    pub slot_source_directories: Vec<PolicySlotSourceSummary>,
    #[serde(default)]
    pub slot_source_gaps: Vec<PolicySupportGap>,
    #[serde(default)]
    pub gaps: Vec<PolicySupportGap>,
    #[serde(default)]
    pub gap_codes: BTreeSet<PolicySupportGapCode>,
    #[serde(default)]
    pub ai_gaps: Vec<PolicySupportGap>,
    #[serde(default)]
    pub class_counts: PolicyPowerClassCounts,
    #[serde(default)]
    pub unresolved: Vec<String>,
    #[serde(default)]
    pub unresolved_groups: BTreeSet<String>,
    #[serde(default)]
    pub model_deferred: Vec<String>,
    #[serde(default)]
    pub cross_domain_duplicate_ids: BTreeSet<String>,
    #[serde(default)]
    pub idea_groups_linked: bool,
    #[serde(default)]
    pub catalog_incomplete: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_gap_codes_stay_in_policy_domain_and_keep_blocking_semantics() {
        let mut names = BTreeSet::new();
        for code in PolicySupportGapCode::ALL {
            let name = code.as_str();
            assert!(name.starts_with("policy."), "{name}");
            assert!(!name.starts_with("mechanic."));
            assert!(!name.starts_with("government."));
            assert!(!name.starts_with("faith."));
            assert!(code.is_blocking());
            assert!(names.insert(name));
        }
        assert_eq!(names.len(), PolicySupportGapCode::ALL.len());
        for expected in [
            "policy.unsupported_trigger",
            "policy.unsupported_effect",
            "policy.unsupported_modifier",
            "policy.missing_consumer",
            "policy.missing_reference",
            "policy.unknown_gate",
            "policy.unsupported_scope",
            "policy.invalid_parameter",
            "policy.unverified_model",
            "policy.special_variant",
        ] {
            assert!(names.contains(expected), "missing {expected}");
        }
        let gap = PolicySupportGap::new(
            PolicySupportGapCode::UnknownGate,
            "act",
            "common/policies/00_adm.txt",
            Some("potential"),
        );
        assert_eq!(gap.domain(), "policy");
        assert_eq!(gap.code_str(), "policy.unknown_gate");
    }

    #[test]
    fn policy_support_distinguishes_unresolved_from_blocked_and_supported() {
        let mut support = PolicySupport::new();
        assert!(support.is_supported());
        assert_eq!(support.status, PolicySupportStatus::Supported);
        support.add(
            PolicySupportGapCode::UnresolvedReference,
            "act",
            "common/policies/00_adm.txt",
            Some("trade_ideas"),
        );
        support.finalize();
        assert_eq!(support.status, PolicySupportStatus::Deferred);
        assert!(!support.is_supported());
        assert!(support.has_code(PolicySupportGapCode::UnresolvedReference));
        support.add(
            PolicySupportGapCode::MissingConsumer,
            "act",
            "common/policies/00_adm.txt",
            Some("stability_cost_modifier"),
        );
        support.finalize();
        assert_eq!(support.status, PolicySupportStatus::Blocked);
        assert_eq!(
            support.first_blocking_code(),
            Some(PolicySupportGapCode::MissingConsumer)
        );
    }

    #[test]
    fn policy_gate_evaluation_keeps_unknown_three_valued() {
        let facts = PolicyGateFacts {
            known_groups: ["trade_ideas".to_owned(), "economic_ideas".to_owned()]
                .into_iter()
                .collect(),
            selected_groups: ["trade_ideas".to_owned()].into_iter().collect(),
            completed_groups: BTreeSet::new(),
            enabled_dlcs: BTreeSet::new(),
        };
        let unknown_group = TriggerExpr::HasIdeaGroup("naval_ideas".into());
        assert_eq!(
            evaluate_policy_gate(&unknown_group, &facts),
            TriBool::Unknown
        );
        assert_eq!(
            evaluate_policy_gate(&TriggerExpr::Not(Box::new(unknown_group.clone())), &facts),
            TriBool::Unknown
        );
        let missing_selected = TriggerExpr::HasIdeaGroup("economic_ideas".into());
        assert_eq!(
            evaluate_policy_gate(&missing_selected, &facts),
            TriBool::False
        );
        let selected = TriggerExpr::HasIdeaGroup("trade_ideas".into());
        assert_eq!(evaluate_policy_gate(&selected, &facts), TriBool::True);
        let full = TriggerExpr::FullIdeaGroup("trade_ideas".into());
        assert_eq!(evaluate_policy_gate(&full, &facts), TriBool::False);
        assert_eq!(
            evaluate_policy_gate(
                &TriggerExpr::Or(vec![selected.clone(), unknown_group.clone()]),
                &facts
            ),
            TriBool::True
        );
        assert_eq!(
            evaluate_policy_gate(
                &TriggerExpr::And(vec![selected, unknown_group.clone()]),
                &facts
            ),
            TriBool::Unknown
        );
        assert_eq!(
            evaluate_policy_gate(
                &TriggerExpr::And(vec![TriggerExpr::Always(false), unknown_group.clone()]),
                &facts
            ),
            TriBool::False
        );
        assert_eq!(
            evaluate_policy_gate(&TriggerExpr::Unsupported, &facts),
            TriBool::Unknown
        );
        assert_eq!(
            evaluate_policy_gate(
                &TriggerExpr::Not(Box::new(TriggerExpr::Unsupported)),
                &facts
            ),
            TriBool::Unknown
        );
    }

    #[test]
    fn policy_consumers_match_supported_modifier_keys() {
        let consumers = [
            (ModifierKey::MovementSpeed, PolicyConsumer::MovementSpeed),
            (ModifierKey::LandAttrition, PolicyConsumer::LandAttrition),
            (ModifierKey::ReinforceSpeed, PolicyConsumer::ReinforceSpeed),
            (ModifierKey::ShockDamage, PolicyConsumer::ShockDamage),
            (ModifierKey::FireDamage, PolicyConsumer::FireDamage),
            (ModifierKey::ShipDurability, PolicyConsumer::ShipDurability),
            (
                ModifierKey::CaptureShipChance,
                PolicyConsumer::CaptureShipChance,
            ),
            (ModifierKey::CavalryCost, PolicyConsumer::CavalryCost),
            (ModifierKey::InfantryCost, PolicyConsumer::InfantryCost),
            (
                ModifierKey::GlobalRegimentCost,
                PolicyConsumer::GlobalRegimentCost,
            ),
            (
                ModifierKey::NavalMaintenanceModifier,
                PolicyConsumer::NavalMaintenanceModifier,
            ),
            (ModifierKey::GlobalShipCost, PolicyConsumer::GlobalShipCost),
            (
                ModifierKey::GlobalShipRecruitSpeed,
                PolicyConsumer::GlobalShipRecruitSpeed,
            ),
            (
                ModifierKey::RecoverNavyMoraleSpeed,
                PolicyConsumer::RecoverNavyMoraleSpeed,
            ),
            (
                ModifierKey::SunkShipMoraleHitRecieved,
                PolicyConsumer::SunkShipMoraleHitRecieved,
            ),
            (
                ModifierKey::VassalForcelimitBonus,
                PolicyConsumer::VassalForcelimitBonus,
            ),
            (
                ModifierKey::HostileAttrition,
                PolicyConsumer::HostileAttrition,
            ),
            (ModifierKey::ReligiousUnity, PolicyConsumer::ReligiousUnity),
            (ModifierKey::SpyOffence, PolicyConsumer::SpyOffence),
            (
                ModifierKey::GlobalSpyDefence,
                PolicyConsumer::GlobalSpyDefence,
            ),
            (ModifierKey::Missionaries, PolicyConsumer::Missionaries),
            (
                ModifierKey::ChurchLoyaltyModifier,
                PolicyConsumer::ChurchLoyaltyModifier,
            ),
            (
                ModifierKey::NoblesLoyaltyModifier,
                PolicyConsumer::NoblesLoyaltyModifier,
            ),
            (ModifierKey::HeirChance, PolicyConsumer::HeirChance),
            (
                ModifierKey::ChurchPowerModifier,
                PolicyConsumer::ChurchPowerModifier,
            ),
            (
                ModifierKey::LocalProsperityGrowth,
                PolicyConsumer::LocalProsperityGrowth,
            ),
            (
                ModifierKey::LocalMonthlyDevastation,
                PolicyConsumer::LocalMonthlyDevastation,
            ),
            (
                ModifierKey::DevelopmentCostInPrimaryCulture,
                PolicyConsumer::DevelopmentCostInPrimaryCulture,
            ),
            (ModifierKey::GlobalTaxModifier, PolicyConsumer::GlobalTax),
            (ModifierKey::GlobalAutonomy, PolicyConsumer::MonthlyAutonomy),
            (
                ModifierKey::ProductionEfficiency,
                PolicyConsumer::ProductionEfficiency,
            ),
            (
                ModifierKey::TradeEfficiency,
                PolicyConsumer::TradeEfficiency,
            ),
            (
                ModifierKey::GoodsProducedModifier,
                PolicyConsumer::GoodsProduced,
            ),
            (ModifierKey::ArtilleryPower, PolicyConsumer::ArtilleryPower),
            (ModifierKey::InfantryPower, PolicyConsumer::InfantryPower),
            (ModifierKey::AdvisorCost, PolicyConsumer::AdvisorCost),
            (ModifierKey::AdvisorPool, PolicyConsumer::AdvisorPool),
            (ModifierKey::Discipline, PolicyConsumer::Discipline),
            (
                ModifierKey::YearlyCorruption,
                PolicyConsumer::YearlyCorruption,
            ),
        ];
        let mut unique = BTreeSet::new();
        for (key, consumer) in consumers {
            assert_eq!(PolicyConsumer::for_modifier(key), Some(consumer));
            assert!(unique.insert(consumer.as_str()));
        }
        assert_eq!(unique.len(), PolicyConsumer::ALL.len());
        assert_eq!(
            PolicyConsumer::for_modifier(ModifierKey::StabilityCostModifier),
            None
        );
        assert_eq!(
            PolicyConsumer::for_modifier(ModifierKey::AllPowerCost),
            None
        );
    }

    #[test]
    fn policy_param_fields_map_defines_scopes_and_required_values() {
        let keys: BTreeSet<&str> = PolicyParamField::ALL
            .into_iter()
            .map(PolicyParamField::define_key)
            .collect();
        assert_eq!(
            keys,
            [
                "BASE_POSSIBLE_POLICIES",
                "BASE_FREE_POLICIES",
                "FREE_POLICIES_PER_CATEGORY",
                "MAX_ACTIVE_POLICIES",
                "POLICY_COST",
                "MINIMUM_POLICY_TIME",
            ]
            .into_iter()
            .collect()
        );
        assert_eq!(
            PolicyParamField::TotalLimit.scope(),
            PolicyParamScope::Global
        );
        assert_eq!(
            PolicyParamField::MonthlyCost.scope(),
            PolicyParamScope::Global
        );
        assert_eq!(
            PolicyParamField::MinimumYears.scope(),
            PolicyParamScope::Global
        );
        assert_eq!(
            PolicyParamField::PossiblePerKind.scope(),
            PolicyParamScope::PerKind
        );
        assert_eq!(
            PolicyParamField::FreePerKind.scope(),
            PolicyParamScope::PerKind
        );
        assert_eq!(
            PolicyParamField::AlternativeFree.scope(),
            PolicyParamScope::PerKind
        );
        let params = PolicyParams {
            possible_per_kind: Some(3),
            free_per_kind: Some(1),
            alternative_free: Some(1),
            total_limit: Some(5),
            monthly_cost: Some(1),
            minimum_years: Some(10),
        };
        assert_eq!(params.value(PolicyParamField::TotalLimit), Some(5));
        assert_eq!(params.value(PolicyParamField::MonthlyCost), Some(1));
        assert_eq!(params.value(PolicyParamField::MinimumYears), Some(10));
        assert_eq!(params.value(PolicyParamField::PossiblePerKind), Some(3));
        assert_eq!(params.value(PolicyParamField::FreePerKind), Some(1));
        assert_eq!(params.value(PolicyParamField::AlternativeFree), Some(1));
    }
}
