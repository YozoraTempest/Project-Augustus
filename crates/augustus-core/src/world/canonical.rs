// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Idea, IdeaEffect, ModifierKey,
    government::{
        ConditionalGate, DeclaredFlag, GovernmentDef, GovernmentRankDef, GovernmentRules,
        PreDharmaMapping, ReformConditional, ReformDef, ReformFlags, ReformPermits, ReformTier,
    },
    lockstep::{FrameError, StateFingerprint},
    script::{EffectStmt, TriggerExpr, WeightSpec},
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
    states_general_mechanic: bool,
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
        states_general_mechanic: conditional.states_general_mechanic,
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
    ai: &'a WeightSpec,
    custom_attributes: &'a [(String, bool)],
    government_abilities: &'a [String],
    states_general_mechanic: bool,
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
        ai: &reform.ai,
        custom_attributes: &reform.custom_attributes,
        government_abilities: &reform.government_abilities,
        states_general_mechanic: reform.states_general_mechanic,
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
}

fn rank_semantics(rank: &GovernmentRankDef) -> RankSemantics<'_> {
    RankSemantics {
        rank: rank.rank,
        modifiers: &rank.modifiers,
    }
}

#[derive(Serialize)]
struct GovernmentRulesSemantics<'a> {
    governments: BTreeMap<&'a str, GovernmentSemantics<'a>>,
    reforms: BTreeMap<&'a str, ReformSemantics<'a>>,
    ranks: BTreeMap<u8, RankSemantics<'a>>,
    pre_dharma_mapping: &'a BTreeMap<String, PreDharmaMapping>,
    default_reform: Option<&'a str>,
}

fn government_rules_semantics(rules: &GovernmentRules) -> GovernmentRulesSemantics<'_> {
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
    }
}

impl World {
    pub(crate) fn fingerprint_state(
        &self,
        target: &mut StateFingerprint,
    ) -> Result<(), FrameError> {
        target.entries("countries", self.country_entries())?;
        target.entries("provinces", self.province_entries())?;
        // Includes global targets and the local targets of pending and scheduled events.
        target.field("rebels", &self.rebels)?;
        target.field("colonies", &self.colonies)?;
        target.field("missions", &self.missions)?;
        target.field("ages", &self.ages)?;
        target.field("disasters", &self.disasters)?;
        target.field("estates", &self.estates)?;
        target.field("government_history", &self.government_history)?;
        target.field("hre", &self.hre)?;
        target.field("papacy", &self.papacy)?;
        target.field("monarch_rng", &self.monarch_rng)?;
        target.field("enabled_religions", &self.enabled_religions)?;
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
            (&self.construction_rules, &self.buildings),
        )?;
        target.field("rebel_rules", &self.rebel_rules)?;
        target.field("colony_rules", &*self.colony_rules)?;
        target.field("mission_catalog", &*self.mission_catalog)?;
        target.field("age_rules", &self.age_rules)?;
        target.field("disaster_rules", &self.disaster_rules)?;
        target.field("government_progress_rules", self.government_progress_rules)?;
        target.field("culture_rules", &self.culture_rules)?;
        target.field("estate_rules", &self.estate_rules)?;
        target.field("diplomacy_rules", &*self.diplomacy_rules)?;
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
                &institutions.trade_centers,
            ),
        )?;
        let catalog = self.script_catalog.as_ref();
        target.field(
            "script_catalog",
            (
                &catalog.four_year_events,
                &catalog.enabled_dlcs,
                &catalog.modifiers,
                &catalog.decisions,
                &catalog.events,
                &catalog.custom_guis,
            ),
        )?;
        target.field(
            "government_rules",
            government_rules_semantics(self.government_rules()),
        )?;
        target.field("naval_rules", &self.naval_rules)?;
        target.field("military_rules", &self.military_rules)?;
        target.field("politics_rules", &self.politics_rules)?;
        target.field("religion_rules", &self.religion_rules)?;
        target.field("culture_groups", &self.culture_groups)?;
        target.field("trade_graph", &self.trade_graph)?;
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
