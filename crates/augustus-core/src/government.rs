// SPDX-License-Identifier: GPL-3.0-only

//! 政府与改革声明层：只描述内容加载得到的定义、覆盖顺序和装配报告，
//! 不保存任何国家运行时状态。

use crate::script::{EffectStmt, GovernmentEffectRef, TriggerExpr, WeightSpec};
use crate::{ModifierKey, ModifierValue};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub mod mechanics;
pub use mechanics::{
    DEFAULT_MODIFIER_END_MILLI, GeneratedPowerModifierKey, GovernmentMechanicDef,
    MechanicInteraction, MechanicPower, POWER_MICRO_PER_POINT, POWER_MILLI_PER_POINT,
    PowerModifier, PowerModifierKind, PowerModifierValue, PowerModifierValueKind, SupportCategory,
    SupportGap, SupportGapCode, SupportReport,
};

/// 改革直接字段的三态：缺省、显式 yes 或显式 no。
pub type DeclaredFlag = Option<bool>;

macro_rules! reform_flags {
    ($($name:ident),* $(,)?) => {
        /// 改革直接声明与条件载荷共用的行为标志；未出现的字段保持 `None`。
        #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub struct ReformFlags {
            $(
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $name: DeclaredFlag,
            )*
        }

        impl ReformFlags {
            /// 按声明键名写入一个已解析的布尔标志；未知键返回 `false`。
            pub fn set_declared(&mut self, key: &str, value: bool) -> bool {
                match key {
                    $(
                        stringify!($name) => {
                            self.$name = Some(value);
                            true
                        }
                    )*
                    _ => false,
                }
            }

            /// 查询声明键名对应的三态值；未知键返回 `None`。
            pub fn declared(&self, key: &str) -> Option<DeclaredFlag> {
                match key {
                    $(stringify!($name) => Some(self.$name),)*
                    _ => None,
                }
            }

            /// 用后层已声明的值覆盖本层；后层缺省不抹掉前层。
            pub fn apply(&mut self, overrides: &Self) {
                $(
                    if let Some(value) = overrides.$name {
                        self.$name = Some(value);
                    }
                )*
            }

            pub fn is_empty(&self) -> bool {
                true $(&& self.$name.is_none())*
            }
        }
    };
}

reform_flags!(
    admirals_become_rulers,
    allow_banners,
    allow_carolean,
    allow_cawa,
    allow_draft_transport_ships,
    allow_force_tributary,
    allow_migration,
    allow_vassal_alliance,
    allow_vassal_war,
    basic_reform,
    block_cultural_union,
    boost_income,
    can_change_primary_culture,
    can_customise_heir,
    can_form_trade_league,
    can_inherit_personal_unions,
    can_remove_idea_group,
    can_use_trade_post,
    claim_states,
    dictatorship,
    election_on_death,
    force_admiral_leader,
    force_conversion_gives_global_holy_war_released_modifier,
    force_general_leader,
    foreign_slave_rulers,
    free_city,
    free_concentrate_development,
    generals_become_rulers,
    has_cultural_union,
    has_devotion,
    has_harem,
    has_janissaries,
    has_meritocracy,
    has_parliament,
    has_pashas,
    has_term_election,
    heir,
    heirs_can_be_generals,
    is_elective,
    is_eligible_for_hre_emperor,
    is_trading_city,
    legacy_government,
    maintain_dynasty,
    mercs_do_not_cost_army_professionalism,
    monarchy,
    monastic,
    native_mechanic,
    nomad,
    papacy,
    queen,
    raze_province,
    religion,
    republic,
    republican_name,
    revolutionary,
    revolutionary_client_state,
    royal_marriage,
    rulers_can_be_generals,
    tribal,
    uses_revolutionary_zeal,
);

/// 改革的许可字段；普通手选与设计器分别消费，不把设计器条件混入局内门。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReformPermits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_normal_conversion: DeclaredFlag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_convert: DeclaredFlag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_for_new_country: DeclaredFlag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_for_nation_designer: DeclaredFlag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nation_designer_cost: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nation_designer_trigger: Option<TriggerExpr>,
}

/// 条件载荷的静态门分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionalGate {
    /// 门只依赖已启用内容的 DLC 闭包，值是在当前 DLC 集合上的结果。
    Dlc(bool),
    /// 门需要运行时国家快照，不能在装配时静默视为真或假。
    Runtime,
    /// 门含不支持或非法的条件。
    Unknown,
}

impl ConditionalGate {
    pub fn is_satisfied(self) -> bool {
        matches!(self, Self::Dlc(true))
    }

    pub fn is_dynamic(self) -> bool {
        !matches!(self, Self::Dlc(_))
    }
}

/// 一个 `conditional = { allow = ... ... }` 载荷。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReformConditional {
    pub allow: TriggerExpr,
    pub gate: ConditionalGate,
    #[serde(default, skip_serializing_if = "ReformFlags::is_empty")]
    pub flags: ReformFlags,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_attributes: Vec<(String, bool)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub government_abilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub power_values: Vec<PowerModifierValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_modifiers: Vec<String>,
    #[serde(default)]
    pub states_general_mechanic: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub factions: Vec<String>,
    #[serde(default)]
    pub declares_factions: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trade_city_reform: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
}

/// 单一改革声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReformDef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub flags: ReformFlags,
    #[serde(default)]
    pub permits: ReformPermits,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_level_when_selected: DeclaredFlag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_rank: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_equivalent: Option<String>,
    #[serde(default = "always_true")]
    pub potential: TriggerExpr,
    #[serde(default = "always_true")]
    pub trigger: TriggerExpr,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditionals: Vec<ReformConditional>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect: Vec<EffectStmt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_effect: Vec<EffectStmt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_removed_effect: Vec<EffectStmt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub power_values: Vec<PowerModifierValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_modifiers: Vec<String>,
    #[serde(default)]
    pub ai: WeightSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_attributes: Vec<(String, bool)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub government_abilities: Vec<String>,
    #[serde(default)]
    pub states_general_mechanic: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub factions: Vec<String>,
    #[serde(default)]
    pub declares_factions: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub factions_frame: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disallowed_trade_goods: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trade_city_reform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement_on_independence_war: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub different_religion_acceptance: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub different_religion_group_acceptance: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_territory_to_estates_milli: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_autonomy: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
}

fn always_true() -> TriggerExpr {
    TriggerExpr::Always(true)
}

impl ReformDef {
    pub fn is_basic_reform(&self) -> bool {
        self.flags.basic_reform == Some(true)
    }

    pub fn is_legacy_government(&self) -> bool {
        self.flags.legacy_government == Some(true)
    }

    /// 本项直接属性按声明顺序应用后，再应用 DLC 闭包已满足的条件载荷。
    /// 运行时门与未知门不在此静态结果中应用，须由消费方检查 `gate` 并阻止。
    pub fn effective_custom_attributes(&self) -> BTreeMap<String, bool> {
        let mut result = BTreeMap::new();
        for (key, value) in &self.custom_attributes {
            result.insert(key.clone(), *value);
        }
        for conditional in &self.conditionals {
            if conditional.gate.is_satisfied() {
                for (key, value) in &conditional.custom_attributes {
                    result.insert(key.clone(), *value);
                }
            }
        }
        result
    }

    /// 本项直接标志按声明顺序应用后，再应用 DLC 闭包已满足的条件载荷。
    /// 运行时门与未知门不在此静态结果中应用，须由消费方检查 `gate` 并阻止。
    pub fn effective_flags(&self) -> ReformFlags {
        let mut result = self.flags.clone();
        for conditional in &self.conditionals {
            if conditional.gate.is_satisfied() {
                result.apply(&conditional.flags);
            }
        }
        result
    }

    /// 直接与静态满足的条件载荷中的机制引用。
    pub fn effective_government_abilities(&self) -> BTreeSet<String> {
        let mut result: BTreeSet<String> = self.government_abilities.iter().cloned().collect();
        for conditional in &self.conditionals {
            if conditional.gate.is_satisfied() {
                result.extend(conditional.government_abilities.iter().cloned());
            }
        }
        result
    }

    pub fn effective_states_general_mechanic(&self) -> bool {
        self.states_general_mechanic
            || self.conditionals.iter().any(|conditional| {
                conditional.gate.is_satisfied() && conditional.states_general_mechanic
            })
    }

    /// 含运行时门或未知门，后续消费方不能把其载荷当作已确定。
    pub fn has_dynamic_or_unknown_conditionals(&self) -> bool {
        self.conditionals
            .iter()
            .any(|conditional| conditional.gate.is_dynamic())
    }

    /// 入退钩子是否全部为空；基础项带任何钩子都属于未约定行为。
    pub fn hooks_are_empty(&self) -> bool {
        self.effect.is_empty()
            && self.removed_effect.is_empty()
            && self.post_removed_effect.is_empty()
    }

    pub fn hook_effects(&self, kind: ReformHookKind) -> &[EffectStmt] {
        match kind {
            ReformHookKind::Effect => &self.effect,
            ReformHookKind::RemovedEffect => &self.removed_effect,
            ReformHookKind::PostRemovedEffect => &self.post_removed_effect,
        }
    }
}

/// 改革钩子种类；编译期安全阻断按此记录位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReformHookKind {
    Effect,
    RemovedEffect,
    PostRemovedEffect,
}

/// 钩子中未支持的语句键与所在钩子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct UnsupportedHookWrite {
    pub hook: ReformHookKind,
    pub key: String,
}

/// 一个改革三段钩子的可执行性记录；编译期写入，运行时可回退重算。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReformHookSupport {
    pub effect_supported: bool,
    pub removed_effect_supported: bool,
    pub post_removed_effect_supported: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported: Vec<UnsupportedHookWrite>,
}

/// 政体内的一层改革槽位。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReformTier {
    pub name: String,
    pub reforms: Vec<String>,
}

/// 政体声明：基础项、有序层、互斥组与旧制引用。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentDef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basic_reform: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<ReformTier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclusive_groups: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_reforms: Vec<String>,
    /// 唯一可定位改革到层下标的索引；歧义 ID 不进入此表。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reform_tiers: BTreeMap<String, usize>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ambiguous_reforms: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_rgb: Option<[u8; 3]>,
}

impl GovernmentDef {
    pub fn tier_of_reform(&self, reform_id: &str) -> Option<usize> {
        self.reform_tiers.get(reform_id).copied()
    }

    pub fn is_ambiguous(&self, reform_id: &str) -> bool {
        self.ambiguous_reforms.contains(reform_id)
    }
}

/// 历史旧政体 ID 到现代政体与旧制改革项的映射。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PreDharmaMapping {
    pub government: String,
    pub legacy_government: String,
}

/// 等级修正定义；rank 3 只应用完整 rank 3 块，不叠加 rank 2。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentRankDef {
    pub rank: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<(ModifierKey, ModifierValue)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub power_values: Vec<PowerModifierValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_modifiers: Vec<String>,
}

/// 由 NCountry 按目标等级编译出的升级门槛与奖励。威望单位为千分点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentRankUpgrade {
    pub min_development: u64,
    pub min_prestige_milli: i32,
    pub prestige_gain_milli: i32,
}

/// 本国升级报价；提交时核对整份报价，禁止重复提交跨级升级。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentRankQuote {
    pub country: String,
    pub date: crate::GameDate,
    pub current_rank: u8,
    pub next_rank: u8,
    pub development: u64,
    pub prestige_milli: i32,
    pub min_development: u64,
    pub min_prestige_milli: i32,
    pub prestige_gain_milli: i32,
    pub subject_type: Option<String>,
    pub reason: Option<crate::GovernmentReformBlock>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentRules {
    #[serde(default)]
    pub governments: BTreeMap<String, GovernmentDef>,
    #[serde(default)]
    pub reforms: BTreeMap<String, ReformDef>,
    #[serde(default)]
    pub ranks: BTreeMap<u8, GovernmentRankDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rank: Option<u8>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rank_upgrades: BTreeMap<u8, GovernmentRankUpgrade>,
    #[serde(default)]
    pub pre_dharma_mapping: BTreeMap<String, PreDharmaMapping>,
    /// 内容中承担默认层的改革 ID（通常为 `defaults_reform`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reform: Option<String>,
    /// 政府机制声明及其 `available` 资格门。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mechanics: BTreeMap<String, GovernmentMechanicDef>,
    /// 编译期记录的改革入退钩子支持情况与未支持项。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hook_support: BTreeMap<String, ReformHookSupport>,
}

impl GovernmentRules {
    pub fn government(&self, id: &str) -> Option<&GovernmentDef> {
        self.governments.get(id)
    }

    pub fn reform(&self, id: &str) -> Option<&ReformDef> {
        self.reforms.get(id)
    }

    pub fn rank(&self, rank: u8) -> Option<&GovernmentRankDef> {
        self.ranks.get(&rank)
    }

    pub fn rank_modifiers(&self, rank: u8) -> &[(ModifierKey, ModifierValue)] {
        self.ranks
            .get(&rank)
            .map_or(&[], |def| def.modifiers.as_slice())
    }

    pub fn pre_dharma(&self, legacy_id: &str) -> Option<&PreDharmaMapping> {
        self.pre_dharma_mapping.get(legacy_id)
    }

    pub fn mechanic(&self, id: &str) -> Option<&GovernmentMechanicDef> {
        self.mechanics.get(id)
    }

    /// 返回效果树中按出现顺序去重后的全部未支持写入、未知条件与无效政府引用说明。
    ///
    /// 扫描覆盖嵌套条件、循环限制与随机权重条件；任一同伴缺口都会阻断整项。
    pub fn effect_support_issues(&self, effects: &[EffectStmt]) -> Vec<String> {
        let mut issues = Vec::new();
        for effect in effects {
            let mut writes = Vec::new();
            effect.unsupported_writes(&mut writes);
            for key in writes {
                if !issues.contains(&key) {
                    issues.push(key);
                }
            }
            let mut refs = Vec::new();
            effect.government_effect_refs(&mut refs);
            for reference in refs {
                let issue = match reference {
                    GovernmentEffectRef::AddReform(id)
                    | GovernmentEffectRef::RemoveReform(id)
                    | GovernmentEffectRef::UnlockReform(id) => {
                        if self.reform(&id).is_none() {
                            Some(format!("unknown_reform:{id}"))
                        } else {
                            None
                        }
                    }
                    GovernmentEffectRef::ChangeGovernment(kind) => {
                        if kind == "native_sponsor_scope" {
                            Some("native_sponsor_scope".into())
                        } else if self.government(&kind).is_none() {
                            Some(format!("unknown_government:{kind}"))
                        } else {
                            None
                        }
                    }
                    GovernmentEffectRef::GovernmentPower {
                        mechanic_id,
                        power_id,
                    } => {
                        if let Some(mechanic) = self.mechanic(&mechanic_id) {
                            if mechanic.is_ambiguous_power(&power_id) {
                                Some(format!("ambiguous_power:{mechanic_id}:{power_id}"))
                            } else if mechanic.power(&power_id).is_none() {
                                Some(format!("unknown_power:{mechanic_id}:{power_id}"))
                            } else {
                                None
                            }
                        } else {
                            Some(format!("unknown_mechanic:{mechanic_id}"))
                        }
                    }
                };
                if let Some(issue) = issue
                    && !issues.contains(&issue)
                {
                    issues.push(issue);
                }
            }
        }
        issues
    }

    /// 返回效果树中首个未支持写入或无效政府引用的说明；全部可执行时返回 None。
    pub fn effect_support_issue(&self, effects: &[EffectStmt]) -> Option<String> {
        self.effect_support_issues(effects).into_iter().next()
    }

    pub fn effects_supported(&self, effects: &[EffectStmt]) -> bool {
        self.effect_support_issue(effects).is_none()
    }

    /// 效果树是否包含会改变政体、改革或政府机制状态的写入；此类事务后须重查政策门。
    pub fn effects_require_policy_gate_recheck(&self, effects: &[EffectStmt]) -> bool {
        effects.iter().any(|effect| {
            let mut refs = Vec::new();
            effect.government_effect_refs(&mut refs);
            !refs.is_empty()
        })
    }

    /// Only unconditional writes are declaration blockers. The runner checks
    /// scoped bodies when entering them, including removal and replacement hooks.
    pub(crate) fn direct_effects_supported(&self, effects: &[EffectStmt]) -> bool {
        effects.iter().all(|effect| {
            effect.has_scoped_body() || self.effects_supported(std::slice::from_ref(effect))
        })
    }

    pub(crate) fn removal_supported(&self, reform: &ReformDef) -> bool {
        self.direct_effects_supported(&reform.removed_effect)
            && self.direct_effects_supported(&reform.post_removed_effect)
    }

    /// 动态分析一个改革的入退钩子；声明校验后与编译期记录等价。
    pub fn analyze_reform_hooks(&self, reform: &ReformDef) -> ReformHookSupport {
        let mut unsupported = Vec::new();
        let mut check = |kind: ReformHookKind| {
            let effects = reform.hook_effects(kind);
            if let Some(key) = self.effect_support_issue(effects) {
                unsupported.push(UnsupportedHookWrite { hook: kind, key });
                false
            } else {
                true
            }
        };
        let effect_supported = check(ReformHookKind::Effect);
        let removed_effect_supported = check(ReformHookKind::RemovedEffect);
        let post_removed_effect_supported = check(ReformHookKind::PostRemovedEffect);
        ReformHookSupport {
            effect_supported,
            removed_effect_supported,
            post_removed_effect_supported,
            unsupported,
        }
    }

    pub fn reform_hook_support(&self, id: &str) -> Option<ReformHookSupport> {
        if let Some(recorded) = self.hook_support.get(id) {
            return Some(recorded.clone());
        }
        self.reform(id)
            .map(|reform| self.analyze_reform_hooks(reform))
    }

    /// 基础项只提供常驻能力；带任何入退钩子都按未支持处理。
    pub fn base_reform_hooks_supported(&self, id: &str) -> bool {
        self.reform(id).is_some_and(ReformDef::hooks_are_empty)
    }

    /// 所有已声明改革（含未选中项及条件载荷）出现过的属性名。
    pub fn known_custom_attributes(&self) -> BTreeSet<String> {
        let mut known = BTreeSet::new();
        for reform in self.reforms.values() {
            known.extend(reform.custom_attributes.iter().map(|(key, _)| key.clone()));
            for conditional in &reform.conditionals {
                known.extend(
                    conditional
                        .custom_attributes
                        .iter()
                        .map(|(key, _)| key.clone()),
                );
            }
        }
        known
    }

    /// 按“默认层 → 基础项 → 槽序（传入顺序）”解析有效标志。
    pub fn resolve_flags(&self, base_reform: Option<&str>, selected: &[&str]) -> ReformFlags {
        let mut result = ReformFlags::default();
        for reform in self.reform_layers(base_reform, selected) {
            result.apply(&reform.effective_flags());
        }
        result
    }

    /// 按同一层级顺序解析属性；显式 no 覆盖先前 yes。
    pub fn resolve_custom_attributes(
        &self,
        base_reform: Option<&str>,
        selected: &[&str],
    ) -> BTreeMap<String, bool> {
        let mut result = BTreeMap::new();
        for reform in self.reform_layers(base_reform, selected) {
            result.extend(reform.effective_custom_attributes());
        }
        result
    }

    /// 按同一层级顺序收集已生效的机制引用。
    pub fn resolve_government_abilities(
        &self,
        base_reform: Option<&str>,
        selected: &[&str],
    ) -> BTreeSet<String> {
        let mut result = BTreeSet::new();
        for reform in self.reform_layers(base_reform, selected) {
            result.extend(reform.effective_government_abilities());
        }
        result
    }

    pub fn resolve_states_general_mechanic(
        &self,
        base_reform: Option<&str>,
        selected: &[&str],
    ) -> bool {
        self.reform_layers(base_reform, selected)
            .any(ReformDef::effective_states_general_mechanic)
    }

    fn reform_layers<'a>(
        &'a self,
        base_reform: Option<&str>,
        selected: &[&str],
    ) -> impl Iterator<Item = &'a ReformDef> {
        let defaults = self
            .default_reform
            .as_deref()
            .and_then(|id| self.reforms.get(id));
        let base = base_reform.and_then(|id| self.reforms.get(id));
        defaults
            .into_iter()
            .chain(base)
            .chain(selected.iter().filter_map(|id| self.reforms.get(*id)))
    }
}

/// 一次改革的最后来源定位；序号按全部声明文件顺序从 1 递增。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentDeclarationSource {
    pub path: PathBuf,
    pub ordinal: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DuplicateReformDeclaration {
    pub id: String,
    pub previous: GovernmentDeclarationSource,
    pub replacement: GovernmentDeclarationSource,
}

/// 政体/改革声明装配中的缺失、引用或歧义问题。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GovernmentAssemblyIssue {
    MissingReformLevels {
        government: String,
    },
    MissingBaseReform {
        government: String,
    },
    MissingBaseReformReference {
        government: String,
        reform_id: String,
    },
    EmptyReformTier {
        government: String,
        tier: String,
    },
    MissingReformReference {
        government: String,
        tier: String,
        reform_id: String,
    },
    AmbiguousReformTier {
        government: String,
        reform_id: String,
        tiers: Vec<usize>,
    },
    MissingLegacyReformReference {
        government: String,
        reform_id: String,
    },
    MissingExclusiveReformReference {
        government: String,
        reform_id: String,
    },
    MissingLegacyEquivalentReference {
        reform_id: String,
        target: String,
    },
    InvalidPreDharmaMapping {
        legacy_id: String,
    },
    MissingPreDharmaGovernment {
        legacy_id: String,
        government: String,
    },
    MissingPreDharmaLegacyReference {
        legacy_id: String,
        reform_id: String,
    },
    InvalidRank {
        rank: String,
    },
    /// 基础改革只提供常驻能力；带入退钩子属于未约定行为，禁止自动执行。
    BaseReformHasHooks {
        government: String,
        reform_id: String,
    },
    /// 机制根对象或直接字段结构非法。
    InvalidMechanic {
        mechanic: String,
        reason: MechanicIssueReason,
    },
    /// 机制内资源定义非法。
    InvalidMechanicPower {
        mechanic: String,
        power: String,
        reason: MechanicIssueReason,
    },
    /// 机制内资源修正窗口非法。
    InvalidMechanicPowerModifier {
        mechanic: String,
        power: String,
        modifier: PowerModifierKind,
        reason: MechanicIssueReason,
    },
    /// 机制内交互定义非法。
    InvalidMechanicInteraction {
        mechanic: String,
        interaction: String,
        reason: MechanicIssueReason,
    },
    /// 同一机制内资源 ID 重名，引用有歧义。
    DuplicateMechanicPower {
        mechanic: String,
        power: String,
    },
    /// 同一机制内交互 ID 重名，引用有歧义。
    DuplicateMechanicInteraction {
        mechanic: String,
        interaction: String,
    },
    /// 多个最终机制声明同名资源，生成修正键无法唯一对应。
    AmbiguousMechanicPowerKey {
        power: String,
        mechanics: Vec<String>,
    },
    /// 交互的 `cost_type` 在本机制内找不到对应资源。
    MissingMechanicPowerReference {
        mechanic: String,
        interaction: String,
        power: String,
    },
    /// 交互只有 `cost` 而缺少 `cost_type`。
    MissingMechanicCostType {
        mechanic: String,
        interaction: String,
    },
    /// 改革直授或条件载荷引用了最终机制表中不存在的机制。
    MissingMechanicReference {
        reform_id: String,
        conditional: Option<usize>,
        mechanic: String,
    },
}

/// 机制声明解析失败或语义校验失败的原因码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MechanicIssueReason {
    NotObject,
    NonEqualOperator,
    DuplicateField,
    MissingMax,
    InvalidNumber,
    InvalidBoolean,
    InvalidString,
    InvalidShape,
    InvalidList,
    UnknownMonarchPower,
    InvalidPowerRange,
    DefaultOutOfRange,
    ConflictingDevelopmentGrowth,
    UnpairedDevelopmentScaleCap,
    InvalidModifierRange,
    ZeroDenominator,
    InvalidPowerModifier,
    NegativeCost,
    CostWithoutType,
    InvalidCooldown,
    NegativeCooldown,
    InvalidAvailable,
    DuplicateDeclaration,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DuplicateMechanicDeclaration {
    pub id: String,
    pub previous: GovernmentDeclarationSource,
    pub replacement: GovernmentDeclarationSource,
}

/// 改革直授或条件载荷中的一次机制引用，含最终来源与是否在最终机制表中解析成功。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MechanicReference {
    pub mechanic_id: String,
    pub reform_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditional: Option<usize>,
    pub source: GovernmentDeclarationSource,
    pub defined: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GovernmentAssemblyReport {
    /// 全部改革根块声明的数量，含重复 ID。
    #[serde(default)]
    pub declarations: usize,
    /// 每个生效 ID 的最后来源。
    #[serde(default)]
    pub reform_sources: BTreeMap<String, GovernmentDeclarationSource>,
    #[serde(default)]
    pub duplicate_declarations: Vec<DuplicateReformDeclaration>,
    /// 全部政府机制根块声明的数量，含重复 ID。
    #[serde(default)]
    pub mechanic_declarations: usize,
    /// 每个生效机制 ID 的最后来源。
    #[serde(default)]
    pub mechanic_sources: BTreeMap<String, GovernmentDeclarationSource>,
    #[serde(default)]
    pub duplicate_mechanic_declarations: Vec<DuplicateMechanicDeclaration>,
    /// 最终覆盖后遍历改革直接与全部条件载荷得到的机制引用。
    #[serde(default)]
    pub mechanic_references: Vec<MechanicReference>,
    /// 每个机制 ID 被政府能力引用的次数（含丢失定义）。
    #[serde(default)]
    pub mechanic_reference_counts: BTreeMap<String, usize>,
    #[serde(default)]
    pub issues: Vec<GovernmentAssemblyIssue>,
}

/// 在给定 DLC 集合上分类条件门；只有完整 DLC 闭包才静态求值。
pub fn classify_conditional_gate(allow: &TriggerExpr, dlcs: &BTreeSet<String>) -> ConditionalGate {
    if let Some(value) = dlc_closure_value(allow, dlcs) {
        return ConditionalGate::Dlc(value);
    }
    if trigger_has_unsupported(allow) {
        ConditionalGate::Unknown
    } else {
        ConditionalGate::Runtime
    }
}

fn dlc_closure_value(expression: &TriggerExpr, dlcs: &BTreeSet<String>) -> Option<bool> {
    use TriggerExpr::*;
    match expression {
        HasDlc(id) => Some(dlcs.contains(id)),
        Always(value) => Some(*value),
        Not(inner) => dlc_closure_value(inner, dlcs).map(|value| !value),
        ScriptDescription(_, inner) | HiddenTrigger(inner) => dlc_closure_value(inner, dlcs),
        And(terms) => {
            let mut value = Some(true);
            for term in terms {
                value = Some(value? && dlc_closure_value(term, dlcs)?);
            }
            value
        }
        Or(terms) => {
            let mut value = Some(false);
            for term in terms {
                value = Some(value? || dlc_closure_value(term, dlcs)?);
            }
            value
        }
        _ => None,
    }
}

fn trigger_has_unsupported(expression: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    match expression {
        Unsupported => true,
        And(terms) | Or(terms) => terms.iter().any(trigger_has_unsupported),
        AnyElector(body)
        | AllStateProvince(body)
        | AllSubjectCountry(body)
        | AnyOwnedProvince(body)
        | AllOwnedProvince(body)
        | AnyCountry(body)
        | AllCountry(body)
        | AnyNeighborCountry(body)
        | AllNeighborCountry(body)
        | AnyNeighborProvince(body)
        | AnySubjectCountry(body)
        | AnyFriendlyCoastBorderProvince(body)
        | Not(body)
        | ScriptDescription(_, body)
        | HiddenTrigger(body)
        | Scope(_, body)
        | GeoScope { body, .. }
        | CountOwned { body, .. }
        | NumOfOwnedProvincesWith { body, .. }
        | InstitutionOrigin(_, body) => trigger_has_unsupported(body),
        TriggerIf { limit, body } => {
            trigger_has_unsupported(limit) || trigger_has_unsupported(body)
        }
        _ => false,
    }
}
