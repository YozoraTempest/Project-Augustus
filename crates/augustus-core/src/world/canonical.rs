// SPDX-License-Identifier: GPL-3.0-only

use crate::lockstep::{FrameError, StateFingerprint};

use super::World;

impl World {
    pub(crate) fn fingerprint_state(
        &self,
        target: &mut StateFingerprint,
    ) -> Result<(), FrameError> {
        target.entries("countries", self.country_entries())?;
        target.entries("provinces", self.province_entries())?;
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
        target.field("naval_rules", &self.naval_rules)?;
        target.field("military_rules", &self.military_rules)?;
        target.field("politics_rules", &self.politics_rules)?;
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
        target.field("regions", &self.province_regions)?;
        target.field("monuments", &self.monument_garrison_permille)?;
        target.field("visibility_rules", self.visibility_rules())?;
        Ok(())
    }
}
