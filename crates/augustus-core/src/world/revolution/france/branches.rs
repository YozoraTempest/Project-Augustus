// SPDX-License-Identifier: GPL-3.0-only

use crate::{DirtyDomains as D, World, revolution_types::RevolutionBlock};

impl World {
    pub fn french_revolution_missions(&self, tag: &str) -> bool {
        tag == "FRA"
            && self.script_catalog.enabled_dlcs.contains("Domination")
            && if self.script_catalog.enabled_dlcs.contains("Emperor") {
                self.is_revolution_target(tag)
            } else {
                self.is_revolutionary(tag) == Some(true)
            }
    }
    pub(crate) fn is_revolution_mission_series(id: &str) -> bool {
        id.strip_prefix("french_rev_missions_")
            .and_then(|slot| slot.parse::<u8>().ok())
            .is_some_and(|slot| (1..=5).contains(&slot))
    }
    pub(crate) fn revolution_mission_series(&self, tag: &str, id: &str) -> Option<bool> {
        Self::is_revolution_mission_series(id).then(|| self.french_revolution_missions(tag))
    }
    pub fn has_revolutionary_ideas(&self, tag: &str) -> bool {
        let ideas = &self.revolution.history.ideas;
        !ideas.is_empty() && ideas.contains(&self.revolution_instance(tag))
    }
    pub(crate) fn french_idea_event(&self, tag: &str, id: &str) -> bool {
        id == "ideagroups.1"
            && tag == "FRA"
            && self.revolution_enabled()
            && self.script_catalog.enabled_dlcs.contains("Domination")
            && (self.is_revolution_target(tag) || self.is_revolutionary(tag) == Some(true))
    }
    pub(in crate::world::revolution) fn can_swap_french_ideas(&self, tag: &str) -> bool {
        self.french_idea_event(tag, "ideagroups.1")
            && self.national_definition("FRA_ideas_2").is_some()
            && self
                .effective_national_ideas(tag)
                .is_some_and(|n| n.id == "FRA_ideas")
    }
    pub fn choose_revolution_ideas(
        &mut self,
        tag: &str,
        accept: bool,
    ) -> Result<(), RevolutionBlock> {
        if !accept {
            return Ok(());
        }
        if !self.can_swap_french_ideas(tag) {
            return Err(RevolutionBlock::Unavailable);
        }
        let id = self.revolution_instance(tag);
        self.revolution.history.ideas.insert(id);
        self.modifier_keys.sources.take();
        self.refresh_revolution_authority(tag);
        self.change_log.country(D::MODIFIERS | D::SCRIPT, tag);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/world/revolution/france/branches/f41_domination.rs"]
mod f41_domination;
