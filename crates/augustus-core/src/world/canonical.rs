// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    FaithFeatures, FaithGroupDef, FaithPassiveSegment, FaithResourceRules, FaithStaticIncome,
    FaithSupport, FaithSupportGapCode, FervorFocusDef, Idea, IdeaEffect, ModifierKey,
    PolicyConsumer, PolicyModifier, PolicyModifierState, PolicyRules, PolicySupport,
    PolicySupportGapCode, PolicySupportStatus,
    government::{
        ConditionalGate, DeclaredFlag, GovernmentDef, GovernmentMechanicDef, GovernmentRankDef,
        GovernmentRules, MechanicInteraction, MechanicPower, PowerModifier, PowerModifierKind,
        PowerModifierValue, PreDharmaMapping, ReformConditional, ReformDef, ReformFlags,
        ReformPermits, ReformTier, SupportCategory, SupportGapCode, SupportReport,
    },
    lockstep::{FrameError, StateFingerprint},
    script::{EffectStmt, ScriptCatalog, TriggerExpr, WeightSpec},
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

use super::World;

// Modifier accumulation is independent of declaration order. Only the resolved
// key and amount matter here, not the spelling used for UI localization.
fn idea_effects(effects: &[IdeaEffect]) -> Vec<(ModifierKey, crate::ModifierValue)> {
    let mut effective: Vec<_> = effects
        .iter()
        .map(|effect| (effect.key, effect.value))
        .collect();
    effective.sort_unstable();
    effective
}

fn ordered_ideas(ideas: &[Idea]) -> impl serde::Serialize + '_ {
    ideas
        .iter()
        .map(|idea| (&idea.id, idea_effects(&idea.effects)))
        .collect::<Vec<_>>()
}

#[derive(Serialize)]
struct ConditionalSemantics<'a> {
    allow: &'a TriggerExpr,
    gate: ConditionalGate,
    flags: &'a ReformFlags,
    custom_attributes: &'a [(String, bool)],
    government_abilities: &'a [String],
    modifiers: &'a [(ModifierKey, crate::ModifierValue)],
    #[serde(skip_serializing_if = "Option::is_none")]
    power_values: Option<&'a [PowerModifierValue]>,
    states_general_mechanic: bool,
    declares_factions: bool,
    factions: &'a [String],
    duration: Option<u32>,
    trade_city_reform: Option<&'a str>,
}

fn conditional_semantics(conditional: &ReformConditional) -> ConditionalSemantics<'_> {
    ConditionalSemantics {
        allow: &conditional.allow,
        gate: conditional.gate,
        flags: &conditional.flags,
        custom_attributes: &conditional.custom_attributes,
        government_abilities: &conditional.government_abilities,
        modifiers: &conditional.modifiers,
        power_values: semantic_power_values(&conditional.power_values),
        states_general_mechanic: conditional.states_general_mechanic,
        declares_factions: conditional.declares_factions,
        factions: &conditional.factions,
        duration: conditional.duration,
        trade_city_reform: conditional.trade_city_reform.as_deref(),
    }
}

#[derive(Serialize)]
struct ReformSemantics<'a> {
    id: &'a str,
    flags: &'a ReformFlags,
    permits: &'a ReformPermits,
    lock_level_when_selected: DeclaredFlag,
    fixed_rank: Option<u8>,
    legacy_equivalent: Option<&'a str>,
    potential: &'a TriggerExpr,
    trigger: &'a TriggerExpr,
    conditionals: Vec<ConditionalSemantics<'a>>,
    effect: &'a [EffectStmt],
    removed_effect: &'a [EffectStmt],
    post_removed_effect: &'a [EffectStmt],
    modifiers: &'a [(ModifierKey, crate::ModifierValue)],
    #[serde(skip_serializing_if = "Option::is_none")]
    power_values: Option<&'a [PowerModifierValue]>,
    ai: &'a WeightSpec,
    custom_attributes: &'a [(String, bool)],
    government_abilities: &'a [String],
    states_general_mechanic: bool,
    declares_factions: bool,
    factions: &'a [String],
    factions_frame: Option<u32>,
    disallowed_trade_goods: &'a [String],
    duration: Option<u32>,
    trade_city_reform: Option<&'a str>,
    replacement_on_independence_war: Option<&'a str>,
    different_religion_acceptance: Option<i32>,
    different_religion_group_acceptance: Option<i32>,
    start_territory_to_estates_milli: Option<i64>,
    min_autonomy: Option<i32>,
}

fn reform_semantics(reform: &ReformDef) -> ReformSemantics<'_> {
    ReformSemantics {
        id: &reform.id,
        flags: &reform.flags,
        permits: &reform.permits,
        lock_level_when_selected: reform.lock_level_when_selected,
        fixed_rank: reform.fixed_rank,
        legacy_equivalent: reform.legacy_equivalent.as_deref(),
        potential: &reform.potential,
        trigger: &reform.trigger,
        conditionals: reform
            .conditionals
            .iter()
            .map(conditional_semantics)
            .collect(),
        effect: &reform.effect,
        removed_effect: &reform.removed_effect,
        post_removed_effect: &reform.post_removed_effect,
        modifiers: &reform.modifiers,
        power_values: semantic_power_values(&reform.power_values),
        ai: &reform.ai,
        custom_attributes: &reform.custom_attributes,
        government_abilities: &reform.government_abilities,
        states_general_mechanic: reform.states_general_mechanic,
        declares_factions: reform.declares_factions,
        factions: &reform.factions,
        factions_frame: reform.factions_frame,
        disallowed_trade_goods: &reform.disallowed_trade_goods,
        duration: reform.duration,
        trade_city_reform: reform.trade_city_reform.as_deref(),
        replacement_on_independence_war: reform.replacement_on_independence_war.as_deref(),
        different_religion_acceptance: reform.different_religion_acceptance,
        different_religion_group_acceptance: reform.different_religion_group_acceptance,
        start_territory_to_estates_milli: reform.start_territory_to_estates_milli,
        min_autonomy: reform.min_autonomy,
    }
}

#[derive(Serialize)]
struct GovernmentSemantics<'a> {
    id: &'a str,
    basic_reform: Option<&'a str>,
    tiers: &'a [ReformTier],
    exclusive_groups: Vec<Vec<&'a str>>,
    legacy_reforms: BTreeSet<&'a str>,
    reform_tiers: &'a BTreeMap<String, usize>,
    ambiguous_reforms: &'a BTreeSet<String>,
}

fn government_semantics(government: &GovernmentDef) -> GovernmentSemantics<'_> {
    let mut exclusive_groups: Vec<Vec<&str>> = government
        .exclusive_groups
        .iter()
        .map(|group| {
            let mut members: Vec<&str> = group.iter().map(String::as_str).collect();
            members.sort_unstable();
            members.dedup();
            members
        })
        .collect();
    exclusive_groups.sort();
    exclusive_groups.dedup();
    GovernmentSemantics {
        id: &government.id,
        basic_reform: government.basic_reform.as_deref(),
        tiers: &government.tiers,
        exclusive_groups,
        legacy_reforms: government
            .legacy_reforms
            .iter()
            .map(String::as_str)
            .collect(),
        reform_tiers: &government.reform_tiers,
        ambiguous_reforms: &government.ambiguous_reforms,
    }
}

#[derive(Serialize)]
struct RankSemantics<'a> {
    rank: u8,
    modifiers: &'a [(ModifierKey, crate::ModifierValue)],
    #[serde(skip_serializing_if = "Option::is_none")]
    power_values: Option<&'a [PowerModifierValue]>,
}

fn rank_semantics(rank: &GovernmentRankDef) -> RankSemantics<'_> {
    RankSemantics {
        rank: rank.rank,
        modifiers: &rank.modifiers,
        power_values: semantic_power_values(&rank.power_values),
    }
}

fn semantic_power_values(values: &[PowerModifierValue]) -> Option<&[PowerModifierValue]> {
    (!values.is_empty()).then_some(values)
}

#[derive(Serialize)]
struct SupportSemantics {
    supported: bool,
    first_block: Option<SupportGapCode>,
    gaps: Vec<(SupportGapCode, SupportCategory)>,
}

fn support_semantics(report: &SupportReport) -> SupportSemantics {
    SupportSemantics {
        supported: report.supported,
        first_block: report.first_block,
        gaps: report
            .gaps
            .iter()
            .filter(|gap| gap.category.is_blocking())
            .map(|gap| (gap.code, gap.category))
            .collect(),
    }
}

#[derive(Serialize)]
struct PowerModifierSemantics<'a> {
    kind: PowerModifierKind,
    start_value: Option<i64>,
    end_value: Option<i64>,
    extend_beyond_value: DeclaredFlag,
    trigger: &'a TriggerExpr,
    values: &'a [(ModifierKey, crate::ModifierValue)],
    power_values: &'a [PowerModifierValue],
}

fn power_modifier_semantics(modifier: &PowerModifier) -> PowerModifierSemantics<'_> {
    PowerModifierSemantics {
        kind: modifier.kind,
        start_value: modifier.start_value,
        end_value: modifier.end_value,
        extend_beyond_value: modifier.extend_beyond_value,
        trigger: &modifier.trigger,
        values: &modifier.values,
        power_values: &modifier.power_values,
    }
}

#[derive(Serialize)]
struct MechanicPowerSemantics<'a> {
    id: &'a str,
    min: Option<i64>,
    max: i64,
    default: Option<i64>,
    base_monthly_growth: Option<i64>,
    monarch_power: Option<crate::MonarchPowerKind>,
    development_scaled_monthly_growth: Option<i64>,
    development_scaled_capped_monthly_growth: Option<i64>,
    development_scale_cap: Option<i64>,
    reset_on_new_ruler: DeclaredFlag,
    increases_with_global: DeclaredFlag,
    is_good: DeclaredFlag,
    modifiers: Vec<PowerModifierSemantics<'a>>,
    on_max_reached: &'a [EffectStmt],
    on_min_reached: &'a [EffectStmt],
    support: SupportSemantics,
}

fn mechanic_power_semantics<'a>(
    power: &'a MechanicPower,
    support: &SupportReport,
) -> MechanicPowerSemantics<'a> {
    MechanicPowerSemantics {
        id: &power.id,
        min: power.min,
        max: power.max,
        default: power.default,
        base_monthly_growth: power.base_monthly_growth,
        monarch_power: power.monarch_power,
        development_scaled_monthly_growth: power.development_scaled_monthly_growth,
        development_scaled_capped_monthly_growth: power.development_scaled_capped_monthly_growth,
        development_scale_cap: power.development_scale_cap,
        reset_on_new_ruler: power.reset_on_new_ruler,
        increases_with_global: power.increases_with_global,
        is_good: power.is_good,
        modifiers: power
            .modifiers
            .iter()
            .map(power_modifier_semantics)
            .collect(),
        on_max_reached: &power.on_max_reached,
        on_min_reached: &power.on_min_reached,
        support: support_semantics(support),
    }
}

#[derive(Serialize)]
struct MechanicInteractionSemantics<'a> {
    id: &'a str,
    cost_type: Option<&'a str>,
    cost: Option<i64>,
    cooldown_years: Option<u32>,
    cooldown_token: Option<&'a str>,
    trigger: &'a TriggerExpr,
    effect: &'a [EffectStmt],
    support: SupportSemantics,
}

fn mechanic_interaction_semantics<'a>(
    interaction: &'a MechanicInteraction,
    support: &SupportReport,
) -> MechanicInteractionSemantics<'a> {
    MechanicInteractionSemantics {
        id: &interaction.id,
        cost_type: interaction.cost_type.as_deref(),
        cost: interaction.cost,
        cooldown_years: interaction.cooldown_years,
        cooldown_token: interaction.cooldown_token.as_deref(),
        trigger: &interaction.trigger,
        effect: &interaction.effect,
        support: support_semantics(support),
    }
}

#[derive(Serialize)]
struct MechanicSemantics<'a> {
    id: &'a str,
    declared_available: bool,
    available: &'a TriggerExpr,
    powers: Vec<MechanicPowerSemantics<'a>>,
    interactions: Vec<MechanicInteractionSemantics<'a>>,
    support: SupportSemantics,
}

fn mechanic_semantics<'a>(
    mechanic: &'a GovernmentMechanicDef,
    catalog: &ScriptCatalog,
) -> MechanicSemantics<'a> {
    MechanicSemantics {
        id: &mechanic.id,
        declared_available: mechanic.declared_available,
        available: &mechanic.available,
        powers: mechanic
            .powers
            .iter()
            .map(|power| {
                let support = catalog.power_support(&mechanic.id, &power.id);
                mechanic_power_semantics(power, &support)
            })
            .collect(),
        interactions: mechanic
            .interactions
            .iter()
            .map(|interaction| {
                let support = catalog.interaction_support(&mechanic.id, &interaction.id);
                mechanic_interaction_semantics(interaction, &support)
            })
            .collect(),
        support: support_semantics(&catalog.mechanic_support(&mechanic.id)),
    }
}

#[derive(Serialize)]
struct GovernmentRulesSemantics<'a> {
    governments: BTreeMap<&'a str, GovernmentSemantics<'a>>,
    reforms: BTreeMap<&'a str, ReformSemantics<'a>>,
    ranks: BTreeMap<u8, RankSemantics<'a>>,
    pre_dharma_mapping: &'a BTreeMap<String, PreDharmaMapping>,
    default_reform: Option<&'a str>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    mechanics: BTreeMap<&'a str, MechanicSemantics<'a>>,
}

fn government_rules_semantics<'a>(
    rules: &'a GovernmentRules,
    catalog: &ScriptCatalog,
) -> GovernmentRulesSemantics<'a> {
    GovernmentRulesSemantics {
        governments: rules
            .governments
            .iter()
            .map(|(id, government)| (id.as_str(), government_semantics(government)))
            .collect(),
        reforms: rules
            .reforms
            .iter()
            .map(|(id, reform)| (id.as_str(), reform_semantics(reform)))
            .collect(),
        ranks: rules
            .ranks
            .iter()
            .map(|(&rank, definition)| (rank, rank_semantics(definition)))
            .collect(),
        pre_dharma_mapping: &rules.pre_dharma_mapping,
        default_reform: rules.default_reform.as_deref(),
        mechanics: rules
            .mechanics
            .iter()
            .map(|(id, mechanic)| (id.as_str(), mechanic_semantics(mechanic, catalog)))
            .collect(),
    }
}

/// 路径、来源层、诊断文本与仅报告候选目录不进入信仰规则语义投影。
#[derive(Serialize)]
struct FaithSupportSemantics {
    scope: crate::FaithSupportScope,
    status: crate::FaithSupportStatus,
    gaps: Vec<(FaithSupportGapCode, String, Option<String>)>,
}

fn faith_support_semantics(support: &FaithSupport) -> FaithSupportSemantics {
    FaithSupportSemantics {
        scope: support.scope,
        status: support.status,
        gaps: support
            .gaps
            .iter()
            .map(|gap| (gap.code, gap.id.clone(), gap.key.clone()))
            .collect(),
    }
}

#[derive(Serialize)]
struct FaithGroupSemantics<'a> {
    id: &'a str,
    defender_of_faith: Option<bool>,
    harmonized_modifier: Option<&'a str>,
    center_of_religion: Option<u32>,
    can_form_personal_unions: Option<bool>,
    ai_will_propagate_through_trade: Option<bool>,
    flags_with_emblem_percentage: Option<u32>,
    religious_schools: &'a [String],
    crusade_name: Option<&'a str>,
    special_abilities: &'a BTreeSet<String>,
}

fn faith_group_semantics(group: &FaithGroupDef) -> FaithGroupSemantics<'_> {
    FaithGroupSemantics {
        id: &group.id,
        defender_of_faith: group.defender_of_faith,
        harmonized_modifier: group.harmonized_modifier.as_deref(),
        center_of_religion: group.center_of_religion,
        can_form_personal_unions: group.can_form_personal_unions,
        ai_will_propagate_through_trade: group.ai_will_propagate_through_trade,
        flags_with_emblem_percentage: group.flags_with_emblem_percentage,
        religious_schools: &group.religious_schools,
        crusade_name: group.crusade_name.as_deref(),
        special_abilities: &group.special_abilities,
    }
}

#[derive(Serialize)]
struct FaithFeaturesSemantics<'a> {
    religion: &'a str,
    group: &'a str,
    switches: &'a BTreeMap<crate::FaithResourceKind, crate::FaithSwitchState>,
    duplicate_switches: &'a BTreeSet<crate::FaithResourceKind>,
    church_flavor: Option<crate::ChurchFlavor>,
    special_switches: &'a BTreeMap<String, bool>,
    personal_deity: Option<bool>,
    allow_female_defenders: Option<bool>,
    aspects: &'a [String],
    blessings: &'a [String],
    allowed_conversion: &'a [String],
    allowed_center_conversion: &'a [String],
    on_convert: Option<&'a [EffectStmt]>,
    will_get_center: Option<&'a TriggerExpr>,
    harmonized_modifier: Option<&'a str>,
    support: FaithSupportSemantics,
    script_support: FaithSupportSemantics,
}

fn faith_features_semantics(features: &FaithFeatures) -> FaithFeaturesSemantics<'_> {
    FaithFeaturesSemantics {
        religion: &features.religion,
        group: &features.group,
        switches: &features.switches,
        duplicate_switches: &features.duplicate_switches,
        church_flavor: features.church_flavor,
        special_switches: &features.special_switches,
        personal_deity: features.personal_deity,
        allow_female_defenders: features.allow_female_defenders,
        aspects: &features.aspects,
        blessings: &features.blessings,
        allowed_conversion: &features.allowed_conversion,
        allowed_center_conversion: &features.allowed_center_conversion,
        on_convert: features.on_convert.as_deref(),
        will_get_center: features.will_get_center.as_ref(),
        harmonized_modifier: features.harmonized_modifier.as_deref(),
        support: faith_support_semantics(&features.support),
        script_support: faith_support_semantics(&features.script_support),
    }
}

#[derive(Serialize)]
struct FervorFocusSemantics<'a> {
    id: &'a str,
    cost_micro: Option<i64>,
    cost_declared: bool,
    potential: &'a TriggerExpr,
    potential_declared: bool,
    trigger: &'a TriggerExpr,
    trigger_declared: bool,
    trigger_empty: bool,
    effect_modifiers: &'a [(ModifierKey, crate::ModifierValue)],
    effect_declared: bool,
    effect_empty: bool,
    unsupported_effect_keys: &'a [String],
    invalid_effect_keys: &'a [String],
    potential_false: bool,
    support: FaithSupportSemantics,
    blocking: Vec<(FaithSupportGapCode, String, Option<String>)>,
}

fn fervor_focus_semantics(focus: &FervorFocusDef) -> FervorFocusSemantics<'_> {
    FervorFocusSemantics {
        id: &focus.id,
        cost_micro: focus.cost_micro,
        cost_declared: focus.cost_declared,
        potential: &focus.potential,
        potential_declared: focus.potential_declared,
        trigger: &focus.trigger,
        trigger_declared: focus.trigger_declared,
        trigger_empty: focus.trigger_empty,
        effect_modifiers: &focus.effect_modifiers,
        effect_declared: focus.effect_declared,
        effect_empty: focus.effect_empty,
        unsupported_effect_keys: &focus.unsupported_effect_keys,
        invalid_effect_keys: &focus.invalid_effect_keys,
        potential_false: focus.potential_false,
        support: faith_support_semantics(&focus.support),
        blocking: focus
            .blocking
            .iter()
            .map(|gap| (gap.code, gap.id.clone(), gap.key.clone()))
            .collect(),
    }
}

#[derive(Serialize)]
struct FaithParamSupportSemantics {
    status: crate::FaithSupportStatus,
    gaps: Vec<(FaithSupportGapCode, String, Option<String>)>,
}

#[derive(Serialize)]
struct FaithNumericParamsSemantics<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    yearly_doom_micro: Option<i64>,
    piety: &'a crate::PietyParams,
    karma: &'a crate::KarmaParams,
    harmony: &'a crate::HarmonyParams,
    fervor: &'a crate::FervorParams,
    support: BTreeMap<&'a str, FaithParamSupportSemantics>,
}

fn faith_params_semantics(params: &crate::FaithNumericParams) -> FaithNumericParamsSemantics<'_> {
    FaithNumericParamsSemantics {
        yearly_doom_micro: params.yearly_doom_micro,
        piety: &params.piety,
        karma: &params.karma,
        harmony: &params.harmony,
        fervor: &params.fervor,
        support: params
            .support
            .iter()
            .map(|(key, support)| {
                (
                    key.as_str(),
                    FaithParamSupportSemantics {
                        status: support.status,
                        gaps: support
                            .gaps
                            .iter()
                            .map(|gap| (gap.code, gap.id.clone(), gap.key.clone()))
                            .collect(),
                    },
                )
            })
            .collect(),
    }
}

#[derive(Serialize)]
struct FaithStaticIncomeSemantics<'a> {
    segment: &'a str,
    condition: Option<crate::FaithIncomeCondition>,
    values: &'a BTreeMap<crate::FaithResourceKind, i64>,
    support: FaithSupportSemantics,
}

fn faith_static_income_semantics(income: &FaithStaticIncome) -> FaithStaticIncomeSemantics<'_> {
    FaithStaticIncomeSemantics {
        segment: &income.segment,
        condition: income.condition,
        values: &income.values,
        support: faith_support_semantics(&income.support),
    }
}

#[derive(Serialize)]
struct FaithPassiveSemantics<'a> {
    id: &'a str,
    declared: bool,
    modifiers: &'a [(ModifierKey, crate::ModifierValue)],
    income_keys: &'a [crate::FaithResourceKind],
    support: FaithSupportSemantics,
}

fn faith_passive_semantics(passive: &FaithPassiveSegment) -> FaithPassiveSemantics<'_> {
    FaithPassiveSemantics {
        id: &passive.id,
        declared: passive.declared,
        modifiers: &passive.modifiers,
        income_keys: &passive.income_keys,
        support: faith_support_semantics(&passive.support),
    }
}

#[derive(Serialize)]
struct FaithRulesSemantics<'a> {
    groups: BTreeMap<&'a str, FaithGroupSemantics<'a>>,
    features: BTreeMap<&'a str, FaithFeaturesSemantics<'a>>,
    foci: BTreeMap<&'a str, FervorFocusSemantics<'a>>,
    params: FaithNumericParamsSemantics<'a>,
    static_income: BTreeMap<&'a str, FaithStaticIncomeSemantics<'a>>,
    passive: BTreeMap<&'a str, FaithPassiveSemantics<'a>>,
}

fn faith_rules_semantics(rules: &FaithResourceRules) -> FaithRulesSemantics<'_> {
    FaithRulesSemantics {
        groups: rules
            .groups
            .iter()
            .map(|(id, group)| (id.as_str(), faith_group_semantics(group)))
            .collect(),
        features: rules
            .features
            .iter()
            .map(|(id, features)| (id.as_str(), faith_features_semantics(features)))
            .collect(),
        foci: rules
            .foci
            .iter()
            .map(|(id, focus)| (id.as_str(), fervor_focus_semantics(focus)))
            .collect(),
        params: faith_params_semantics(&rules.params),
        static_income: rules
            .static_income
            .iter()
            .map(|(id, income)| (id.as_str(), faith_static_income_semantics(income)))
            .collect(),
        passive: rules
            .passive
            .iter()
            .map(|(id, passive)| (id.as_str(), faith_passive_semantics(passive)))
            .collect(),
    }
}

/// 路径、来源层、序号与诊断明细不进入政策规则语义投影；保留缺口码与键名。
#[derive(Serialize)]
struct PolicySupportSemantics {
    status: PolicySupportStatus,
    gaps: Vec<(PolicySupportGapCode, Option<String>)>,
}

fn policy_support_semantics(support: &PolicySupport) -> PolicySupportSemantics {
    let mut gaps: Vec<(PolicySupportGapCode, Option<String>)> = support
        .gaps
        .iter()
        .map(|gap| (gap.code, gap.key.clone()))
        .collect();
    gaps.sort();
    gaps.dedup();
    PolicySupportSemantics {
        status: support.status,
        gaps,
    }
}

#[derive(Serialize)]
struct PolicyModifierSemantics<'a> {
    key: &'a str,
    target: Option<ModifierKey>,
    value: Option<crate::ModifierValue>,
    consumer: Option<PolicyConsumer>,
    state: PolicyModifierState,
}

fn policy_modifier_semantics(modifier: &PolicyModifier) -> PolicyModifierSemantics<'_> {
    PolicyModifierSemantics {
        key: &modifier.key,
        target: modifier.target,
        value: modifier.value,
        consumer: modifier.consumer(),
        state: modifier.state,
    }
}

#[derive(Serialize)]
struct PolicyDefSemantics<'a> {
    id: &'a str,
    power: crate::MonarchPowerKind,
    potential: &'a TriggerExpr,
    allow: &'a TriggerExpr,
    modifiers: Vec<PolicyModifierSemantics<'a>>,
    effect: &'a [EffectStmt],
    removed_effect: &'a [EffectStmt],
    effect_declared: bool,
    removed_effect_declared: bool,
    class: crate::PolicyClass,
    support: PolicySupportSemantics,
}

fn policy_def_semantics(def: &crate::PolicyDef) -> PolicyDefSemantics<'_> {
    let mut modifiers: Vec<&PolicyModifier> = def.modifiers.iter().collect();
    modifiers.sort_by(|left, right| {
        (
            left.key.as_str(),
            left.target,
            left.value,
            left.consumer(),
            left.state,
        )
            .cmp(&(
                right.key.as_str(),
                right.target,
                right.value,
                right.consumer(),
                right.state,
            ))
    });
    PolicyDefSemantics {
        id: &def.id,
        power: def.power,
        potential: &def.potential,
        allow: &def.allow,
        modifiers: modifiers
            .into_iter()
            .map(policy_modifier_semantics)
            .collect(),
        effect: &def.effect,
        removed_effect: &def.removed_effect,
        effect_declared: def.effect_declared,
        removed_effect_declared: def.removed_effect_declared,
        class: def.class,
        support: policy_support_semantics(&def.support),
    }
}

#[derive(Serialize)]
struct PolicyDisabledSemantics<'a> {
    id: &'a str,
    power: Option<crate::MonarchPowerKind>,
    missing_fields: &'a std::collections::BTreeSet<String>,
    support: PolicySupportSemantics,
}

fn policy_disabled_semantics(def: &crate::PolicyDisabledDef) -> PolicyDisabledSemantics<'_> {
    PolicyDisabledSemantics {
        id: &def.id,
        power: def.power,
        missing_fields: &def.missing_fields,
        support: policy_support_semantics(&def.support),
    }
}

#[derive(Serialize)]
struct PolicySlotIssueSemantics<'a> {
    source: &'a crate::policy::PolicySlotSourceRef,
    key: ModifierKey,
}

#[derive(Serialize)]
struct PolicyRulesSemantics<'a> {
    params: &'a crate::PolicyParams,
    definitions: BTreeMap<&'a str, PolicyDefSemantics<'a>>,
    disabled: BTreeMap<&'a str, PolicyDisabledSemantics<'a>>,
    slot_issues: Vec<PolicySlotIssueSemantics<'a>>,
}

fn policy_rules_semantics(rules: &PolicyRules) -> PolicyRulesSemantics<'_> {
    let mut slot_issues: Vec<(&crate::policy::PolicySlotSourceRef, ModifierKey)> = rules
        .slot_value_issues
        .iter()
        .map(|issue| (&issue.source, issue.key))
        .collect();
    slot_issues.sort();
    slot_issues.dedup();
    PolicyRulesSemantics {
        params: &rules.params,
        definitions: rules
            .definitions
            .iter()
            .map(|(id, def)| (id.as_str(), policy_def_semantics(def)))
            .collect(),
        disabled: rules
            .disabled
            .iter()
            .map(|(id, def)| (id.as_str(), policy_disabled_semantics(def)))
            .collect(),
        slot_issues: slot_issues
            .into_iter()
            .map(|(source, key)| PolicySlotIssueSemantics { source, key })
            .collect(),
    }
}

// 让步的 name 仅用于本地化。来源、AI 权重和试编诊断均留在装配报告中。
fn parliament_rules_semantics(rules: &crate::ParliamentRules) -> impl Serialize + '_ {
    let bribes: BTreeMap<_, _> = rules
        .bribes
        .iter()
        .map(|(id, b)| (id, (&b.estate, &b.trigger, &b.costs_milli, &b.script)))
        .collect();
    (
        &rules.params,
        &rules.issues,
        bribes,
        &rules.disabled,
        &rules.seat_modifiers,
        &rules.idle_modifiers,
        &rules.hooks,
        &rules.hook_mechanics,
        &rules.capabilities,
        &rules.special_sources,
        &rules.support,
    )
}

impl World {
    pub(crate) fn fingerprint_state(
        &self,
        target: &mut StateFingerprint,
    ) -> Result<(), FrameError> {
        target.field("campaign", &self.campaign)?;
        target.entries("countries", self.country_entries())?;
        if !self.infrastructure_payments.is_empty() {
            target.entries(
                "infrastructure_payments",
                self.infrastructure_payments.iter(),
            )?;
        }
        target.entries("provinces", self.province_entries())?;
        // Includes global targets and the local targets of pending and scheduled events.
        target.field("rebels", &self.rebels)?;
        target.field("colonies", &self.colonies)?;
        target.field("missions", &self.missions)?;
        target.field("ages", &self.ages)?;
        target.field("disasters", &self.disasters)?;
        target.field("estates", self.estates())?;
        target.field("government_history", &self.government_history)?;
        target.field("celestial", &self.celestial)?;
        target.field("administration", self.capture_administration())?;
        target.field("trade_companies", self.capture_trade_companies())?;
        target.field("company_investments", self.capture_company_investments())?;
        target.field("trading_policies", self.capture_trading_policies())?;
        target.field("trade_propagation", self.capture_trade_propagation())?;
        target.field("revolution", self.capture_revolution())?;
        target.field("revolutionary_guard", self.capture_guard())?;
        target.field("espionage", self.capture_espionage())?;
        target.field("defender_of_faith", self.capture_defender_of_faith())?;
        target.field("faction_accounts", &*self.faction_accounts)?;
        target.field("traditions", self.capture_traditions())?;
        target.field("land_conditions", &self.land_conditions)?;
        target.field("advisors", &*self.advisors.accounts)?;
        target.field("corruption", &*self.corruption)?;
        target.field("hre", &self.hre)?;
        target.field("court", &*self.court)?;
        target.field("church", &*self.church)?;
        target.field("papacy", &self.papacy)?;
        target.field("monarch_rng", &self.monarch_rng)?;
        target.field("enabled_religions", &self.enabled_religions)?;
        target.field("identity", self.capture_identity())?;
        target.field("lineage", &*self.lineage)?;
        target.field("trade_centers", self.capture_trade_centers_and_ports())?;
        if !self.rivalry.accounts.is_empty() {
            target.field("rivalry", self.capture_rivalry())?;
        }
        if self.great_powers_enabled() {
            target.field("great_powers", self.capture_great_powers())?;
        }
        target.field("institutions", &self.institutions)?;
        target.field("script", &self.script_state)?;
        target.field("military", &self.military)?;
        target.field("naval", &self.naval)?;
        target.field("wars", &self.war_state)?;
        target.field("diplomacy", &self.diplomacy)?;
        target.entries("exploration", self.exploration_memory())?;
        Ok(())
    }

    pub(crate) fn fingerprint_content(
        &self,
        target: &mut StateFingerprint,
    ) -> Result<(), FrameError> {
        target.field(
            "construction_rules",
            (&self.buildings.rules, &self.buildings.definitions),
        )?;
        target.field("advisor_catalog", self.advisors.catalog.as_deref())?;
        target.field("rebel_rules", &self.rebel_rules)?;
        target.field("colony_rules", &*self.colony_rules)?;
        target.field("mission_catalog", self.mission_catalog())?;
        if self.rivalry.rules.slots > 0 {
            target.field("rivalry_rules", self.rivalry.rules.as_ref())?;
        }
        if let Some(rules) = self.great_powers.rules {
            target.field(
                "great_power_rules",
                (
                    rules,
                    &self.great_powers.modifiers,
                    &self.script_catalog.gain_great_power,
                    &self.script_catalog.lose_great_power,
                ),
            )?;
        }
        target.field("revolution_rules", &*self.revolution)?;
        target.field("guard_rules", &*self.military.guard_rules)?;
        target.field("age_rules", &self.age_rules)?;
        target.field("disaster_rules", &self.disaster_rules)?;
        target.field("government_progress_rules", self.government_progress_rules)?;
        target.field("culture_rules", &self.culture_rules)?;
        target.field("estate_rules", &self.estate_rules)?;
        target.field("covert_treaty_rules", &self.diplomacy_rules.covert)?;
        target.field("diplomacy_rules", &*self.diplomacy_rules)?;
        target.field("tributary_rules", &self.script_catalog.tributary_rules)?;
        target.field("hre_rules", &self.hre_rules)?;
        target.field("papacy_rules", &self.papacy_rules)?;
        let institutions = self.institution_rules();
        target.field(
            "institution_rules",
            (
                &institutions.definitions,
                &institutions.embrace_cost,
                institutions.development_cost,
                institutions.development_bonus,
                institutions.development_cap,
                institutions.development_base,
                &institutions.technology_groups,
                &institutions.primitive_technology_groups,
                &institutions.trade_centers,
                &institutions.trade_center_tiers,
                institutions.trade_center_downgrade_prestige_milli,
                institutions.trade_center_inflation_cost,
                institutions.knowledge_sharing,
            ),
        )?;
        let catalog = self.script_catalog.as_ref();
        target.field("land_rules", &catalog.land_rules)?;
        if !catalog.mercenaries.is_empty() {
            target.field("mercenaries", &catalog.mercenaries)?;
        }
        target.field("ruler_personalities", &catalog.ruler_personalities)?;
        target.field("church_rules", &catalog.faith_rules.church)?;
        target.field("reformation_rules", &catalog.faith_rules.centers)?;
        if !catalog.leader_traits.entries.is_empty() {
            target.field("leader_traits", &catalog.leader_traits)?;
        }
        if let Some(removal) = &catalog.pasha_removal {
            target.field("pasha_removal", removal)?;
        }
        if !catalog.on_actions.is_empty() {
            target.field("on_actions", &catalog.on_actions)?;
        }
        if !catalog.unverified_static_power_sources.is_empty() {
            target.field(
                "unverified_static_power_sources",
                &catalog.unverified_static_power_sources,
            )?;
        }
        if !catalog.country_power_bases.is_empty() {
            target.field("country_power_bases", &catalog.country_power_bases)?;
        }
        target.field(
            "script_catalog",
            (
                &catalog.four_year_events,
                &catalog.enabled_dlcs,
                &catalog.modifiers,
                &catalog.faction_effects,
                (&catalog.political_rates, &catalog.privateering_source),
                (&catalog.culture_permits, &catalog.port_permits),
                &catalog.modernization_advisors,
                (
                    &catalog.trade_advisors,
                    &catalog.blood_advisors,
                    &catalog.persian_advisors,
                ),
                &catalog.trade_privileges,
                &catalog.modernization_privileges,
                &catalog.partial_monthly_keys,
                &catalog.country_power_modifiers,
                &catalog.uncovered_power_modifier_keys,
                &catalog.decisions,
                &catalog.events,
                &catalog.custom_guis,
            ),
        )?;
        target.field(
            "government_rules",
            government_rules_semantics(self.government_rules(), catalog),
        )?;
        target.field("faith_rules", faith_rules_semantics(&catalog.faith_rules))?;
        target.field(
            "policy_rules",
            policy_rules_semantics(&catalog.policy_rules),
        )?;
        target.field(
            "parliament_rules",
            parliament_rules_semantics(&catalog.parliament_rules),
        )?;
        target.field("naval_rules", &self.naval_rules)?;
        target.field("military_rules", &self.military_rules)?;
        target.field("politics_rules", &self.politics_rules)?;
        target.field("religion_rules", &self.religion_rules)?;
        target.field("culture_groups", &self.culture_groups)?;
        target.field("trade_graph", &self.trade_graph)?;
        target.field("campaign_rules", self.campaign_rules.as_ref())?;
        target.field("rules_selection", self.rules_selection())?;
        target.field("administration_rules", &*self.administration_rules)?;
        target.field("maintenance_rules", self.state_maintenance.as_deref())?;
        target.field("trading_policy_rules", self.trading_policy_rules())?;
        target.field("propagation_rules", &catalog.faith_rules.propagate_religion)?;
        target.field("defender_rules", &catalog.faith_rules.defender_of_faith)?;
        target.field("spy_rules", self.espionage.rules)?;
        target.field("covert_capabilities", &self.espionage.capabilities.0)?;
        target.field("covert_scripts", self.espionage.scripts.as_ref())?;
        target.field("covert_ideas", self.espionage.idea_privileges.as_ref())?;
        target.field("company_rules", self.trade_company_rules())?;
        target.field("economy_rules", &self.economy_rules)?;
        let tech = &self.technology_rules;
        target.field(
            "technology",
            (
                tech.base_cost,
                tech.ahead_per_year,
                tech.time_cost,
                &tech.levels,
            ),
        )?;
        target.field("unit_models", &tech.unit_models)?;
        let ideas = &self.idea_rules;
        target.field("idea_cost", ideas.cost)?;
        target.entries(
            "idea_groups",
            ideas.groups.iter().map(|(id, group)| {
                (
                    id,
                    group.branch,
                    ordered_ideas(&group.ideas),
                    idea_effects(&group.bonus.effects),
                )
            }),
        )?;
        if ideas
            .groups
            .values()
            .any(|g| g.required_government_attribute.is_some())
        {
            target.entries(
                "idea_group_government_attributes",
                ideas.groups.iter().filter_map(|(id, g)| {
                    g.required_government_attribute
                        .as_ref()
                        .map(|key| (id, key))
                }),
            )?;
        }
        target.entries(
            "national_ideas",
            ideas.national.iter().map(|(tag, pack)| {
                (
                    tag,
                    &pack.id,
                    idea_effects(&pack.traditions),
                    ordered_ideas(&pack.ideas),
                    idea_effects(&pack.ambition.effects),
                )
            }),
        )?;
        target.entries(
            "technology_military",
            tech.military
                .iter()
                .map(|(tag, levels)| (tag, levels.as_ref())),
        )?;
        target.field(
            "navigation",
            (&self.active_provinces, &self.land_routes, &self.river_edges),
        )?;
        target.entries(
            "province_terrain",
            self.active_provinces.iter().map(|id| {
                let province = &self.provinces[id];
                (
                    id,
                    province.terrain_supply,
                    province.terrain_building_slots,
                    province.terrain_defence,
                )
            }),
        )?;
        target.field("script_geography", &self.script_geography)?;
        target.field("regions", &self.province_regions)?;
        target.field("monuments", &self.monument_garrison_permille)?;
        target.field("visibility_rules", self.visibility_rules())?;
        Ok(())
    }
}
