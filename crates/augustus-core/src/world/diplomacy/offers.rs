// SPDX-License-Identifier: GPL-3.0-only

use super::TributaryPlan;
use crate::{
    DiplomacyError as E, DiplomatTask, DiplomaticAction, DiplomaticOffer,
    DiplomaticOfferKind as Kind, DirtyDomains as D, EventSink, GameDate, World,
};

impl DiplomaticOffer {
    pub(crate) fn valid_at(&self, id: u64, date: GameDate) -> bool {
        self.id == id
            && id > 0
            && self.actor != self.target
            && self.sent_on <= date
            && date < self.expires_on
    }
}

impl World {
    /// 当前接收国的有效提案；只接受权威端分配的编号。
    pub fn diplomatic_inbox<'a>(
        &'a self,
        target: &'a str,
        date: GameDate,
    ) -> impl Iterator<Item = &'a DiplomaticOffer> + 'a {
        self.diplomacy
            .diplomatic_offers
            .values()
            .filter(move |offer| offer.target == target && offer.valid_at(offer.id, date))
    }

    pub(in crate::world) fn accepts_diplomatic_offer_kind(&self, kind: &Kind) -> bool {
        match kind {
            Kind::DefenderCall {
                war_id,
                religion,
                generation,
            } => *war_id > 0 && *generation > 0 && !religion.is_empty(),
            Kind::Native(action) => action.needs_acceptance() && !action.is_tributary(),
            Kind::Scripted(id) => self
                .script_catalog
                .scripted_diplomatic_actions
                .get(id)
                .is_some_and(|rule| rule.require_acceptance),
        }
    }

    pub(super) fn has_diplomatic_offer(
        &self,
        actor: &str,
        target: &str,
        matches: impl Fn(&Kind) -> bool,
    ) -> bool {
        self.diplomacy
            .diplomatic_offers
            .values()
            .any(|o| o.actor == actor && o.target == target && matches(&o.kind))
    }

    pub(super) fn send_diplomatic_offer(
        &mut self,
        actor: &str,
        target: &str,
        kind: Kind,
        date: GameDate,
        dispatch: (usize, DiplomatTask),
    ) -> Result<(), E> {
        self.register_invitation(actor, target, kind, date)?;
        self.diplomacy
            .diplomats
            .entry(actor.into())
            .or_default()
            .assign(dispatch.0, dispatch.1);
        Ok(())
    }
    pub(in crate::world) fn register_invitation(
        &mut self,
        actor: &str,
        target: &str,
        kind: Kind,
        date: GameDate,
    ) -> Result<(), E> {
        let months = self
            .script_catalog
            .tributary_rules
            .cooldown_months
            .unwrap_or(1)
            .max(1);
        let expires_on = date
            .checked_add_months(months)
            .ok_or(E::ReturnDateOutOfRange)?;
        let id = self
            .diplomacy
            .last_diplomatic_offer
            .checked_add(1)
            .ok_or(E::InvalidOffer)?;
        let offer = DiplomaticOffer {
            id,
            actor: actor.into(),
            target: target.into(),
            kind,
            sent_on: date,
            expires_on,
        };
        self.diplomacy.last_diplomatic_offer = id;
        self.diplomacy.diplomatic_offers.insert(id, offer);
        self.change_log.country(D::DIPLOMACY, actor);
        self.change_log.country(D::DIPLOMACY, target);
        Ok(())
    }

    pub(crate) fn issue_diplomatic_action(
        &mut self,
        (actor, target): (&str, &str),
        action: DiplomaticAction,
        date: GameDate,
        humans: Option<&[&str]>,
        players: &[&str],
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        self.tributary_contact(actor, target, action)?;
        let order = self.evaluate_diplomatic_action(actor, target, action, date, humans, false)?;
        if action.needs_acceptance()
            && !action.is_tributary()
            && (players.contains(&target) || humans.is_some_and(|h| h.contains(&target)))
        {
            return self.send_diplomatic_offer(
                actor,
                target,
                Kind::Native(action),
                date,
                order.dispatch.ok_or(E::NoDiplomat)?,
            );
        }
        let pending = matches!(order.tribute, Some(TributaryPlan::Pending(_)));
        if !pending && !self.yesman && !order.quote.accepted {
            return Err(E::Refused);
        }
        self.run_diplomatic_action_script(
            [actor, target],
            if pending { None } else { action.script_id() },
            (date, humans),
            sink,
            |world, sink| world.commit_diplomatic_order(actor, target, action, date, sink, order),
        )
    }

    /// 答复时重验国家和脚本条件。外交官已在发信时出发，回信不再占用名额。
    pub(crate) fn respond_diplomatic_offer(
        &mut self,
        target: &str,
        id: u64,
        accept: bool,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        let offer = self
            .diplomacy
            .diplomatic_offers
            .get(&id)
            .filter(|o| o.target == target && o.valid_at(id, date))
            .cloned()
            .ok_or(E::InvalidOffer)?;
        if let Kind::Native(action) = &offer.kind
            && (!action.needs_acceptance() || action.is_tributary())
        {
            return Err(E::InvalidOffer);
        }
        let actor = offer.actor.as_str();
        match offer.kind {
            Kind::Native(action) if accept => {
                let order =
                    self.evaluate_diplomatic_action(actor, target, action, date, humans, true)?;
                self.run_diplomatic_action_script(
                    [actor, target],
                    action.script_id(),
                    (date, humans),
                    sink,
                    |world, sink| {
                        world.commit_diplomatic_order(actor, target, action, date, sink, order)
                    },
                )?;
            }
            Kind::Scripted(action) => {
                self.answer_scripted_action((actor, target), &action, accept, date, humans, sink)?;
            }
            Kind::Native(_) => {}
            Kind::DefenderCall { .. } => self.answer_defender_call(&offer, accept, date, sink)?,
        }
        self.diplomacy.diplomatic_offers.remove(&id);
        self.change_log.country(D::DIPLOMACY, actor);
        self.change_log.country(D::DIPLOMACY, target);
        Ok(())
    }

    pub(super) fn expire_diplomatic_offers(&mut self, date: GameDate) {
        if self.diplomacy.diplomatic_offers.is_empty() {
            return;
        }
        self.prune_defender_calls(date);
        self.diplomacy.diplomatic_offers.retain(|_, o| {
            if date < o.expires_on
                && self.owned_land.contains_key(&o.actor)
                && self.owned_land.contains_key(&o.target)
            {
                return true;
            }
            self.change_log.country(D::DIPLOMACY, &o.actor);
            self.change_log.country(D::DIPLOMACY, &o.target);
            false
        });
    }
}
