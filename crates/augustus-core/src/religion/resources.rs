// SPDX-License-Identifier: GPL-3.0-only

//! 信仰资源声明层：四类资源（虔诚、业力、和谐度、热忱）的声明、宗教组与特征、
//! 静态参数、静态收入、被动分量、热忱焦点与支持性分类，以及独立的守护者任期记录。

use crate::script::{EffectStmt, TriggerExpr, WeightSpec};
use crate::{GameDate, ModifierKey, ModifierValue, Money};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 脚本数值统一换算为百万分之一（1.0 = 1_000_000 micro）。
pub const FAITH_MICRO_PER_UNIT: i64 = 1_000_000;

/// 本期集中建模但尚未经原版实机校准的区间与默认值。
pub const PIETY_MIN_MICRO: i64 = -FAITH_MICRO_PER_UNIT;
pub const PIETY_MAX_MICRO: i64 = FAITH_MICRO_PER_UNIT;
pub const KARMA_MIN_MICRO: i64 = -100 * FAITH_MICRO_PER_UNIT;
pub const KARMA_MAX_MICRO: i64 = 100 * FAITH_MICRO_PER_UNIT;
pub const HARMONY_MIN_MICRO: i64 = 0;
pub const HARMONY_MAX_MICRO: i64 = 100 * FAITH_MICRO_PER_UNIT;
pub const FERVOR_MIN_MICRO: i64 = 0;
pub const FERVOR_DEFAULT_MICRO: i64 = 0;

/// 本期可执行的信仰资源类别；序列化固定为 snake_case 名字。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithResourceKind {
    Piety,
    Karma,
    Harmony,
    Fervor,
    ChurchPower,
}

impl FaithResourceKind {
    pub const ALL: [Self; 5] = [
        Self::Piety,
        Self::Karma,
        Self::Harmony,
        Self::Fervor,
        Self::ChurchPower,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Piety => "piety",
            Self::Karma => "karma",
            Self::Harmony => "harmony",
            Self::ChurchPower => "church_power",
            Self::Fervor => "fervor",
        }
    }

    /// 宗教声明中的资源开关键。
    pub const fn switch_key(self) -> &'static str {
        match self {
            Self::Piety => "uses_piety",
            Self::Karma => "uses_karma",
            Self::Harmony => "uses_harmony",
            Self::ChurchPower => "uses_church_power",
            // 原版 `00_religion.txt` 的 Reformed 声明键为 `fervor`，没有 `uses_` 前缀。
            Self::Fervor => "fervor",
        }
    }

    /// 静态修正块中对应的固定收入/年增键。
    pub const fn income_key(self) -> &'static str {
        match self {
            Self::Piety => "monthly_piety",
            Self::Karma => "monthly_karma",
            Self::Harmony => "yearly_harmony",
            Self::ChurchPower => "monthly_church_power",
            Self::Fervor => "monthly_fervor_increase",
        }
    }
}

/// 单个宗教资源开关的声明状态：缺省、显式 yes、显式 no 或非法。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithSwitchState {
    #[default]
    Missing,
    Yes,
    No,
    Invalid,
}

/// 教会力量风味；由 `uses_*_power` 开关识别，仅声明与报告，不推导可操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChurchFlavor {
    Protestant,
    Hussite,
    Anglican,
    Jewish,
}

impl ChurchFlavor {
    pub const fn switch_key(self) -> &'static str {
        match self {
            Self::Protestant => "uses_church_power",
            Self::Hussite => "uses_hussite_power",
            Self::Anglican => "uses_anglican_power",
            Self::Jewish => "uses_judaism_power",
        }
    }

    pub fn from_switch_key(key: &str) -> Option<Self> {
        match key {
            "uses_church_power" => Some(Self::Protestant),
            "uses_hussite_power" => Some(Self::Hussite),
            "uses_anglican_power" => Some(Self::Anglican),
            "uses_judaism_power" => Some(Self::Jewish),
            _ => None,
        }
    }
}

/// 宗教组级声明。缺省字段保持 `None`，与显式 `no` 区分。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithGroupDef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defender_of_faith: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmonized_modifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center_of_religion: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_form_personal_unions: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_will_propagate_through_trade: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags_with_emblem_percentage: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub religious_schools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crusade_name: Option<String>,
    /// 已识别的组级特殊能力名集合（来自实际出现的声明键）。
    #[serde(default)]
    pub special_abilities: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deferred_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invalid_keys: Vec<String>,
    /// 非宗教子对象的嵌套块路径（如无 icon 的补丁块），仅报告。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nested_blocks: Vec<String>,
}

impl FaithGroupDef {
    pub fn special_ability(&self, key: &str) -> bool {
        self.special_abilities.contains(key)
    }
}

/// 单个宗教的特征声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithFeatures {
    pub religion: String,
    pub group: String,
    /// 四资源开关各自保留缺省 / 显式 yes / 显式 no / 非法。
    pub switches: BTreeMap<FaithResourceKind, FaithSwitchState>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub duplicate_switches: BTreeSet<FaithResourceKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub church_flavor: Option<ChurchFlavor>,
    /// 已识别布尔特殊开关（键→显式 yes/no）；缺省不出现。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub special_switches: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal_deity: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_female_defenders: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aspects: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blessings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_conversion: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_center_conversion: Vec<String>,
    /// 只编译不执行的改教脚本块；`None` 表示未声明，`Some(vec![])` 表示显式空块。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_convert: Option<Vec<EffectStmt>>,
    /// 只编译不执行的改革中心触发；保留未声明与显式空块的区别。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub will_get_center: Option<TriggerExpr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmonized_modifier: Option<String>,
    /// 已知但本期不消费的键（含嵌套路径）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deferred_keys: Vec<String>,
    /// 真正未知的键及嵌套路径。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invalid_keys: Vec<String>,
    /// 资源面支持性（按宗教 ID 查询）。
    pub support: FaithSupport,
    /// 脚本链（`on_convert` / `will_get_center`）支持性；只编译不执行。
    pub script_support: FaithSupport,
}

impl Default for FaithFeatures {
    fn default() -> Self {
        Self {
            religion: String::new(),
            group: String::new(),
            switches: all_missing_switches(),
            duplicate_switches: BTreeSet::new(),
            church_flavor: None,
            special_switches: BTreeMap::new(),
            personal_deity: None,
            allow_female_defenders: None,
            aspects: Vec::new(),
            blessings: Vec::new(),
            allowed_conversion: Vec::new(),
            allowed_center_conversion: Vec::new(),
            on_convert: None,
            will_get_center: None,
            harmonized_modifier: None,
            deferred_keys: Vec::new(),
            unknown_keys: Vec::new(),
            invalid_keys: Vec::new(),
            support: FaithSupport::new(FaithSupportScope::Resource),
            script_support: FaithSupport::new(FaithSupportScope::ScriptChain),
        }
    }
}

fn all_missing_switches() -> BTreeMap<FaithResourceKind, FaithSwitchState> {
    FaithResourceKind::ALL
        .into_iter()
        .map(|kind| (kind, FaithSwitchState::Missing))
        .collect()
}

impl FaithFeatures {
    pub fn switch_state(&self, kind: FaithResourceKind) -> FaithSwitchState {
        self.switches
            .get(&kind)
            .copied()
            .unwrap_or(FaithSwitchState::Missing)
    }

    /// 显式声明 yes 的资源开关列表。
    pub fn declared_resources(&self) -> Vec<FaithResourceKind> {
        FaithResourceKind::ALL
            .into_iter()
            .filter(|kind| self.switch_state(*kind) == FaithSwitchState::Yes)
            .collect()
    }

    /// 唯一有效的本期资源；零个或多个 yes 时返回 `None`。
    pub fn active_resource(&self) -> Option<FaithResourceKind> {
        let mut declared = self.declared_resources();
        if declared.len() == 1 {
            declared.pop()
        } else {
            None
        }
    }

    /// 是否存在非法、重复或多资源同时为真。
    pub fn has_switch_conflict(&self) -> bool {
        !self.duplicate_switches.is_empty()
            || FaithResourceKind::ALL
                .into_iter()
                .any(|kind| self.switch_state(kind) == FaithSwitchState::Invalid)
            || self.declared_resources().len() > 1
    }
}

/// 数值参数的支持性查询键对应的定义来源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithParamRecord {
    pub section: String,
    pub key: String,
    pub path: String,
    pub value_micro: Option<i64>,
    pub state: FaithParamState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithParamState {
    Missing,
    Valid,
    Invalid,
}

/// 区间与默认值：未在 `defines.lua` 找到显式边界的项目使用集中模型并保持未校准。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithResourceBounds {
    pub min_micro: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_micro: Option<i64>,
    /// 仅当上下界与默认值全部来自显式声明时为真；集中模型保持未校准。
    pub calibrated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PietyParams {
    pub min_micro: i64,
    pub max_micro: i64,
    pub default_micro: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ruler_keep_ratio_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub good_war_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bad_war_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corruption_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manpower_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abs_threshold_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_cooldown_micro: Option<i64>,
}

impl Default for PietyParams {
    fn default() -> Self {
        Self {
            min_micro: PIETY_MIN_MICRO,
            max_micro: PIETY_MAX_MICRO,
            default_micro: 0,
            ruler_keep_ratio_micro: None,
            good_war_micro: None,
            bad_war_micro: None,
            corruption_micro: None,
            manpower_micro: None,
            cost_micro: None,
            abs_threshold_micro: None,
            action_cooldown_micro: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KarmaParams {
    pub min_micro: i64,
    pub max_micro: i64,
    pub default_micro: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_conversion_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offensive_war_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub honoring_cta_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_released_province_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_taken_province_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub too_high_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub too_low_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub just_right_high_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub just_right_low_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_on_ruler_death_micro: Option<i64>,
}

impl Default for KarmaParams {
    fn default() -> Self {
        Self {
            min_micro: KARMA_MIN_MICRO,
            max_micro: KARMA_MAX_MICRO,
            default_micro: 0,
            for_conversion_micro: None,
            offensive_war_micro: None,
            honoring_cta_micro: None,
            per_released_province_micro: None,
            per_taken_province_micro: None,
            too_high_micro: None,
            too_low_micro: None,
            just_right_high_micro: None,
            just_right_low_micro: None,
            restore_on_ruler_death_micro: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarmonyParams {
    pub min_micro: i64,
    pub max_micro: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yearly_increase_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss_per_dev_converted_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yearly_increase_when_harmonizing_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_harmonize_development_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yearly_harmonization_progress_micro: Option<i64>,
}

impl Default for HarmonyParams {
    fn default() -> Self {
        Self {
            min_micro: HARMONY_MIN_MICRO,
            max_micro: HARMONY_MAX_MICRO,
            default_micro: None,
            yearly_increase_micro: None,
            loss_per_dev_converted_micro: None,
            yearly_increase_when_harmonizing_micro: None,
            min_harmonize_development_micro: None,
            yearly_harmonization_progress_micro: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FervorParams {
    pub min_micro: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_micro: Option<i64>,
    pub default_micro: i64,
}

impl Default for FervorParams {
    fn default() -> Self {
        Self {
            min_micro: FERVOR_MIN_MICRO,
            max_micro: None,
            default_micro: FERVOR_DEFAULT_MICRO,
        }
    }
}

/// 按用途分组的静态数值参数；缺参保持 `None`，不填伪零。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithNumericParams {
    #[serde(default)]
    pub church_max: Option<i64>,
    #[serde(default)]
    pub piety: PietyParams,
    #[serde(default)]
    pub karma: KarmaParams,
    #[serde(default)]
    pub harmony: HarmonyParams,
    #[serde(default)]
    pub fervor: FervorParams,
    /// 每个声明参数的独立支持性，以定义键为 ID。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub support: BTreeMap<String, FaithSupport>,
}

impl FaithNumericParams {
    pub fn bounds(&self, kind: FaithResourceKind) -> FaithResourceBounds {
        match kind {
            FaithResourceKind::Piety => FaithResourceBounds {
                min_micro: self.piety.min_micro,
                max_micro: Some(self.piety.max_micro),
                default_micro: Some(self.piety.default_micro),
                calibrated: false,
            },
            FaithResourceKind::Karma => FaithResourceBounds {
                min_micro: self.karma.min_micro,
                max_micro: Some(self.karma.max_micro),
                default_micro: Some(self.karma.default_micro),
                calibrated: false,
            },
            FaithResourceKind::Harmony => FaithResourceBounds {
                min_micro: self.harmony.min_micro,
                max_micro: Some(self.harmony.max_micro),
                default_micro: self.harmony.default_micro,
                calibrated: false,
            },
            FaithResourceKind::ChurchPower => FaithResourceBounds {
                min_micro: 0,
                max_micro: self.church_max,
                default_micro: Some(0),
                calibrated: false,
            },
            FaithResourceKind::Fervor => FaithResourceBounds {
                min_micro: self.fervor.min_micro,
                max_micro: self.fervor.max_micro,
                default_micro: Some(self.fervor.default_micro),
                calibrated: false,
            },
        }
    }

    pub fn parameter_support(&self, key: &str) -> Option<&FaithSupport> {
        self.support.get(key)
    }
}

/// 静态修正块中可识别的收入条件来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithIncomeCondition {
    Base,
    PositiveStability,
    NegativeStability,
    Prestige,
    ReligiousUnity,
    Peace,
    Bankruptcy,
    DefenderOfFaith,
    Devotion,
}

impl FaithIncomeCondition {
    /// 对应权威状态尚未出现，收入只披露缺口而不计入。
    pub fn is_deferred(self) -> bool {
        matches!(self, Self::Devotion)
    }

    pub fn from_segment(segment: &str) -> Option<Self> {
        match segment {
            "base_values" => Some(Self::Base),
            "positive_stability" => Some(Self::PositiveStability),
            "negative_stability" => Some(Self::NegativeStability),
            "prestige" => Some(Self::Prestige),
            "religious_unity" => Some(Self::ReligiousUnity),
            "peace" => Some(Self::Peace),
            "bankruptcy" => Some(Self::Bankruptcy),
            "defender_of_faith" => Some(Self::DefenderOfFaith),
            "devotion" => Some(Self::Devotion),
            _ => None,
        }
    }
}

/// 一个静态修正块提供的固定收入：条件→四键定点值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithStaticIncome {
    pub segment: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<FaithIncomeCondition>,
    /// 仅保存该块实际声明的资源键，单位为 micro（1.0 = 1_000_000）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<FaithResourceKind, i64>,
    pub support: FaithSupport,
}

/// 一个静态修正被动段落的已类型化修正与缺口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithPassiveSegment {
    pub id: String,
    /// 出现显式空块与完全缺失分开记录。
    pub declared: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub income_keys: Vec<FaithResourceKind>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invalid_keys: Vec<String>,
    pub support: FaithSupport,
}

/// 热忱焦点声明；`effect` 是持续修正包而不是一次性脚本效果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FervorFocusDef {
    pub id: String,
    /// 精确单次费用（micro）；缺失或非法时为 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_micro: Option<i64>,
    pub cost_declared: bool,
    pub potential: TriggerExpr,
    pub potential_declared: bool,
    pub trigger: TriggerExpr,
    pub trigger_declared: bool,
    /// 显式空 trigger 合法；与解析失败（`Unsupported`）分开。
    pub trigger_empty: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect_modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub effect_declared: bool,
    pub effect_empty: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_effect_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invalid_effect_keys: Vec<String>,
    pub ai_will_do: WeightSpec,
    pub ai_will_do_declared: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_keys: Vec<String>,
    /// potential 静态求值为假时只进审计，不视为错误。
    pub potential_false: bool,
    pub support: FaithSupport,
    /// 阻断付费的缺口项。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocking: Vec<FaithSupportGap>,
}

impl FervorFocusDef {
    pub fn cost(&self) -> Option<i64> {
        self.cost_micro
    }

    /// 只有完整可执行且无阻断缺口时才可付费启用。
    pub fn is_action_supported(&self) -> bool {
        self.support.status == FaithSupportStatus::Supported && self.blocking.is_empty()
    }
}

/// 支持性状态；按资源、收入来源、被动分量、动作和脚本链分别汇总。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithSupportStatus {
    Supported,
    Partial,
    Blocked,
    Deferred,
}

impl FaithSupportStatus {
    /// 聚合多个分量的状态：阻断优先，其次部分、延后，最后完整支持。
    pub fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Blocked, _) | (_, Self::Blocked) => Self::Blocked,
            (Self::Partial, _) | (_, Self::Partial) => Self::Partial,
            (Self::Deferred, _) | (_, Self::Deferred) => Self::Deferred,
            _ => Self::Supported,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithSupportScope {
    Resource,
    IncomeSource,
    PassiveComponent,
    Action,
    ScriptChain,
}

/// 支持性缺口码；不得借政府机制的 `mechanic.*` / `government.*` 前缀冒充宗教错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithSupportGapCode {
    InvalidStructure,
    InvalidValue,
    InvalidSwitch,
    InvalidCost,
    NegativeCost,
    MissingCost,
    DuplicateKey,
    UnsupportedCombination,
    CrossGroupDuplicate,
    DuplicateDeclaration,
    MissingParameter,
    InvalidParameter,
    UnknownKey,
    InvalidTrigger,
    UnsupportedTrigger,
    InvalidEffect,
    UnsupportedEffect,
    UnsupportedModifier,
    EmptyEffect,
    PrivateForeignCondition,
    UnknownModifier,
    AmbiguousModifier,
    UnknownEvent,
    UnknownReference,
    MissingStaticSegment,
    DeferredSource,
    DeferredThreshold,
    DeferredExecution,
    DeferredCatalog,
    DeferredDisplay,
    DeferredAi,
    CatalogIncomplete,
}

/// 一条有序的支持性缺口：code、对象 ID、路径与可选键。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FaithSupportGap {
    pub code: FaithSupportGapCode,
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// 按范围分类的支持性结果；缺口按 (code, id, path, key) 稳定排序。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithSupport {
    pub scope: FaithSupportScope,
    pub status: FaithSupportStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<FaithSupportGap>,
}

impl FaithSupport {
    pub fn new(scope: FaithSupportScope) -> Self {
        Self {
            scope,
            status: FaithSupportStatus::Supported,
            gaps: Vec::new(),
        }
    }

    pub fn with_gap(mut self, gap: FaithSupportGap) -> Self {
        self.push_gap(gap);
        self
    }

    pub fn push_gap(&mut self, gap: FaithSupportGap) {
        self.gaps.push(gap);
    }

    pub fn add(
        &mut self,
        status: FaithSupportStatus,
        code: FaithSupportGapCode,
        id: impl Into<String>,
        path: impl Into<String>,
        key: Option<&str>,
    ) {
        self.status = self.status.combine(status);
        self.gaps.push(FaithSupportGap {
            code,
            id: id.into(),
            path: path.into(),
            key: key.map(str::to_owned),
        });
    }

    /// 归并状态、排序去重缺口；不改变语义状态。
    pub fn finalize(&mut self) {
        self.gaps.sort();
        self.gaps.dedup();
    }

    pub fn is_supported(&self) -> bool {
        self.status == FaithSupportStatus::Supported
    }

    pub fn has_code(&self, code: FaithSupportGapCode) -> bool {
        self.gaps.iter().any(|gap| gap.code == code)
    }

    pub fn first_gap_code(&self) -> Option<FaithSupportGapCode> {
        self.gaps.first().map(|gap| gap.code)
    }
}

impl Default for FaithSupport {
    fn default() -> Self {
        Self::new(FaithSupportScope::Resource)
    }
}

/// 同教独立有地国家数的左闭右开区间。最后一档无上界。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefenderOfFaithTier {
    pub id: String,
    pub level: u8,
    pub range_from: u32,
    pub range_to: Option<u32>,
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    pub same_faith_modifiers: Vec<(ModifierKey, ModifierValue)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefenderOfFaithRules {
    pub cost: Money,
    pub protection_months: u32,
    pub tiers: [DefenderOfFaithTier; 5],
}

impl DefenderOfFaithRules {
    pub fn tier(&self, countries: usize) -> Option<&DefenderOfFaithTier> {
        self.tiers.iter().find(|tier| {
            tier.level != 0
                && countries >= tier.range_from as usize
                && tier.range_to.is_none_or(|end| countries < end as usize)
        })
    }
}

/// 已结束的任期保留失去日。来源由教派、世代和当下档位派生，无需保存修正副本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefenderOfFaithTerm {
    pub religion: String,
    pub holder: String,
    pub generation: u64,
    pub acquired_on: GameDate,
    pub protected_until: GameDate,
    pub lost_on: Option<GameDate>,
}

/// 存档与显式开局历史共用的按教派、世代排序的任期表。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefenderOfFaithState {
    pub terms: Vec<DefenderOfFaithTerm>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DefenderOfFaithError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("missing or invalid defender rules")]
    MissingRules,
    #[error("unknown state religion")]
    UnknownReligion,
    #[error("religion does not allow a defender")]
    NotAllowed,
    #[error("country has no land")]
    Landless,
    #[error("subject cannot claim the title")]
    Subject,
    #[error("insufficient treasury")]
    InsufficientFunds,
    #[error("country already holds the title")]
    AlreadyHolder,
    #[error("the current term is protected")]
    Protected,
    #[error("prestige must exceed the current holder's")]
    InsufficientPrestige,
    #[error("invalid term date")]
    InvalidDate,
    #[error("game.defender_of_faith.terms[{0}]: {1}")]
    InvalidTerm(usize, &'static str),
}

/// Trade conversion weights keep exact factors until the final draw.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropagateReligionRules {
    pub base_conversion_speed: Money,
    pub factor: Money,
    pub modifiers: Vec<PropagationWeight>,
    pub on_convert: Vec<PropagationBranch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropagationWeight {
    pub factor: Money,
    pub condition: TriggerExpr,
    pub owner_religion: Option<bool>,
    pub missionary: Option<bool>,
}

/// Extra predicates are scoped to THIS province and FROM country respectively.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropagationBranch {
    pub limit: TriggerExpr,
    pub company_region: Option<String>,
    pub defender: Option<bool>,
    pub actions: Vec<PropagationAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PropagationAction {
    Script(EffectStmt),
    FromNavyTradition(i64),
}

impl PropagateReligionRules {
    pub fn add_weight(
        &mut self,
        factor: Money,
        condition: TriggerExpr,
        owner_religion: Option<bool>,
        missionary: Option<bool>,
    ) {
        self.modifiers.push(PropagationWeight {
            factor,
            condition,
            owner_religion,
            missionary,
        });
    }

    pub fn add_branch(
        &mut self,
        limit: TriggerExpr,
        company_region: Option<String>,
        defender: Option<bool>,
    ) -> &mut PropagationBranch {
        self.on_convert.push(PropagationBranch {
            limit,
            company_region,
            defender,
            actions: vec![],
        });
        self.on_convert.last_mut().unwrap()
    }

    pub fn script_effects(&self) -> impl Iterator<Item = &EffectStmt> {
        self.on_convert
            .iter()
            .flat_map(|branch| branch.actions.iter())
            .filter_map(|action| match action {
                PropagationAction::Script(effect) => Some(effect),
                _ => None,
            })
    }
}

impl PropagationBranch {
    pub fn add_effects(&mut self, effects: Vec<EffectStmt>) {
        self.actions
            .extend(effects.into_iter().map(PropagationAction::Script));
    }

    pub fn add_navy_tradition(&mut self, micro: i64) {
        self.actions
            .push(PropagationAction::FromNavyTradition(micro));
    }
}

/// 归一化后的全部信仰资源声明。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithResourceRules {
    #[serde(default)]
    pub church: ChurchRules,
    #[serde(default)]
    pub centers: BTreeMap<String, CenterRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub propagate_religion: Option<PropagateReligionRules>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defender_of_faith: Option<DefenderOfFaithRules>,
    #[serde(default)]
    pub groups: BTreeMap<String, FaithGroupDef>,
    #[serde(default)]
    pub features: BTreeMap<String, FaithFeatures>,
    #[serde(default)]
    pub foci: BTreeMap<String, FervorFocusDef>,
    #[serde(default)]
    pub params: FaithNumericParams,
    #[serde(default)]
    pub static_income: BTreeMap<String, FaithStaticIncome>,
    #[serde(default)]
    pub passive: BTreeMap<String, FaithPassiveSegment>,
}

impl FaithResourceRules {
    pub fn group(&self, id: &str) -> Option<&FaithGroupDef> {
        self.groups.get(id)
    }

    pub fn feature(&self, religion: &str) -> Option<&FaithFeatures> {
        self.features.get(religion)
    }

    pub fn focus(&self, id: &str) -> Option<&FervorFocusDef> {
        self.foci.get(id)
    }

    pub fn active_resource(&self, religion: &str) -> Option<FaithResourceKind> {
        self.features.get(religion)?.active_resource()
    }

    pub fn resource_support(&self, religion: &str) -> Option<&FaithSupport> {
        Some(&self.features.get(religion)?.support)
    }

    pub fn action_support(&self, focus: &str) -> Option<&FaithSupport> {
        Some(&self.foci.get(focus)?.support)
    }

    pub fn focus_action_supported(&self, focus: &str) -> bool {
        self.foci
            .get(focus)
            .is_some_and(FervorFocusDef::is_action_supported)
    }

    pub fn income_support(&self, segment: &str) -> Option<&FaithSupport> {
        Some(&self.static_income.get(segment)?.support)
    }

    pub fn income_by_condition(
        &self,
        condition: FaithIncomeCondition,
    ) -> Option<&FaithStaticIncome> {
        self.static_income
            .values()
            .find(|income| income.condition == Some(condition))
    }

    pub fn passive_support(&self, segment: &str) -> Option<&FaithSupport> {
        Some(&self.passive.get(segment)?.support)
    }

    pub fn script_support(&self, religion: &str) -> Option<&FaithSupport> {
        Some(&self.features.get(religion)?.script_support)
    }

    pub fn param_support(&self, key: &str) -> Option<&FaithSupport> {
        self.params.support.get(key)
    }

    pub fn bounds(&self, kind: FaithResourceKind) -> FaithResourceBounds {
        self.params.bounds(kind)
    }
}

/// 声明来源种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithDeclarationKind {
    Group,
    Religion,
    Focus,
    StaticSegment,
    TradeConversion,
    TradeConversionHook,
}

/// 一处声明的来源定位：层、相对路径、对象 ID 与子路径。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FaithSourceRecord {
    pub kind: FaithDeclarationKind,
    pub layer: String,
    pub path: String,
    pub object_id: String,
    pub subpath: String,
    pub ordinal: usize,
}

/// 重复声明替换：报告覆盖前后的来源与被清理的旧内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithOverrideRecord {
    pub kind: FaithDeclarationKind,
    pub id: String,
    pub previous: FaithSourceRecord,
    pub replacement: FaithSourceRecord,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cleared: Vec<String>,
}

/// 声明引用的目标与解析结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithReferenceRecord {
    pub source_id: String,
    pub source_kind: FaithDeclarationKind,
    pub target: String,
    pub target_kind: String,
    pub path: String,
    pub resolved: bool,
}

/// 阻断范围：对象 ID、范围、状态与首个缺口码。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithBlockedScope {
    pub id: String,
    pub scope: FaithSupportScope,
    pub status: FaithSupportStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<FaithSupportGapCode>,
    pub path: String,
}

/// 候选目录的单项结构审计。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithDeferredEntry {
    pub id: String,
    pub file: String,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scalars: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nested_fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// 候补目录的结构与引用汇总；不进入运行态与内容指纹。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithDeferredCatalog {
    pub title: String,
    pub directory: String,
    #[serde(default)]
    pub files: Vec<String>,
    pub entry_count: usize,
    #[serde(default)]
    pub entries: Vec<FaithDeferredEntry>,
    #[serde(default)]
    pub pending_fields: BTreeSet<String>,
    #[serde(default)]
    pub references: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_references: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<FaithSupportGap>,
}

/// 声明装配计数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithAssemblyCounts {
    pub group_declarations: usize,
    pub groups: usize,
    pub religion_declarations: usize,
    pub religions: usize,
    pub focus_declarations: usize,
    pub foci: usize,
    pub static_segment_declarations: usize,
    pub static_segments: usize,
    pub income_sources: usize,
    pub deferred_catalogs: usize,
    pub deferred_entries: usize,
    pub references: usize,
}

/// 装配报告：来源、覆盖、引用、计数、缺口与阻断范围；不进入存档、网络或指纹。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithAssemblyReport {
    #[serde(default)]
    pub counts: FaithAssemblyCounts,
    #[serde(default)]
    pub sources: Vec<FaithSourceRecord>,
    #[serde(default)]
    pub overrides: Vec<FaithOverrideRecord>,
    #[serde(default)]
    pub references: Vec<FaithReferenceRecord>,
    #[serde(default)]
    pub gaps: Vec<FaithSupportGap>,
    #[serde(default)]
    pub gap_codes: BTreeSet<FaithSupportGapCode>,
    #[serde(default)]
    pub blocked: Vec<FaithBlockedScope>,
    #[serde(default)]
    pub params: Vec<FaithParamRecord>,
    #[serde(default)]
    pub deferred: Vec<FaithDeferredCatalog>,
    #[serde(default)]
    pub display_gaps: Vec<FaithSupportGap>,
    #[serde(default)]
    pub ai_gaps: Vec<FaithSupportGap>,
    /// 精简装配或缺少脚本目录时标记未完成脚本链接。
    #[serde(default)]
    pub catalog_incomplete: bool,
}

impl FaithAssemblyReport {
    /// 汇总所有支持性与审计缺口码、阻断范围和稳定排序后的缺口列表。
    pub fn finalize(&mut self, rules: &FaithResourceRules) {
        let mut gaps = Vec::new();
        let mut blocked = Vec::new();
        let mut collect = |support: &FaithSupport, id: &str, path_base: &str| {
            for gap in &support.gaps {
                gaps.push(gap.clone());
            }
            if support.status != FaithSupportStatus::Supported {
                let path = support
                    .gaps
                    .first()
                    .map(|gap| gap.path.clone())
                    .unwrap_or_else(|| path_base.to_owned());
                blocked.push(FaithBlockedScope {
                    id: id.to_owned(),
                    scope: support.scope,
                    status: support.status,
                    code: support.first_gap_code(),
                    path,
                });
            }
        };
        for (id, feature) in &rules.features {
            collect(&feature.support, id, &format!("religions/{id}"));
            collect(&feature.script_support, id, &format!("religions/{id}"));
        }
        for (id, focus) in &rules.foci {
            collect(&focus.support, id, &format!("fervor/{id}"));
        }
        for (id, income) in &rules.static_income {
            collect(&income.support, id, &format!("static_modifiers/{id}"));
        }
        for (id, passive) in &rules.passive {
            collect(&passive.support, id, &format!("static_modifiers/{id}"));
        }
        for (id, support) in &rules.params.support {
            collect(support, id, "defines.lua");
        }
        gaps.extend(self.display_gaps.iter().cloned());
        gaps.extend(self.ai_gaps.iter().cloned());
        for catalog in &self.deferred {
            gaps.extend(catalog.gaps.iter().cloned());
        }
        gaps.append(&mut self.gaps);
        gaps.sort();
        gaps.dedup();
        self.gaps = gaps;
        self.gap_codes = self.gaps.iter().map(|gap| gap.code).collect();
        blocked.sort_by(|a, b| {
            (&a.scope, &a.id, &a.status, a.code, &a.path)
                .cmp(&(&b.scope, &b.id, &b.status, b.code, &b.path))
        });
        blocked.dedup_by(|a, b| {
            a.id == b.id && a.scope == b.scope && a.status == b.status && a.path == b.path
        });
        self.blocked = blocked;
        self.references.sort_by(|a, b| {
            (
                &a.source_kind,
                &a.source_id,
                &a.target_kind,
                &a.target,
                &a.path,
            )
                .cmp(&(
                    &b.source_kind,
                    &b.source_id,
                    &b.target_kind,
                    &b.target,
                    &b.path,
                ))
        });
        self.references.dedup_by(|a, b| {
            a.source_kind == b.source_kind
                && a.source_id == b.source_id
                && a.target_kind == b.target_kind
                && a.target == b.target
                && a.path == b.path
        });
        self.counts.references = self.references.len();
        self.sources.sort();
        self.sources.dedup();
    }
}

/// 将同一宗教组从不同层声明的显式标量合并：后声明的显式值优先。
pub fn merge_group_scalars(target: &mut FaithGroupDef, patch: &FaithGroupDef) {
    if patch.defender_of_faith.is_some() {
        target.defender_of_faith = patch.defender_of_faith;
    }
    if patch.harmonized_modifier.is_some() {
        target.harmonized_modifier = patch.harmonized_modifier.clone();
    }
    if patch.center_of_religion.is_some() {
        target.center_of_religion = patch.center_of_religion;
    }
    if patch.can_form_personal_unions.is_some() {
        target.can_form_personal_unions = patch.can_form_personal_unions;
    }
    if patch.ai_will_propagate_through_trade.is_some() {
        target.ai_will_propagate_through_trade = patch.ai_will_propagate_through_trade;
    }
    if patch.flags_with_emblem_percentage.is_some() {
        target.flags_with_emblem_percentage = patch.flags_with_emblem_percentage;
    }
    if patch.crusade_name.is_some() {
        target.crusade_name = patch.crusade_name.clone();
    }
    if !patch.religious_schools.is_empty() {
        target.religious_schools = patch.religious_schools.clone();
    }
    target
        .special_abilities
        .extend(patch.special_abilities.iter().cloned());
    for key in &patch.deferred_keys {
        if !target.deferred_keys.contains(key) {
            target.deferred_keys.push(key.clone());
        }
    }
    for key in &patch.unknown_keys {
        if !target.unknown_keys.contains(key) {
            target.unknown_keys.push(key.clone());
        }
    }
    for key in &patch.invalid_keys {
        if !target.invalid_keys.contains(key) {
            target.invalid_keys.push(key.clone());
        }
    }
    for key in &patch.nested_blocks {
        if !target.nested_blocks.contains(key) {
            target.nested_blocks.push(key.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defender_of_faith_tier_ignores_unconfigured_slots() {
        let mut rules = DefenderOfFaithRules::default();
        assert_eq!([0, 1, 50].map(|count| rules.tier(count)), [None; 3]);

        rules.tiers[4] = DefenderOfFaithTier {
            level: 5,
            range_from: 50,
            ..Default::default()
        };
        assert_eq!(rules.tier(49), None);
        assert_eq!(rules.tier(50).map(|tier| tier.level), Some(5));
    }

    #[test]
    fn resource_kind_and_switch_serialize_with_stable_snake_case_names() {
        for (kind, name, switch) in [
            (FaithResourceKind::Piety, "piety", "uses_piety"),
            (FaithResourceKind::Karma, "karma", "uses_karma"),
            (FaithResourceKind::Harmony, "harmony", "uses_harmony"),
            (FaithResourceKind::Fervor, "fervor", "fervor"),
            (
                FaithResourceKind::ChurchPower,
                "church_power",
                "uses_church_power",
            ),
        ] {
            let value = serde_json::to_value(kind).unwrap();
            assert_eq!(value, serde_json::Value::String(name.to_owned()));
            assert_eq!(kind.as_str(), name);
            assert_eq!(kind.switch_key(), switch);
        }
        let switch = serde_json::to_value(FaithSwitchState::No).unwrap();
        assert_eq!(switch, serde_json::Value::String("no".into()));
        let status = serde_json::to_value(FaithSupportStatus::Deferred).unwrap();
        assert_eq!(status, serde_json::Value::String("deferred".into()));
    }

    #[test]
    fn support_status_aggregation_keeps_blocking_ahead_of_partial_and_deferred() {
        use FaithSupportStatus::*;
        assert_eq!(Supported.combine(Deferred), Deferred);
        assert_eq!(Deferred.combine(Partial), Partial);
        assert_eq!(Partial.combine(Blocked), Blocked);
        assert_eq!(Blocked.combine(Supported), Blocked);
        let mut support = FaithSupport::new(FaithSupportScope::Action);
        support.add(
            Partial,
            FaithSupportGapCode::UnsupportedEffect,
            "b",
            "p",
            Some("b"),
        );
        support.add(
            Partial,
            FaithSupportGapCode::UnsupportedEffect,
            "a",
            "p",
            Some("a"),
        );
        support.finalize();
        assert_eq!(support.gaps[0].id, "a");
        assert_eq!(support.gaps[1].id, "b");
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChurchRules {
    pub slots: usize,
    pub removal_micro: i64,
    pub rate_micro: i64,
    pub aspects: BTreeMap<String, ChurchAspect>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChurchAspect {
    pub cost_micro: i64,
    pub requires_unlock: bool,
    pub modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub buff: String,
    pub days: u32,
    pub ai: crate::script::WeightSpec,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CenterRule {
    pub distance: u64,
    pub speed_micro: i64,
    pub base: i64,
    pub weights: Vec<(i64, CenterCondition)>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CenterCondition {
    Empty,
    Missionary,
    Province(u32),
    Modifier(String),
    Religion(String),
    OutsideGroup(String),
    OtherContinent,
    Cardinals(u32),
    OwnerReligion(String),
    Culture,
    EarlyCulture(u64, String, usize),
    Edict(String),
    PapalEmpire,
}
