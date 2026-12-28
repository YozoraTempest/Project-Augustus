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
    pub(crate) fn revolution_mission_series(&self, tag: &str, id: &str) -> Option<bool> {
        let slot = id
            .strip_prefix("french_rev_missions_")?
            .parse::<u8>()
            .ok()?;
        (1..=5)
            .contains(&slot)
            .then(|| self.french_revolution_missions(tag))
    }
    pub(crate) fn swap_non_generic_missions(&mut self, tag: &str) {
        // Mission slots and dependencies are derived from effective potential.
        self.change_log.country(D::MISSIONS, tag);
    }
    pub fn has_revolutionary_ideas(&self, tag: &str) -> bool {
        self.revolution
            .history
            .ideas
            .contains(&self.revolution_instance(tag))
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
            && self.idea_rules.national.contains_key("FRA_ideas_2")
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
mod f41_domination {
    use super::super::super::examples::*;
    use crate::{
        Idea, IdeaEffect, IdeaGroupProgress, IdeaRules, MissionCatalog, MissionDef,
        MissionSeriesDef, ModifierKey, ModifierValue, NationalIdeaRules, script::TriggerExpr,
    };
    #[test]
    fn junior_france_can_accept_new_ideas_without_opening_target_missions_or_losing_purchases() {
        let mut catalog = MissionCatalog::default();
        for slot in 1..=5 {
            let id = format!("french_rev_missions_{slot}");
            catalog.series.push(MissionSeriesDef {
                id: id.clone(),
                slot,
                generic: false,
                ai: true,
                has_country_shield: true,
                potential: TriggerExpr::Always(true),
                mission_ids: vec![id.clone()],
            });
            catalog.missions.insert(
                id.clone(),
                MissionDef {
                    id: id.clone(),
                    series_id: id,
                    slot,
                    position: 1,
                    art_key: String::new(),
                    required_missions: vec![],
                    provinces_to_highlight: None,
                    trigger: TriggerExpr::Always(true),
                    effect: vec![],
                },
            );
        }
        let ideas = |name: &str, v| NationalIdeaRules {
            id: name.into(),
            ideas: vec![Idea::default()],
            traditions: vec![IdeaEffect {
                key: ModifierKey::Discipline,
                script_key: "discipline".into(),
                value: ModifierValue::Permille(v),
            }],
            ..Default::default()
        };
        let mut w = world()
            .with_mission_catalog(catalog)
            .with_idea_rules(IdeaRules {
                national: [
                    ("FRA".into(), ideas("FRA_ideas", 10)),
                    ("FRA_ideas_2".into(), ideas("FRA_ideas_2", 40)),
                ]
                .into(),
                ..Default::default()
            });
        let mut first = w.clone();
        embrace(&mut first, "FRA");
        assert_eq!(first.country_mission_tree("FRA", date()).len(), 5);
        embrace(&mut w, "BBB");
        embrace(&mut w, "FRA");
        assert!(w.country_mission_tree("FRA", date()).is_empty());
        w.country_mut("FRA")
            .unwrap()
            .idea_groups
            .push(IdeaGroupProgress {
                group: "trade".into(),
                purchased: 3,
                paid: vec![],
            });
        let discipline = |w: &crate::World| {
            w.country_modifier_breakdown("FRA", ModifierKey::Discipline)
                .unwrap()
                .permille_total
        };
        let old = discipline(&w);
        w.fire_revolution_event("FRA", "ideagroups.1", None, date(), None, None)
            .unwrap();
        choose(&mut w, "ideagroups.1", 1, date());
        assert_eq!(discipline(&w), old);
        w.fire_revolution_event("FRA", "ideagroups.1", None, date(), None, None)
            .unwrap();
        choose(&mut w, "ideagroups.1", 0, date());
        assert_eq!(discipline(&w), old + 30);
        assert_eq!(w.national_idea_progress("FRA"), Some((1, true)));
        assert_eq!(w.country("FRA").unwrap().idea_groups()[0].purchased, 3);
    }
}
