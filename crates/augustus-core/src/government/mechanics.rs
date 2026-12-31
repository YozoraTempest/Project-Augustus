// SPDX-License-Identifier: GPL-3.0-only

//! 政府机制的声明层：政府资源（power）、交互动作、修正窗口以及编译期可复用的
//! 纯读支持性检查。这里只保存来自内容的声明与能力分类，不包含国家运行状态。

use super::{DeclaredFlag, GovernmentRules};
use crate::MonarchPowerKind;
use crate::PolicyRules;
use crate::script::{
    EffectStmt, EventDef, FervorSelector, ModifierDef, ScopeKind, ScriptCatalog, TriggerExpr,
    WeightSpec, policy_definition_executable,
};
use crate::{FaithResourceRules, ModifierKey, ModifierValue};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 1 点资源 / 界限 / 费用对应 1000 毫点。
pub const POWER_MILLI_PER_POINT: i64 = 1_000;
/// 1 点月流量（含发展度折算）对应 1_000_000 微点。
pub const POWER_MICRO_PER_POINT: i64 = 1_000_000;
/// 修正窗口缺省终点（100 点）的毫点值。
pub const DEFAULT_MODIFIER_END_MILLI: i64 = 100 * POWER_MILLI_PER_POINT;

/// 由国家实时状态缩放的静态段。传统、过扩和超容使用各自的结算精度。
pub const COUNTRY_POWER_SOURCES: &[&str] = &[
    "doom",
    "knowledge_sharing",
    "stability",
    "absolutism",
    "in_golden_era",
    "war_exhaustion",
    "positive_stability",
    "negative_stability",
    "inflation",
    "corruption",
    "prestige",
    "bankruptcy",
    "war",
    "peace",
    "legitimacy",
    "ruler_adm",
    "ruler_dip",
    "ruler_mil",
    "republican_tradition",
    "inverse_republican_tradition",
    "devotion",
    "power_projection",
];

/// 普通政体余额修正与生成键共用基数，但只有列出的字段会进入国家属性。
pub const GOVERNMENT_BALANCE_RATES: &[(&str, &str, ModifierKey)] = &[
    (
        "republican_tradition",
        "global_unrest",
        ModifierKey::GlobalUnrest,
    ),
    (
        "republican_tradition",
        "reform_progress_growth",
        ModifierKey::ReformProgressGrowth,
    ),
    (
        "republican_tradition",
        "burghers_loyalty_modifier",
        ModifierKey::BurghersLoyaltyModifier,
    ),
    (
        "republican_tradition",
        "vaisyas_loyalty_modifier",
        ModifierKey::VaisyasLoyaltyModifier,
    ),
    (
        "inverse_republican_tradition",
        "stability_cost_modifier",
        ModifierKey::StabilityCostModifier,
    ),
    ("horde_unity", "global_unrest", ModifierKey::GlobalUnrest),
    ("horde_unity", "discipline", ModifierKey::Discipline),
    (
        "country_development",
        "horde_unity",
        ModifierKey::YearlyHordeUnity,
    ),
];

fn always_true() -> TriggerExpr {
    TriggerExpr::Always(true)
}

/// 由资源 ID 生成的修正键种类：`monthly_<power>` 或 `<power>_gain_modifier`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerModifierValueKind {
    Monthly,
    Gain,
}

/// 声明分流后的资源生成修正值。
///
/// `Monthly` 的 `amount` 为每百万分点（1 点/月 = 1_000_000）；
/// `Gain` 的 `amount` 为相对增益的百万分点（1.0 = 1_000_000）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PowerModifierValue {
    pub power_id: String,
    pub kind: PowerModifierValueKind,
    pub amount: i64,
}

/// 最终资源索引中可唯一解析的生成修正键。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedPowerModifierKey {
    pub power_id: String,
    pub kind: PowerModifierValueKind,
}

/// 资源修正窗口类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerModifierKind {
    Scaled,
    ReverseScaled,
    Range,
}

/// 一个资源随当前值缩放的修正窗口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PowerModifier {
    pub kind: PowerModifierKind,
    /// 缩放窗口起点（毫点，1 点 = 1000）；缺省 0。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_value: Option<i64>,
    /// 缩放窗口终点（毫点，1 点 = 1000）；缺省 100 点。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_value: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extend_beyond_value: DeclaredFlag,
    #[serde(default = "always_true")]
    pub trigger: TriggerExpr,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<(ModifierKey, ModifierValue)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub power_values: Vec<PowerModifierValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
}

/// 机制声明的单个资源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MechanicPower {
    pub id: String,
    /// 下限（毫点，1 点 = 1000）；缺省按 0 处理但保留省略状态。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    /// 上限（毫点，1 点 = 1000）；声明必须给出，不发明缺省。
    pub max: i64,
    /// 缺省值（毫点，1 点 = 1000）；缺省按 0 处理但保留省略状态。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<i64>,
    /// 基础月增（微点/月，1 点 = 1_000_000）；缺省按 0 处理但保留省略状态。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_monthly_growth: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monarch_power: Option<MonarchPowerKind>,
    /// 按发展度缩放的月增（微点/月，1 点 = 1_000_000）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub development_scaled_monthly_growth: Option<i64>,
    /// 按发展度缩放且带 cap 的月增（微点/月，1 点 = 1_000_000）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub development_scaled_capped_monthly_growth: Option<i64>,
    /// 发展度缩放比率上限（百万分比率，1.0 = 1_000_000）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub development_scale_cap: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_on_new_ruler: DeclaredFlag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub increases_with_global: DeclaredFlag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_good: DeclaredFlag,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<PowerModifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_max_reached: Vec<EffectStmt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_min_reached: Vec<EffectStmt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gui: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_before_interactions: DeclaredFlag,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
}

impl MechanicPower {
    /// 缺省 min 按普通非负族取 0（保留 `min` 原始缺省状态）。
    pub fn effective_min(&self) -> i64 {
        self.min.unwrap_or(0)
    }

    /// 缺省 default 按普通非负族取 0（保留 `default` 原始缺省状态）。
    pub fn effective_default(&self) -> i64 {
        self.default.unwrap_or(0)
    }

    /// 缺省基础月增按 readme 为 0（保留原始缺省状态）。
    pub fn effective_base_monthly_growth(&self) -> i64 {
        self.base_monthly_growth.unwrap_or(0)
    }
}

/// 机制声明的单个交互动作。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MechanicInteraction {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_type: Option<String>,
    /// 单次价格（毫点，1 点 = 1000）；负数由诊断与支持性检查阻断。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<i64>,
    /// 冷却整年数；缺省与显式 0 分开保存。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_years: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_desc: Option<String>,
    #[serde(default = "always_true")]
    pub trigger: TriggerExpr,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect: Vec<EffectStmt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_chance: Option<WeightSpec>,
    #[serde(default)]
    pub ai_empty: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gui: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
}
impl MechanicInteraction {
    /// In a power purchase, cost_type identifies the resource received. The
    /// matched trigger and effect already check and spend the monarch points.
    pub fn military_purchase(&self, mechanic: &str) -> Option<(u32, i64)> {
        use crate::script::{CompareOp, Metric};
        let [
            payment,
            EffectStmt::GovernmentPowerChange {
                mechanic_id,
                power_id,
                change: crate::PowerChange::AddMilli(gain),
            },
        ] = self.effect.as_slice()
        else {
            return None;
        };
        let TriggerExpr::And(conditions) = &self.trigger else {
            return None;
        };
        let cost = match payment {
            EffectStmt::MonarchPowerCost(crate::MonarchPowerKind::Mil, cost) => *cost,
            EffectStmt::AddMilPower(delta) => delta.checked_neg()?,
            _ => return None,
        };
        (self.cost.is_none()
            && self.cost_type.as_ref() == Some(power_id)
            && mechanic == mechanic_id
            && *gain > 0
            && cost > 0
            && conditions.contains(&TriggerExpr::Compare(
                Metric::MilPower,
                CompareOp::Ge,
                i64::from(cost),
            )))
        .then_some((cost as u32, *gain))
    }
}

/// 一个政府机制声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentMechanicDef {
    pub id: String,
    /// 声明中是否存在 `available` 块；缺失时不能确认资格。
    #[serde(default)]
    pub declared_available: bool,
    #[serde(default = "always_true")]
    pub available: TriggerExpr,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub powers: Vec<MechanicPower>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interactions: Vec<MechanicInteraction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_icon_gfx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_icon_index: Option<u32>,
}

impl GovernmentMechanicDef {
    /// 按机制内局部 ID 查找唯一资源；同名重复时视为歧义而不取首个。
    pub fn power(&self, id: &str) -> Option<&MechanicPower> {
        let mut matches = self.powers.iter().filter(|power| power.id == id);
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    /// 按机制内局部 ID 查找唯一交互动作；同名重复时视为歧义而不取首个。
    pub fn interaction(&self, id: &str) -> Option<&MechanicInteraction> {
        let mut matches = self
            .interactions
            .iter()
            .filter(|interaction| interaction.id == id);
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    pub fn is_ambiguous_power(&self, id: &str) -> bool {
        self.powers
            .iter()
            .filter(|power| power.id == id)
            .take(2)
            .count()
            > 1
    }

    pub fn is_ambiguous_interaction(&self, id: &str) -> bool {
        self.interactions
            .iter()
            .filter(|interaction| interaction.id == id)
            .take(2)
            .count()
            > 1
    }
}

/// 支持性缺口的稳定分类码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportGapCode {
    UnknownMechanic,
    UnknownPower,
    UnknownInteraction,
    AmbiguousPower,
    AmbiguousInteraction,
    UnknownGate,
    UnsupportedKey,
    UnsupportedTrigger,
    UnsupportedEffect,
    InvalidPowerRange,
    DefaultOutOfRange,
    ConflictingDevelopmentGrowth,
    UnpairedDevelopmentScaleCap,
    InvalidModifierRange,
    ZeroModifierRange,
    CostWithoutType,
    /// 声明费用不可结算，或无声明费用的动作含有未声明的外部扣款。
    UnsupportedCost,
    /// 跨机制同名默认冷却动作的正年限组合尚未校准。
    AmbiguousCooldownToken,
    NegativeCost,
    MissingCostAmount,
    MissingCooldownSemantics,
    EmptyEffect,
    UnsupportedEvent,
    UnverifiedEvent,
    CyclicEvent,
    UnknownReference,
    /// 生成资源修正键在尚未接入的修正来源目录中存在非零值。
    UnverifiedSource,
    /// 发展度封顶/负向缩放语义尚未经原版实机校准。
    UnverifiedDevelopmentScaling,
    /// 双极资源（同时存在负下限与正上限）的缩放窗口未校准。
    UnverifiedBipolarWindow,
    /// 君主技能换算斜率尚未校准；作为非阻断校准缺口报告。
    UnverifiedRulerConversion,
    /// 同名修正跨目录冲突，已有事件定义保留但动作歧义必须阻断。
    AmbiguousModifier,
    /// 修正声明中存在已知但格式非法的键，引用该修正的动作必须阻断。
    InvalidModifier,
    /// 动作新增的修正没有可生效的有效载荷。
    EmptyModifier,
    /// 已接通的修正仍有未映射键，只报告数值覆盖缺口而不伪造数值。
    NumericCoverageGap,
}

/// 资源是否因未校准的缩放组合而不能结算或写入。
pub(crate) fn power_calibration_block(power: &MechanicPower) -> Option<SupportGapCode> {
    if power.development_scaled_capped_monthly_growth.is_some()
        || power
            .development_scaled_monthly_growth
            .is_some_and(|growth| growth < 0)
    {
        return Some(SupportGapCode::UnverifiedDevelopmentScaling);
    }
    if power.effective_min() < 0
        && power.max > 0
        && power
            .modifiers
            .iter()
            .any(|modifier| !modifier.values.is_empty() || !modifier.power_values.is_empty())
    {
        return Some(SupportGapCode::UnverifiedBipolarWindow);
    }
    None
}

/// 缺口所属能力面；触发器与实际写入分开。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportCategory {
    Declaration,
    Trigger,
    Effect,
    Cost,
    Cooldown,
    Modifier,
    Event,
    Display,
    Ai,
    /// 已接通行为但存在未校准项的报告项。
    Calibration,
    /// 修正仍有未映射数值键的覆盖缺口报告项。
    Coverage,
}

impl SupportCategory {
    /// 显示与 AI 权重缺键不阻断合法人类动作。
    pub fn is_blocking(self) -> bool {
        !matches!(
            self,
            Self::Display | Self::Ai | Self::Calibration | Self::Coverage
        )
    }
}

/// 一条支持性缺口：稳定码、能力面、声明路径与可选细节。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SupportGap {
    pub code: SupportGapCode,
    pub category: SupportCategory,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// 纯读支持性检查结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SupportReport {
    pub supported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_block: Option<SupportGapCode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<SupportGap>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
}

impl SupportReport {
    pub fn is_supported(&self) -> bool {
        self.supported
    }
}

struct SupportAnalyzer<'a> {
    runtime: bool,
    rules: &'a GovernmentRules,
    events: Option<&'a BTreeMap<String, EventDef>>,
    modifiers: Option<&'a BTreeMap<String, ModifierDef>>,
    ambiguous_modifiers: Option<&'a BTreeSet<String>>,
    catalog: Option<&'a ScriptCatalog>,
    faith_rules: Option<&'a FaithResourceRules>,
    policy_rules: Option<&'a PolicyRules>,
    gaps: Vec<SupportGap>,
    keys: BTreeSet<String>,
    event_path: Vec<String>,
    verified_events: BTreeSet<String>,
    cycle_count: usize,
}

impl<'a> SupportAnalyzer<'a> {
    fn new(rules: &'a GovernmentRules, events: Option<&'a BTreeMap<String, EventDef>>) -> Self {
        Self {
            rules,
            events,
            modifiers: None,
            ambiguous_modifiers: None,
            catalog: None,
            faith_rules: None,
            policy_rules: None,
            gaps: Vec::new(),
            keys: BTreeSet::new(),
            event_path: Vec::new(),
            verified_events: BTreeSet::new(),
            cycle_count: 0,
            runtime: false,
        }
    }

    fn gap(
        &mut self,
        code: SupportGapCode,
        category: SupportCategory,
        path: impl Into<String>,
        detail: Option<String>,
    ) {
        self.gaps.push(SupportGap {
            code,
            category,
            path: path.into(),
            detail,
        });
    }

    fn push_key(&mut self, key: impl Into<String>) {
        self.keys.insert(key.into());
    }

    fn finish(mut self) -> SupportReport {
        let mut seen = BTreeSet::new();
        self.gaps.retain(|gap| {
            seen.insert((gap.code, gap.category, gap.path.clone(), gap.detail.clone()))
        });
        let first_block = self
            .gaps
            .iter()
            .find(|gap| gap.category.is_blocking())
            .map(|gap| gap.code);
        SupportReport {
            supported: first_block.is_none(),
            first_block,
            gaps: self.gaps,
            unsupported_keys: self.keys.into_iter().collect(),
        }
    }

    fn check_trigger(&mut self, trigger: &TriggerExpr, path: &str, category: SupportCategory) {
        use TriggerExpr::*;
        match trigger {
            Unsupported => self.gap(SupportGapCode::UnsupportedTrigger, category, path, None),
            And(terms) | Or(terms) => {
                for (index, term) in terms.iter().enumerate() {
                    self.check_trigger(term, &format!("{path}[{index}]"), category);
                }
            }
            Not(inner) => self.check_trigger(inner, &format!("{path}.not"), category),
            ScriptDescription(_, inner) | HiddenTrigger(inner) => {
                self.check_trigger(inner, path, category);
            }
            TriggerIf { limit, body } => {
                self.check_trigger(limit, &format!("{path}.limit"), category);
                self.check_trigger(body, &format!("{path}.body"), category);
            }
            AnyElector(inner)
            | AllOwnedProvince(inner)
            | AllStateProvince(inner)
            | AllSubjectCountry(inner)
            | AnyOwnedProvince(inner)
            | AnyCountry(inner)
            | AllCountry(inner)
            | AnyNeighborCountry(inner)
            | AllNeighborCountry(inner)
            | AnyNeighborProvince(inner)
            | AnySubjectCountry(inner)
            | AnyFriendlyCoastBorderProvince(inner) => {
                self.check_trigger(inner, &format!("{path}.body"), category);
            }
            Scope(_, inner) => self.check_trigger(inner, &format!("{path}.scope"), category),
            GeoScope { body, .. } => {
                self.check_trigger(body, &format!("{path}.area"), category);
            }
            CountOwned { body, .. } => {
                self.check_trigger(body, &format!("{path}.count"), category);
            }
            NumOfOwnedProvincesWith { body, .. } => {
                self.check_trigger(body, &format!("{path}.provinces"), category);
            }
            CalcTrueIf { terms, .. } => {
                for (index, term) in terms.iter().enumerate() {
                    self.check_trigger(term, &format!("{path}.terms[{index}]"), category);
                }
            }
            InstitutionOrigin(_, inner) => {
                self.check_trigger(inner, &format!("{path}.origin"), category);
            }
            HasGovernmentMechanic(id) if self.rules.mechanic(id).is_none() => {
                self.gap(
                    SupportGapCode::UnknownMechanic,
                    category,
                    path,
                    Some(id.clone()),
                );
            }
            HasGovernmentPower {
                mechanic_id,
                power_id,
                ..
            }
            | GovernmentPowerFrozen {
                mechanic_id,
                power_id,
            } => self.check_power_reference(mechanic_id, power_id, path, category),
            HasActiveFervor(FervorSelector::Focus(id)) => {
                if self
                    .faith_rules
                    .is_some_and(|rules| !rules.foci.is_empty() && !rules.foci.contains_key(id))
                {
                    self.gap(
                        SupportGapCode::UnknownReference,
                        category,
                        path,
                        Some(format!("unknown_focus:{id}")),
                    );
                }
            }
            UsesFaithResource(_) | HasActiveFervor(_) | IsReformationCenter => {}
            HasActivePolicy(id) => self.check_policy_reference(id, path, category),
            _ => {}
        }
    }

    fn check_policy_reference(&mut self, id: &str, path: &str, category: SupportCategory) {
        let Some(rules) = self.policy_rules else {
            self.gap(
                SupportGapCode::UnknownReference,
                category,
                path,
                Some(format!("unknown_policy:{id}")),
            );
            return;
        };
        if let Some(def) = rules.definition(id) {
            if !policy_definition_executable(def) {
                self.gap(
                    SupportGapCode::UnsupportedTrigger,
                    category,
                    path,
                    Some(format!("policy_unsupported:{id}")),
                );
            }
        } else if rules.disabled.contains_key(id) {
            self.gap(
                SupportGapCode::UnsupportedTrigger,
                category,
                path,
                Some(format!("policy_disabled:{id}")),
            );
        } else {
            self.gap(
                SupportGapCode::UnknownReference,
                category,
                path,
                Some(format!("unknown_policy:{id}")),
            );
        }
    }

    fn check_power_reference(
        &mut self,
        mechanic_id: &str,
        power_id: &str,
        path: &str,
        category: SupportCategory,
    ) {
        let Some(def) = self.rules.mechanic(mechanic_id) else {
            self.gap(
                SupportGapCode::UnknownMechanic,
                category,
                path,
                Some(mechanic_id.to_owned()),
            );
            return;
        };
        if def.is_ambiguous_power(power_id) {
            self.gap(
                SupportGapCode::AmbiguousPower,
                category,
                path,
                Some(format!("{mechanic_id}:{power_id}")),
            );
        } else if def.power(power_id).is_none() {
            self.gap(
                SupportGapCode::UnknownPower,
                category,
                path,
                Some(format!("{mechanic_id}:{power_id}")),
            );
        }
    }

    fn check_effects(&mut self, effects: &[EffectStmt], path: &str) {
        for (index, effect) in effects.iter().enumerate() {
            self.check_effect(effect, &format!("{path}[{index}]"));
        }
    }

    // 只在每个分支都有阻断写入时拒绝整棵条件树。没有 else 就有不写入的路径。
    fn guaranteed_blocker<'b>(&self, effect: &'b EffectStmt) -> Option<&'b EffectStmt> {
        use EffectStmt::*;
        let blocker =
            |body: &'b [EffectStmt]| body.iter().find_map(|stmt| self.guaranteed_blocker(stmt));
        match effect {
            Unsupported
            | UnsupportedNamed(_)
            | UnsupportedGovernment(_)
            | InvalidGovernmentEffect(_)
            | InvalidFaithEffect(_) => Some(effect),
            AddModifier { id, .. }
                if self
                    .catalog
                    .is_some_and(|catalog| !catalog.valid_interaction_modifier(id)) =>
            {
                Some(effect)
            }
            If {
                branches,
                otherwise,
            } => {
                let failure = blocker(otherwise)?;
                branches
                    .iter()
                    .all(|(_, body)| blocker(body).is_some())
                    .then_some(failure)
            }
            Random { chance_milli, body } if *chance_milli >= 1000 => blocker(body),
            _ => None,
        }
    }

    fn check_effect(&mut self, effect: &EffectStmt, path: &str) {
        if self.runtime && effect.has_scoped_body() {
            if let Some(blocker) = self.guaranteed_blocker(effect) {
                self.check_effect(blocker, path);
            }
            return;
        }
        use EffectStmt::*;
        match effect {
            Unsupported => {
                self.gap(
                    SupportGapCode::UnsupportedEffect,
                    SupportCategory::Effect,
                    path,
                    Some("unsupported_effect".into()),
                );
                self.push_key("unsupported_effect");
            }
            AddPatriarchAuthority(_) if !self.runtime => {
                self.gap(
                    SupportGapCode::UnsupportedEffect,
                    SupportCategory::Effect,
                    path,
                    Some("add_patriarch_authority".into()),
                );
                self.push_key("add_patriarch_authority");
            }
            UnsupportedNamed(key) | UnsupportedGovernment(key) => {
                self.gap(
                    SupportGapCode::UnsupportedEffect,
                    SupportCategory::Effect,
                    path,
                    Some(key.clone()),
                );
                self.push_key(key.clone());
            }
            InvalidGovernmentEffect(key) => {
                self.gap(
                    SupportGapCode::UnsupportedEffect,
                    SupportCategory::Effect,
                    path,
                    Some(format!("invalid:{key}")),
                );
                self.push_key(key.clone());
            }
            InvalidFaithEffect(key) => {
                self.gap(
                    SupportGapCode::UnsupportedEffect,
                    SupportCategory::Effect,
                    path,
                    Some(format!("invalid:{key}")),
                );
                self.push_key(key.clone());
            }
            AddFaithResource { .. } | ChangeReligion(_) | ChangeReligionScoped(_) => {}
            GovernmentPowerChange {
                mechanic_id,
                power_id,
                ..
            } => self.check_power_reference(mechanic_id, power_id, path, SupportCategory::Effect),
            AddModifier { id, .. } | RemoveModifier(id) => {
                let Some(modifiers) = self.modifiers else {
                    return;
                };
                if self
                    .ambiguous_modifiers
                    .is_some_and(|ambiguous| ambiguous.contains(id))
                {
                    self.gap(
                        SupportGapCode::AmbiguousModifier,
                        SupportCategory::Effect,
                        path,
                        Some(id.clone()),
                    );
                    self.push_key(id.clone());
                    return;
                }
                let Some(def) = modifiers.get(id) else {
                    self.gap(
                        SupportGapCode::UnknownReference,
                        SupportCategory::Effect,
                        path,
                        Some(format!("unknown_modifier:{id}")),
                    );
                    self.push_key(id.clone());
                    return;
                };
                if matches!(effect, RemoveModifier(_)) {
                    if !def.unsupported_keys.is_empty() {
                        self.gap(
                            SupportGapCode::NumericCoverageGap,
                            SupportCategory::Coverage,
                            path,
                            Some(format!("{id}:{}", def.unsupported_keys.join(","))),
                        );
                    }
                } else if matches!(effect, AddModifier { .. }) {
                    if !def.invalid_keys.is_empty() {
                        self.gap(
                            SupportGapCode::InvalidModifier,
                            SupportCategory::Effect,
                            path,
                            Some(format!("{id}:{}", def.invalid_keys.join(","))),
                        );
                        self.push_key(id.clone());
                    } else if def.values.is_empty() && def.power_values.is_empty() {
                        self.gap(
                            SupportGapCode::EmptyModifier,
                            SupportCategory::Effect,
                            path,
                            Some(id.clone()),
                        );
                        self.push_key(id.clone());
                    } else if !def.unsupported_keys.is_empty() {
                        self.gap(
                            SupportGapCode::NumericCoverageGap,
                            SupportCategory::Coverage,
                            path,
                            Some(format!("{id}:{}", def.unsupported_keys.join(","))),
                        );
                    }
                }
            }
            Scope(_, body) => self.check_effects(body, &format!("{path}.scope")),
            If {
                branches,
                otherwise,
            } => {
                for (index, (limit, body)) in branches.iter().enumerate() {
                    self.check_trigger(
                        limit,
                        &format!("{path}.if[{index}].limit"),
                        SupportCategory::Trigger,
                    );
                    self.check_effects(body, &format!("{path}.if[{index}].body"));
                }
                self.check_effects(otherwise, &format!("{path}.else"));
            }
            Random { body, .. } => self.check_effects(body, &format!("{path}.random")),
            RandomList(items) => {
                for (index, (weight, body)) in items.iter().enumerate() {
                    for (factor_index, factor) in weight.modifiers.iter().enumerate() {
                        self.check_trigger(
                            &factor.trigger,
                            &format!("{path}.random_list[{index}].modifier[{factor_index}]"),
                            SupportCategory::Trigger,
                        );
                    }
                    self.check_effects(body, &format!("{path}.random_list[{index}].body"));
                }
            }
            GeoEffect { limit, body, .. } => {
                self.check_trigger(limit, &format!("{path}.limit"), SupportCategory::Trigger);
                self.check_effects(body, &format!("{path}.body"));
            }
            EveryProvince { limit, body }
            | EveryOwnedProvince { limit, body }
            | RandomOwnedProvince { limit, body }
            | EveryCountry { limit, body }
            | RandomCountry { limit, body }
            | EveryNeighborCountry { limit, body }
            | EveryNeighborProvince { limit, body }
            | EverySubjectCountry { limit, body }
            | RelatedCountries { limit, body, .. }
            | EveryElector { limit, body } => {
                self.check_trigger(limit, &format!("{path}.limit"), SupportCategory::Trigger);
                self.check_effects(body, &format!("{path}.body"));
            }
            ScheduleEvent { kind, id, .. } => self.check_schedule_event(*kind, id, path),
            AddGovernmentReform(id) | RemoveGovernmentReform(id) | UnlockGovernmentReform(id) => {
                if self.rules.reform(id).is_none() {
                    self.gap(
                        SupportGapCode::UnknownReference,
                        SupportCategory::Effect,
                        path,
                        Some(format!("unknown_reform:{id}")),
                    );
                } else if !self.runtime && matches!(effect, AddGovernmentReform(_)) {
                    if let Some(support) = self.rules.reform_hook_support(id)
                        && !support.effect_supported
                    {
                        self.gap(
                            SupportGapCode::UnsupportedEffect,
                            SupportCategory::Effect,
                            path,
                            Some(format!("hook_effect:{id}")),
                        );
                    }
                } else if !self.runtime
                    && matches!(effect, RemoveGovernmentReform(_))
                    && let Some(support) = self.rules.reform_hook_support(id)
                    && (!support.removed_effect_supported || !support.post_removed_effect_supported)
                {
                    self.gap(
                        SupportGapCode::UnsupportedEffect,
                        SupportCategory::Effect,
                        path,
                        Some(format!("hook_removed:{id}")),
                    );
                }
            }
            ChangeGovernment(kind) => {
                if kind == "native_sponsor_scope" {
                    self.gap(
                        SupportGapCode::UnsupportedEffect,
                        SupportCategory::Effect,
                        path,
                        Some("native_sponsor_scope".into()),
                    );
                    self.push_key("native_sponsor_scope");
                } else if self.rules.government(kind).is_none() {
                    self.gap(
                        SupportGapCode::UnknownReference,
                        SupportCategory::Effect,
                        path,
                        Some(format!("unknown_government:{kind}")),
                    );
                }
            }
            _ => {}
        }
    }

    fn check_schedule_event(&mut self, kind: ScopeKind, id: &str, path: &str) {
        let Some(events) = self.events else {
            self.gap(
                SupportGapCode::UnverifiedEvent,
                SupportCategory::Event,
                path,
                Some(id.to_owned()),
            );
            return;
        };
        let Some(event) = events.get(id) else {
            self.gap(
                SupportGapCode::UnsupportedEvent,
                SupportCategory::Event,
                path,
                Some(format!("missing:{id}")),
            );
            return;
        };
        if event.kind != kind {
            self.gap(
                SupportGapCode::UnsupportedEvent,
                SupportCategory::Event,
                path,
                Some(format!("kind_mismatch:{id}")),
            );
            return;
        }
        if self.event_path.iter().any(|entry| entry == id) {
            self.gap(
                SupportGapCode::CyclicEvent,
                SupportCategory::Event,
                path,
                Some(id.to_owned()),
            );
            self.cycle_count += 1;
            return;
        }
        if self.verified_events.contains(id) {
            return;
        }
        let gaps_before = self.gaps.len();
        let cycles_before = self.cycle_count;
        self.event_path.push(id.to_owned());
        let base = format!("{path}.event[{id}]");
        self.check_effects(&event.immediate, &format!("{base}.immediate"));
        for (index, option) in event.options.iter().enumerate() {
            if static_trigger_value(&option.trigger) == Some(false) {
                continue;
            }
            let option_base = format!("{base}.options[{index}]");
            self.check_trigger(
                &option.trigger,
                &format!("{option_base}.trigger"),
                SupportCategory::Trigger,
            );
            self.check_effects(&option.effect, &format!("{option_base}.effect"));
        }
        self.check_effects(&event.after, &format!("{base}.after"));
        self.event_path.pop();
        if self.gaps.len() == gaps_before && self.cycle_count == cycles_before {
            self.verified_events.insert(id.to_owned());
        }
    }

    /// 无声明费用动作的外部扣款检查；继续展开定时事件链。
    fn undeclared_cost_issue(
        &self,
        effects: &[EffectStmt],
        depth: u8,
        seen: &mut BTreeSet<String>,
    ) -> Option<String> {
        if depth > 8 {
            return Some("undeclared_cost_depth".into());
        }
        for effect in effects {
            if let Some(key) = effect.undeclared_cost_key() {
                return Some(key.to_owned());
            }
            let mut ids = Vec::new();
            effect.collect_scheduled_event_ids(&mut ids);
            let Some(events) = self.events else {
                continue;
            };
            for id in ids {
                if !seen.insert(id.clone()) {
                    continue;
                }
                let Some(event) = events.get(&id) else {
                    continue;
                };
                if let Some(key) = self.undeclared_cost_issue(&event.immediate, depth + 1, seen) {
                    return Some(key);
                }
                for option in &event.options {
                    if static_trigger_value(&option.trigger) == Some(false) {
                        continue;
                    }
                    if let Some(key) = self.undeclared_cost_issue(&option.effect, depth + 1, seen) {
                        return Some(key);
                    }
                }
                if let Some(key) = self.undeclared_cost_issue(&event.after, depth + 1, seen) {
                    return Some(key);
                }
            }
        }
        None
    }
}

fn static_trigger_value(trigger: &TriggerExpr) -> Option<bool> {
    use TriggerExpr::*;
    match trigger {
        Always(value) => Some(*value),
        Not(inner) => static_trigger_value(inner).map(|value| !value),
        ScriptDescription(_, inner) | HiddenTrigger(inner) => static_trigger_value(inner),
        And(terms) => {
            let mut value = Some(true);
            for term in terms {
                match static_trigger_value(term) {
                    Some(false) => return Some(false),
                    Some(true) => {}
                    None => value = None,
                }
            }
            value
        }
        Or(terms) => {
            let mut value = Some(false);
            for term in terms {
                match static_trigger_value(term) {
                    Some(true) => return Some(true),
                    Some(false) => {}
                    None => value = None,
                }
            }
            value
        }
        _ => None,
    }
}

fn analyze_mechanic_header(a: &mut SupportAnalyzer<'_>, def: &GovernmentMechanicDef) {
    for (index, key) in def.unsupported_keys.iter().enumerate() {
        a.gap(
            SupportGapCode::UnsupportedKey,
            SupportCategory::Declaration,
            format!("mechanic.unsupported_keys[{index}]"),
            Some(key.clone()),
        );
        a.push_key(key.clone());
    }
    if !def.declared_available {
        a.gap(
            SupportGapCode::UnknownGate,
            SupportCategory::Declaration,
            "available",
            Some("missing".into()),
        );
    } else {
        a.check_trigger(&def.available, "available", SupportCategory::Trigger);
    }
}

fn analyze_power(a: &mut SupportAnalyzer<'_>, index: usize, power: &MechanicPower) {
    let base = format!("powers[{index}]");
    for (key_index, key) in power.unsupported_keys.iter().enumerate() {
        a.gap(
            SupportGapCode::UnsupportedKey,
            SupportCategory::Declaration,
            format!("{base}.unsupported_keys[{key_index}]"),
            Some(key.clone()),
        );
        a.push_key(key.clone());
    }
    if let Some(catalog) = a.catalog {
        for (key, suppressed) in [
            (
                format!("monthly_{}", power.id),
                power.increases_with_global == Some(false),
            ),
            (format!("{}_gain_modifier", power.id), false),
        ] {
            // 只有已核对的军事化月增可独立结算已连接的自身衰减。
            // 未接入的理念、奇观等仍列在覆盖缺口中，不能据此放行 Gain 或其他资源。
            let linked_decay = matches!(
                key.as_str(),
                "monthly_militarized_society"
                    | "monthly_prussian_militarized_society_1"
                    | "monthly_prussian_militarized_society_2"
                    | "monthly_prussian_militarized_society_3"
            ) && power.modifiers.iter().any(|m| {
                m.kind == PowerModifierKind::Scaled
                    && m.power_values.iter().any(|v| {
                        v.power_id == power.id
                            && v.kind == PowerModifierValueKind::Monthly
                            && v.amount < 0
                    })
            });
            for id in [
                "over_extension",
                "over_governing_capacity_modifier",
                "army_tradition",
                "navy_tradition",
            ]
            .into_iter()
            .chain(catalog.static_power_sources().map(String::as_str))
            {
                if !a
                    .modifiers
                    .and_then(|defs| defs.get(id))
                    .is_some_and(|def| def.invalid_keys.contains(&key))
                {
                    continue;
                }
                a.gap(
                    SupportGapCode::InvalidModifier,
                    SupportCategory::Modifier,
                    format!("{base}.{id}"),
                    Some(key.clone()),
                );
                a.push_key(key.clone());
            }
            if let Some(sources) = catalog.unverified_static_power_sources.get(&key) {
                // 已知自身衰减不能替代未知静态段的生效条件。
                for id in sources {
                    a.gap(
                        SupportGapCode::UnverifiedSource,
                        if suppressed {
                            SupportCategory::Coverage
                        } else {
                            SupportCategory::Declaration
                        },
                        format!("{base}.static_modifiers.{id}"),
                        Some(key.clone()),
                    );
                }
                a.push_key(key);
            } else if catalog.uncovered_power_modifier_keys.contains(&key) {
                a.gap(
                    SupportGapCode::UnverifiedSource,
                    if suppressed || linked_decay || catalog.partial_monthly_keys.contains(&key) {
                        SupportCategory::Coverage
                    } else {
                        SupportCategory::Declaration
                    },
                    format!("{base}.generated_keys"),
                    Some(key.clone()),
                );
                a.push_key(key);
            }
        }
    }
    if power.development_scaled_capped_monthly_growth.is_some()
        || power
            .development_scaled_monthly_growth
            .is_some_and(|growth| growth < 0)
    {
        a.gap(
            SupportGapCode::UnverifiedDevelopmentScaling,
            SupportCategory::Calibration,
            format!("{base}.development_scaled_monthly_growth"),
            Some("development_scale_calibration_pending".into()),
        );
    }
    if power.effective_min() < 0
        && power.max > 0
        && power
            .modifiers
            .iter()
            .any(|modifier| !modifier.values.is_empty() || !modifier.power_values.is_empty())
    {
        a.gap(
            SupportGapCode::UnverifiedBipolarWindow,
            SupportCategory::Calibration,
            format!("{base}.modifiers"),
            Some("bipolar_window_calibration_pending".into()),
        );
    }
    if power.monarch_power.is_some() {
        a.gap(
            SupportGapCode::UnverifiedRulerConversion,
            SupportCategory::Calibration,
            format!("{base}.monarch_power"),
            Some("ruler_coefficient_unverified".into()),
        );
    }
    let min = power.effective_min();
    if min > power.max {
        a.gap(
            SupportGapCode::InvalidPowerRange,
            SupportCategory::Declaration,
            format!("{base}.min"),
            Some("min_gt_max".into()),
        );
    }
    let default = power.effective_default();
    if default < min || default > power.max {
        a.gap(
            SupportGapCode::DefaultOutOfRange,
            SupportCategory::Declaration,
            format!("{base}.default"),
            Some(default.to_string()),
        );
    }
    if power.development_scaled_monthly_growth.is_some()
        && power.development_scaled_capped_monthly_growth.is_some()
    {
        a.gap(
            SupportGapCode::ConflictingDevelopmentGrowth,
            SupportCategory::Declaration,
            format!("{base}.development_scaled_monthly_growth"),
            Some("conflict".into()),
        );
    }
    if power.development_scaled_capped_monthly_growth.is_some()
        != power.development_scale_cap.is_some()
    {
        a.gap(
            SupportGapCode::UnpairedDevelopmentScaleCap,
            SupportCategory::Declaration,
            format!("{base}.development_scale_cap"),
            Some("unpaired".into()),
        );
    }
    for (modifier_index, modifier) in power.modifiers.iter().enumerate() {
        let modifier_base = format!("{base}.modifiers[{modifier_index}]");
        for (key_index, key) in modifier.unsupported_keys.iter().enumerate() {
            a.gap(
                SupportGapCode::UnsupportedKey,
                SupportCategory::Modifier,
                format!("{modifier_base}.unsupported_keys[{key_index}]"),
                Some(key.clone()),
            );
            a.push_key(key.clone());
        }
        a.check_trigger(
            &modifier.trigger,
            &format!("{modifier_base}.trigger"),
            SupportCategory::Trigger,
        );
        let start = modifier.start_value.unwrap_or(0);
        let end = modifier.end_value.unwrap_or(DEFAULT_MODIFIER_END_MILLI);
        match modifier.kind {
            PowerModifierKind::Range if start > end => a.gap(
                SupportGapCode::InvalidModifierRange,
                SupportCategory::Modifier,
                format!("{modifier_base}.start_value"),
                Some("range_start_gt_end".into()),
            ),
            PowerModifierKind::Scaled | PowerModifierKind::ReverseScaled if start == end => {
                a.gap(
                    SupportGapCode::ZeroModifierRange,
                    SupportCategory::Modifier,
                    format!("{modifier_base}.start_value"),
                    Some("zero_denominator".into()),
                );
            }
            _ => {}
        }
        for (value_index, value) in modifier.power_values.iter().enumerate() {
            let occurrences = a
                .rules
                .power_occurrences()
                .get(value.power_id.as_str())
                .map_or(0, Vec::len);
            if occurrences == 0 {
                a.gap(
                    SupportGapCode::UnknownPower,
                    SupportCategory::Modifier,
                    format!("{modifier_base}.power_values[{value_index}]"),
                    Some(value.power_id.clone()),
                );
            } else if occurrences > 1 {
                a.gap(
                    SupportGapCode::AmbiguousPower,
                    SupportCategory::Modifier,
                    format!("{modifier_base}.power_values[{value_index}]"),
                    Some(value.power_id.clone()),
                );
            }
        }
    }
    a.check_effects(&power.on_max_reached, &format!("{base}.on_max_reached"));
    a.check_effects(&power.on_min_reached, &format!("{base}.on_min_reached"));
}

fn analyze_mechanic(a: &mut SupportAnalyzer<'_>, def: &GovernmentMechanicDef) {
    analyze_mechanic_header(a, def);
    let mut first_index: BTreeMap<&str, usize> = BTreeMap::new();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, power) in def.powers.iter().enumerate() {
        first_index.entry(power.id.as_str()).or_insert(index);
        *counts.entry(power.id.as_str()).or_insert(0) += 1;
    }
    for (index, power) in def.powers.iter().enumerate() {
        if counts[power.id.as_str()] > 1 && first_index[power.id.as_str()] == index {
            a.gap(
                SupportGapCode::AmbiguousPower,
                SupportCategory::Declaration,
                format!("powers[{index}]"),
                Some(power.id.clone()),
            );
        }
        analyze_power(a, index, power);
    }
}

fn analyze_interaction(
    a: &mut SupportAnalyzer<'_>,
    def: &GovernmentMechanicDef,
    index: usize,
    interaction: &MechanicInteraction,
) {
    let base = format!("interactions[{index}]");
    for (key_index, key) in interaction.unsupported_keys.iter().enumerate() {
        a.gap(
            SupportGapCode::UnsupportedKey,
            SupportCategory::Declaration,
            format!("{base}.unsupported_keys[{key_index}]"),
            Some(key.clone()),
        );
        a.push_key(key.clone());
    }
    if interaction.cost.is_some() && interaction.cost_type.is_none() {
        a.gap(
            SupportGapCode::CostWithoutType,
            SupportCategory::Cost,
            format!("{base}.cost"),
            None,
        );
    }
    if let Some(cost_type) = &interaction.cost_type {
        let occurrences = def
            .powers
            .iter()
            .filter(|power| power.id == *cost_type)
            .count();
        if occurrences == 0 {
            a.gap(
                SupportGapCode::UnknownPower,
                SupportCategory::Cost,
                format!("{base}.cost_type"),
                Some(cost_type.clone()),
            );
        } else if occurrences > 1 {
            a.gap(
                SupportGapCode::AmbiguousPower,
                SupportCategory::Cost,
                format!("{base}.cost_type"),
                Some(cost_type.clone()),
            );
        } else if occurrences == 1
            && let Some(power) = def.power(cost_type)
            && power_calibration_block(power).is_some()
        {
            a.gap(
                SupportGapCode::UnsupportedCost,
                SupportCategory::Cost,
                format!("{base}.cost_type"),
                Some(format!("power_calibration_pending:{cost_type}")),
            );
        }
        if interaction.cost.is_none() && interaction.military_purchase(&def.id).is_none() {
            a.gap(
                SupportGapCode::MissingCostAmount,
                SupportCategory::Cost,
                format!("{base}.cost"),
                Some(cost_type.clone()),
            );
        }
    }
    if interaction.cost_type.is_none() && interaction.cost.is_none() {
        let mut seen = BTreeSet::new();
        if let Some(key) = a.undeclared_cost_issue(
            interaction.effects_after_shogunate_cost(&def.id),
            0,
            &mut seen,
        ) {
            a.gap(
                SupportGapCode::UnsupportedCost,
                SupportCategory::Cost,
                format!("{base}.effect"),
                Some(format!("undeclared_cost:{key}")),
            );
        }
    }
    if (interaction.cost_type.is_some() || interaction.cost.is_some())
        && let Some(key) = interaction
            .effect
            .iter()
            .find_map(EffectStmt::faith_deduction_key)
    {
        a.gap(
            SupportGapCode::UnsupportedCost,
            SupportCategory::Cost,
            format!("{base}.effect"),
            Some(format!("mixed_faith_cost:{key}")),
        );
    }
    if interaction.cooldown_token.is_none() && interaction.cooldown_years.unwrap_or(0) > 0 {
        let conflict = a.rules.mechanics.iter().any(|(mechanic_id, mechanic)| {
            mechanic_id != &def.id
                && mechanic.interactions.iter().any(|other| {
                    other.id == interaction.id
                        && other.cooldown_token.is_none()
                        && other.cooldown_years.unwrap_or(0) > 0
                })
        });
        if conflict {
            a.gap(
                SupportGapCode::AmbiguousCooldownToken,
                SupportCategory::Cooldown,
                format!("{base}.cooldown_token"),
                Some(interaction.id.clone()),
            );
        }
    }
    if let Some(cost) = interaction.cost
        && cost < 0
    {
        a.gap(
            SupportGapCode::NegativeCost,
            SupportCategory::Cost,
            format!("{base}.cost"),
            Some(cost.to_string()),
        );
    }
    if interaction.cooldown_years.is_none() {
        a.gap(
            SupportGapCode::MissingCooldownSemantics,
            SupportCategory::Cooldown,
            format!("{base}.cooldown_years"),
            Some("missing".into()),
        );
    }
    a.check_trigger(
        &interaction.trigger,
        &format!("{base}.trigger"),
        SupportCategory::Trigger,
    );
    if interaction.effect.is_empty() {
        a.gap(
            SupportGapCode::EmptyEffect,
            SupportCategory::Effect,
            format!("{base}.effect"),
            None,
        );
    } else {
        a.check_effects(&interaction.effect, &format!("{base}.effect"));
    }
    if let Some(ai_chance) = &interaction.ai_chance {
        for (factor_index, factor) in ai_chance.modifiers.iter().enumerate() {
            a.check_trigger(
                &factor.trigger,
                &format!("{base}.ai_chance.modifiers[{factor_index}]"),
                SupportCategory::Ai,
            );
        }
    }
}

struct SupportCatalog<'a> {
    runtime: bool,
    content: &'a ScriptCatalog,
}

fn analyzer_for<'a>(
    rules: &'a GovernmentRules,
    events: Option<&'a BTreeMap<String, EventDef>>,
    catalog: Option<SupportCatalog<'a>>,
) -> SupportAnalyzer<'a> {
    let mut analyzer = SupportAnalyzer::new(rules, events);
    if let Some(SupportCatalog { runtime, content }) = catalog {
        analyzer.catalog = Some(content);
        analyzer.modifiers = Some(&content.modifiers);
        analyzer.ambiguous_modifiers = Some(&content.ambiguous_modifiers);
        analyzer.faith_rules = Some(&content.faith_rules);
        analyzer.policy_rules = Some(&content.policy_rules);
        analyzer.runtime = runtime;
    }
    analyzer
}

fn mechanic_support_report(
    rules: &GovernmentRules,
    events: Option<&BTreeMap<String, EventDef>>,
    catalog: Option<SupportCatalog<'_>>,
    mechanic_id: &str,
) -> SupportReport {
    let mut analyzer = analyzer_for(rules, events, catalog);
    match rules.mechanic(mechanic_id) {
        Some(def) => analyze_mechanic(&mut analyzer, def),
        None => analyzer.gap(
            SupportGapCode::UnknownMechanic,
            SupportCategory::Declaration,
            "mechanic",
            Some(mechanic_id.to_owned()),
        ),
    }
    analyzer.finish()
}

fn power_support_report(
    rules: &GovernmentRules,
    events: Option<&BTreeMap<String, EventDef>>,
    catalog: Option<SupportCatalog<'_>>,
    mechanic_id: &str,
    power_id: &str,
) -> SupportReport {
    let mut analyzer = analyzer_for(rules, events, catalog);
    let Some(def) = rules.mechanic(mechanic_id) else {
        analyzer.gap(
            SupportGapCode::UnknownMechanic,
            SupportCategory::Declaration,
            "mechanic",
            Some(mechanic_id.to_owned()),
        );
        return analyzer.finish();
    };
    analyze_mechanic_header(&mut analyzer, def);
    let matches: Vec<usize> = def
        .powers
        .iter()
        .enumerate()
        .filter_map(|(index, power)| (power.id == power_id).then_some(index))
        .collect();
    match matches.as_slice() {
        [] => analyzer.gap(
            SupportGapCode::UnknownPower,
            SupportCategory::Declaration,
            "power",
            Some(power_id.to_owned()),
        ),
        [first, ..] => {
            if matches.len() > 1 {
                analyzer.gap(
                    SupportGapCode::AmbiguousPower,
                    SupportCategory::Declaration,
                    "power",
                    Some(power_id.to_owned()),
                );
            }
            analyze_power(&mut analyzer, *first, &def.powers[*first]);
        }
    }
    analyzer.finish()
}

fn interaction_support_report(
    rules: &GovernmentRules,
    events: Option<&BTreeMap<String, EventDef>>,
    catalog: Option<SupportCatalog<'_>>,
    mechanic_id: &str,
    interaction_id: &str,
) -> SupportReport {
    let mut analyzer = analyzer_for(rules, events, catalog);
    let Some(def) = rules.mechanic(mechanic_id) else {
        analyzer.gap(
            SupportGapCode::UnknownMechanic,
            SupportCategory::Declaration,
            "mechanic",
            Some(mechanic_id.to_owned()),
        );
        return analyzer.finish();
    };
    analyze_mechanic(&mut analyzer, def);
    let matches: Vec<usize> = def
        .interactions
        .iter()
        .enumerate()
        .filter_map(|(index, interaction)| (interaction.id == interaction_id).then_some(index))
        .collect();
    match matches.as_slice() {
        [] => analyzer.gap(
            SupportGapCode::UnknownInteraction,
            SupportCategory::Declaration,
            "interaction",
            Some(interaction_id.to_owned()),
        ),
        [first, ..] => {
            if matches.len() > 1 {
                analyzer.gap(
                    SupportGapCode::AmbiguousInteraction,
                    SupportCategory::Declaration,
                    "interaction",
                    Some(interaction_id.to_owned()),
                );
            }
            analyze_interaction(&mut analyzer, def, *first, &def.interactions[*first]);
        }
    }
    analyzer.finish()
}

impl GovernmentRules {
    /// 最终机制资源 ID 到声明它的机制 ID 列表（保留重复声明次数）。
    pub fn power_occurrences(&self) -> BTreeMap<&str, Vec<&str>> {
        let mut occurrences: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (mechanic_id, mechanic) in &self.mechanics {
            for power in &mechanic.powers {
                occurrences
                    .entry(power.id.as_str())
                    .or_default()
                    .push(mechanic_id.as_str());
            }
        }
        occurrences
    }

    /// 解析最终资源索引中的生成修正键；无法唯一对应某个最终资源时返回 None。
    pub fn resolve_generated_power_key(&self, key: &str) -> Option<GeneratedPowerModifierKey> {
        let mut candidates: Vec<(&str, PowerModifierValueKind)> = Vec::new();
        if let Some(power_id) = key.strip_prefix("monthly_")
            && !power_id.is_empty()
        {
            candidates.push((power_id, PowerModifierValueKind::Monthly));
        }
        if let Some(power_id) = key.strip_suffix("_gain_modifier")
            && !power_id.is_empty()
        {
            candidates.push((power_id, PowerModifierValueKind::Gain));
        }
        let [(power_id, kind)] = candidates.as_slice() else {
            return None;
        };
        let occurrences = self.power_occurrences();
        if occurrences.get(power_id).map_or(0, Vec::len) != 1 {
            return None;
        }
        Some(GeneratedPowerModifierKey {
            power_id: (*power_id).to_owned(),
            kind: *kind,
        })
    }

    /// 纯读检查机制声明与结算资源（`available` 及全部 power），不读取事件目录。
    pub fn mechanic_support(&self, mechanic_id: &str) -> SupportReport {
        mechanic_support_report(self, None, None, mechanic_id)
    }

    /// 纯读检查单个资源的字段、修正窗口与端点，不读取事件目录。
    pub fn power_support(&self, mechanic_id: &str, power_id: &str) -> SupportReport {
        power_support_report(self, None, None, mechanic_id, power_id)
    }

    /// 纯读检查单个交互的费用、冷却、触发器、效果与 AI/显示缺口分类，不读取事件目录。
    pub fn interaction_support(&self, mechanic_id: &str, interaction_id: &str) -> SupportReport {
        interaction_support_report(self, None, None, mechanic_id, interaction_id)
    }
}

impl ScriptCatalog {
    pub(crate) fn valid_interaction_modifier(&self, id: &str) -> bool {
        !self.ambiguous_modifiers.contains(id)
            && self.modifiers.get(id).is_some_and(|def| {
                def.invalid_keys.is_empty()
                    && (!def.values.is_empty() || !def.power_values.is_empty())
            })
    }

    fn support_catalog(&self, runtime: bool) -> SupportCatalog<'_> {
        SupportCatalog {
            runtime,
            content: self,
        }
    }

    // Retain declaration, payment, calibration and capability checks. Full
    // reports remain available to diagnostics independently of the execution path.
    pub(crate) fn runtime_mechanic_support(&self, mechanic_id: &str) -> SupportReport {
        mechanic_support_report(
            &self.government_rules,
            Some(&self.events),
            Some(self.support_catalog(true)),
            mechanic_id,
        )
    }

    pub(crate) fn runtime_power_support(&self, mechanic_id: &str, power_id: &str) -> SupportReport {
        power_support_report(
            &self.government_rules,
            Some(&self.events),
            Some(self.support_catalog(true)),
            mechanic_id,
            power_id,
        )
    }

    pub(crate) fn runtime_interaction_support(
        &self,
        mechanic_id: &str,
        interaction_id: &str,
    ) -> SupportReport {
        interaction_support_report(
            &self.government_rules,
            Some(&self.events),
            Some(self.support_catalog(true)),
            mechanic_id,
            interaction_id,
        )
    }
    /// 以完整脚本目录（含事件）纯读检查机制声明与资源。
    pub fn mechanic_support(&self, mechanic_id: &str) -> SupportReport {
        mechanic_support_report(
            &self.government_rules,
            Some(&self.events),
            Some(self.support_catalog(false)),
            mechanic_id,
        )
    }

    /// 以完整脚本目录（含事件）纯读检查单个资源。
    pub fn power_support(&self, mechanic_id: &str, power_id: &str) -> SupportReport {
        power_support_report(
            &self.government_rules,
            Some(&self.events),
            Some(self.support_catalog(false)),
            mechanic_id,
            power_id,
        )
    }

    /// 以完整脚本目录（含事件）纯读检查单个交互。
    pub fn interaction_support(&self, mechanic_id: &str, interaction_id: &str) -> SupportReport {
        interaction_support_report(
            &self.government_rules,
            Some(&self.events),
            Some(self.support_catalog(false)),
            mechanic_id,
            interaction_id,
        )
    }
}
