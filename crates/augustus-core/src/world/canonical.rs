// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Idea, IdeaEffect, ModifierKey,
    lockstep::{FrameError, StateFingerprint},
};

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
        target.field("country_disabled_estates", &self.country_disabled_estates)?;
        target.field("government_attributes", &self.government_attributes)?;
        target.field("culture_rules", &self.culture_rules)?;
        target.field("estate_rules", &self.estate_rules)?;
        target.field("diplomacy_rules", &*self.diplomacy_rules)?;
        target.field("hre_rules", &self.hre_rules)?;
        target.field("papacy_rules", &self.papacy_rules)?;
        target.field("institution_rules", &*self.institution_rules)?;
        target.field("script_catalog", self.script_catalog.as_ref())?;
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
