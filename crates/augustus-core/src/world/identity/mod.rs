// SPDX-License-Identifier: GPL-3.0-only

mod domains;
mod migration;
mod relations;
mod state;
use crate::{DirtyDomains, SaveError, World};
pub(crate) use migration::Move;
pub use state::*;
use std::collections::BTreeMap;

/// 标签按世界索引的规范形式传入。灭国复归或重用动态标签时由分配方递增世代。
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CountryInstance {
    pub tag: String,
    pub generation: u64,
}

/// Sparse generations. In v21 this is serialized directly as great_powers.generations.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct IdentityHistory {
    generations: BTreeMap<String, u64>,
}

impl IdentityHistory {
    pub(crate) fn generation(&self, tag: &str) -> u64 {
        self.generations.get(tag).copied().unwrap_or(1)
    }
}

impl World {
    pub fn country_instance(&self, tag: &str) -> CountryInstance {
        CountryInstance {
            tag: tag.into(),
            generation: self.country_generation(tag),
        }
    }

    pub(super) fn country_generation(&self, tag: &str) -> u64 {
        if self.shadow_target.is_some() {
            self.projected_generation(tag).unwrap_or(1)
        } else {
            self.identity.generation(tag)
        }
    }

    // Called once per former owner after the entire ownership batch is indexed.
    pub(super) fn retire_landless_country(&mut self, tag: &str) {
        if !self.owned_land.contains_key(tag) {
            if let Some(date) = self.modifier_date.or_else(|| {
                self.military
                    .mercenaries
                    .contracts
                    .values()
                    .find(|c| c.quote.employer.tag == tag)
                    .map(|c| c.quote.task.started_on)
            }) {
                self.terminate_companies(tag, date);
            }
            self.end_country_sharing(tag);
            self.campaign.retire(tag);
            self.retire_isolationism(tag);
            self.retire_rivalries(tag);
            self.reassign_depots(tag, None);
            self.lineage.countries.remove(tag);
            *self.identity.generations.entry(tag.to_owned()).or_insert(1) += 1;
            self.change_log.country(DirtyDomains::IDENTITY, tag);
        }
    }

    pub fn capture_identity(&self) -> IdentityHistory {
        (*self.identity).clone()
    }

    pub fn restore_identity(&mut self, history: IdentityHistory) -> Result<(), SaveError> {
        if history
            .generations
            .iter()
            .any(|(tag, g)| *g < 2 || *g == u64::MAX || self.country(tag).is_none())
        {
            return Err(SaveError::InvalidDomain(
                "game.great_powers.generations".into(),
            ));
        }
        self.identity = history.into();
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod migration_tests;
#[cfg(test)]
#[path = "../../../tests/unit/world/identity.rs"]
mod tests;
