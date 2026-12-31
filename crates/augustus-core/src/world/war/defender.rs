// SPDX-License-Identifier: GPL-3.0-only
use super::{D, DeclarationPreview, EventSink, GameDate, War, WarRole, WarSide, World};
use crate::{DiplomacyError as E, DiplomaticOffer, DiplomaticOfferKind as Kind};

pub(super) struct Call {
    pub(super) target: String,
    kind: Kind,
    pending: bool,
}

impl World {
    fn defender_candidate(&self, war: &War, date: GameDate) -> Option<(String, Kind)> {
        let defender = war.defender();
        let faith = self.country(defender)?.religion.as_deref()?;
        if self.country(war.attacker())?.religion.as_deref()? == faith
            || self.diplomacy.subject(defender).is_some()
        {
            return None;
        }
        let term = self.defender_of_faith_holder(faith).ok()??;
        let holder = &term.holder;
        if war.involves(holder)
            || term.acquired_on > war.started_on()
            || !self.subject_can_fight(holder, war.attacker())
        {
            return None;
        }
        let continent = |tag: &str| {
            self.script_geography
                .get(&self.country(tag)?.capital?)?
                .continent
                .as_deref()
        };
        if !continent(holder).is_some_and(|c| Some(c) == continent(defender))
            && !self.opinion_land_neighbors(defender, holder)
        {
            return None;
        }
        let group = self.participant_group(holder, WarRole::Ally, date);
        self.check_participants(war, WarSide::Defender, &group, date, false)
            .ok()?;
        Some((
            holder.clone(),
            Kind::DefenderCall {
                war_id: war.id(),
                religion: faith.into(),
                generation: term.generation,
            },
        ))
    }

    pub(super) fn plan_defender_call(
        &self,
        war: &mut War,
        date: GameDate,
        players: &[&str],
    ) -> Option<Call> {
        let (target, kind) = self.defender_candidate(war, date)?;
        let pending = players.contains(&target.as_str());
        if !pending
            && self
                .apply_yesman_to_quote(self.score_call(WarSide::Defender, war.defender(), &target))
                .accepted
        {
            let group = self.participant_group(&target, WarRole::Ally, date);
            self.add_participants(war, WarSide::Defender, group, date)
                .ok()?;
            return None;
        }
        Some(Call {
            target,
            kind,
            pending,
        })
    }

    pub(super) fn resolve_defender_call(
        &mut self,
        plan: &DeclarationPreview,
        date: GameDate,
    ) -> Result<(), E> {
        let Some(call) = &plan.defender_call else {
            return Ok(());
        };
        let war = &plan.war;
        if !self
            .defender_candidate(war, date)
            .is_some_and(|(tag, kind)| tag == call.target && kind == call.kind)
        {
            return Err(E::InvalidOffer);
        }
        if call.pending {
            self.register_invitation(war.defender(), &call.target, call.kind.clone(), date)
        } else {
            self.decline_defense(war.defender(), &call.target, date)
        }
    }

    fn decline_defense(&mut self, defender: &str, holder: &str, date: GameDate) -> Result<(), E> {
        let delta = self
            .script_catalog
            .faith_rules
            .defender_of_faith
            .as_ref()
            .ok_or(E::InvalidOffer)?
            .refusal_trust_milli;
        self.refuse_defender_call(holder, date)
            .map_err(|_| E::InvalidOffer)?;
        if delta != 0 {
            self.change_scripted_trust(defender, holder, delta);
        }
        self.change_log.country(D::DIPLOMACY, defender);
        self.change_log.country(D::DIPLOMACY, holder);
        Ok(())
    }

    pub(in crate::world) fn valid_defender_call(
        &self,
        o: &DiplomaticOffer,
        date: GameDate,
    ) -> bool {
        let Kind::DefenderCall { war_id, .. } = o.kind else {
            return false;
        };
        self.war(war_id).is_some_and(|war| {
            war.defender() == o.actor
                && war.started_on() == o.sent_on
                && self
                    .defender_candidate(war, date)
                    .is_some_and(|(tag, kind)| tag == o.target && kind == o.kind)
        })
    }

    pub(in crate::world) fn answer_defender_call(
        &mut self,
        o: &DiplomaticOffer,
        accept: bool,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        let Kind::DefenderCall { war_id, .. } = o.kind else {
            return Err(E::InvalidOffer);
        };
        if !self.valid_defender_call(o, date) {
            return Err(E::InvalidOffer);
        }
        if accept {
            let group = self.participant_group(&o.target, WarRole::Ally, date);
            self.commit_war_participants(war_id, WarSide::Defender, group, date, sink);
            Ok(())
        } else {
            self.decline_defense(&o.actor, &o.target, date)
        }
    }

    pub(in crate::world) fn prune_defender_calls(&mut self, date: GameDate) {
        let stale: Vec<_> = self
            .diplomacy
            .diplomatic_offers
            .values()
            .filter(|o| {
                matches!(o.kind, Kind::DefenderCall { .. }) && !self.valid_defender_call(o, date)
            })
            .map(|o| o.id)
            .collect();
        for id in stale {
            let o = self.diplomacy.diplomatic_offers.remove(&id).unwrap();
            self.change_log.country(D::DIPLOMACY, &o.actor);
            self.change_log.country(D::DIPLOMACY, &o.target);
        }
    }
}
