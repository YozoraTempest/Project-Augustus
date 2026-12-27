// SPDX-License-Identifier: GPL-3.0-only

use crate::{SubjectTargetPermissions, SubjectTypeRules, World};

impl World {
    /// Returns the effective rules of the ordinary subject or separately stored tributary `tag`.
    pub fn subject_rules(&self, tag: &str) -> Option<&SubjectTypeRules> {
        self.diplomacy_rules
            .subject_types
            .get(self.subject_tie(tag)?.1)
    }

    pub(in crate::world) fn subject_tie<'a>(&'a self, tag: &str) -> Option<(&'a str, &'a str)> {
        self.diplomacy
            .subject(tag)
            .map(|tie| (tie.overlord.as_str(), tie.script_type_id()))
            .or_else(|| {
                self.diplomacy
                    .tributary_overlord(tag)
                    .map(|owner| (owner, "tributary_state"))
            })
    }

    /// Tests the actor's subject-type restriction on declaring war against `target`.
    pub fn subject_can_fight(&self, actor: &str, target: &str) -> bool {
        self.subject_allows(actor, target, |rules| &rules.can_fight)
    }

    /// Tests the actor's subject-type restriction on offering an alliance to `target`.
    pub fn subject_can_ally(&self, actor: &str, target: &str) -> bool {
        self.subject_allows(actor, target, |rules| &rules.can_ally)
    }

    /// Tests the actor's subject-type restriction on marrying with `target`.
    pub fn subject_can_marry(&self, actor: &str, target: &str) -> bool {
        self.subject_allows(actor, target, |rules| &rules.can_marry)
    }

    /// Tests the actor's subject-type restriction on rivaling `target`.
    pub fn subject_can_rival(&self, actor: &str, target: &str) -> bool {
        self.subject_allows(actor, target, |rules| &rules.can_rival)
    }

    fn subject_allows(
        &self,
        actor: &str,
        target: &str,
        permissions: impl FnOnce(&SubjectTypeRules) -> &SubjectTargetPermissions,
    ) -> bool {
        if actor == target || self.country(actor).is_none() || self.country(target).is_none() {
            return false;
        }
        let Some((overlord, _)) = self.subject_tie(actor) else {
            return true;
        };
        let Some(rules) = self.subject_rules(actor) else {
            return self.diplomacy.subject(actor).is_none();
        };
        let permissions = permissions(rules);
        match self.subject_tie(target) {
            Some((owner, kind)) if owner == overlord => {
                permissions.same_overlord.contains(kind)
                    || permissions.same_overlord.contains("all")
            }
            Some((_, kind)) => {
                permissions.other_overlord.contains(kind)
                    || permissions.other_overlord.contains("all")
            }
            None => {
                permissions.independent_nations
                    || (permissions.colonial_region_nations && self.has_colonial_capital(target))
                    || (permissions.neighboring_primitives && self.borders_primitive(actor, target))
            }
        }
    }

    fn has_colonial_capital(&self, tag: &str) -> bool {
        self.country(tag)
            .and_then(|country| country.capital)
            .is_some_and(|capital| {
                self.colony_rules
                    .region_defs
                    .values()
                    .any(|region| region.provinces.contains(&capital))
            })
    }

    fn borders_primitive(&self, actor: &str, target: &str) -> bool {
        let institutions = self.institution_rules();
        institutions
            .technology_groups
            .get(target)
            .is_some_and(|group| institutions.primitive_technology_groups.contains(group))
            && self.owned_land_provinces(actor).any(|id| {
                self.land_neighbors(id)
                    .into_iter()
                    .flatten()
                    .any(|(neighbor, _)| {
                        self.province(*neighbor)
                            .and_then(|province| province.owner.as_deref())
                            == Some(target)
                    })
            })
    }
}
