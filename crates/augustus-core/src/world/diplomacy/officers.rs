// SPDX-License-Identifier: GPL-3.0-only

use crate::{DirtyDomains as D, Money, SubjectRelation, SubjectUpgradeError as Error, World};

impl World {
    pub(in crate::world) fn valid_officers(&self, tie: &SubjectRelation) -> bool {
        !tie.officers
            || self
                .diplomacy_rules
                .subject_types
                .get(tie.script_type_id())
                .is_some_and(|rule| rule.kind == tie.kind && rule.send_officers)
    }

    pub(crate) fn set_send_officers(
        &mut self,
        actor: &str,
        subject: &str,
        enabled: bool,
    ) -> Result<(), Error> {
        let tie = self
            .diplomacy
            .subject(subject)
            .filter(|tie| tie.overlord == actor)
            .ok_or(Error::NotOverlord)?;
        if !self
            .subject_rules(subject)
            .is_some_and(|rule| rule.send_officers && rule.kind == tie.kind)
            || !self.is_playable_country(subject)
            || !self.is_playable_country(actor)
        {
            return Err(Error::Requirements);
        }
        if enabled == tie.officers {
            return Err(if enabled {
                Error::AlreadyApplied
            } else {
                Error::NotApplied
            });
        }
        self.diplomacy.subjects.get_mut(subject).unwrap().officers = enabled;
        self.officers_changed(actor, subject);
        Ok(())
    }

    fn officers_changed(&mut self, actor: &str, subject: &str) {
        self.clamp_country_army_morale(subject);
        self.change_log.country(D::DIPLOMACY | D::TREASURY, actor);
        self.change_log
            .country(D::DIPLOMACY | D::MODIFIERS | D::MILITARY, subject);
    }

    pub(in crate::world) fn recall_officers(&mut self, subject: &str) {
        if self
            .diplomacy
            .subject(subject)
            .is_some_and(|tie| tie.officers)
        {
            let tie = self.diplomacy.subjects.get_mut(subject).unwrap();
            tie.officers = false;
            let owner = tie.overlord.clone();
            self.officers_changed(&owner, subject);
        }
    }

    // Charge the sender on actual field forces (including over-limit costs).
    // Do not recurse into a subject's own outgoing officer expenses.
    pub(in crate::world) fn annual_officer_cost(&self, actor: &str) -> Money {
        self.diplomacy
            .subjects
            .iter()
            .filter(|(_, tie)| tie.officers && tie.overlord == actor)
            .map(|(subject, _)| {
                self.country_army_cost(subject, None).total_annual()
                    * self.economy_rules.officer_maintenance
            })
            .sum()
    }
}
