// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DiplomacyError as E, DiplomaticAction as A, DirtyDomains as D, GameDate, MIN_STABILITY, Money,
    OpinionModifier, TributaryOffer, World,
    events::{EventKind, EventSink, emit},
    script::{Evaluator, ScopeContext},
};

pub(super) enum TributaryPlan {
    Pending(TributaryOffer),
    Immediate {
        base: i32,
    },
    Break {
        subject_leaves: bool,
        stability: i8,
        trust: i32,
        opinion: OpinionModifier,
        until: GameDate,
    },
}

fn parties<'a>(actor: &'a str, target: &'a str, action: A) -> (&'a str, &'a str) {
    if action == A::AskForTributary {
        (target, actor)
    } else {
        (actor, target)
    }
}

impl World {
    fn check_tributary_pair(&self, actor: &str, target: &str) -> Result<(), E> {
        if self.shadow_target.is_some()
            || !self.script_catalog.celestial_rules.enabled
            || !self.script_catalog.tributary_rules.voluntary
            || actor == target
            || !self.is_playable_country(actor)
            || !self.is_playable_country(target)
            || self.diplomacy.subject(actor).is_some()
            || self.diplomacy.subject(target).is_some()
        {
            return Err(E::TributaryUnavailable);
        }
        if self.at_war(actor, target) {
            return Err(E::AtWar);
        }
        Ok(())
    }

    fn check_tributary_offer(
        &self,
        actor: &str,
        target: &str,
        action: A,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(), E> {
        self.check_tributary_pair(actor, target)?;
        let rules = &self.script_catalog.tributary_rules;
        let script_id = action.script_id().ok_or(E::TributaryUnavailable)?;
        if !self
            .script_catalog
            .diplomatic_action_scripts
            .contains_key(script_id)
        {
            return Err(E::TributaryUnavailable);
        }
        let (owner, subject) = parties(actor, target, action);
        if self.diplomacy.tributary_overlord(owner).is_some()
            || self.diplomacy.tributary_overlord(subject).is_some()
            || self.direct_tributaries(subject).next().is_some()
            || self.celestial_emperor() == Some(subject)
        {
            return Err(E::TributaryUnavailable);
        }
        let eval = Evaluator::new(self, date, humans);
        let eligible = rules.overlord.as_ref().ok_or(E::TributaryUnavailable)?;
        if !eval.eval_bool(&ScopeContext::country(owner), eligible) {
            return Err(E::TributaryUnavailable);
        }
        self.check_diplomatic_action_script(actor, target, script_id, date, humans)
    }

    pub(super) fn plan_tributary(
        &self,
        actor: &str,
        target: &str,
        action: A,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<TributaryPlan, E> {
        let rules = &self.script_catalog.tributary_rules;
        if action == A::BreakTributary {
            self.check_tributary_pair(actor, target)?;
            let subject_leaves = self.diplomacy.tributary_overlord(actor) == Some(target);
            if !subject_leaves && self.diplomacy.tributary_overlord(target) != Some(actor) {
                return Err(E::NotOverlord);
            }
            let (stability, trust, opinion) = if subject_leaves {
                let penalty = rules.break_stability.ok_or(E::TributaryUnavailable)?;
                let current = self.country(actor).ok_or(E::UnknownCountry)?.stability;
                if current
                    .checked_add(penalty)
                    .is_none_or(|n| n < MIN_STABILITY)
                {
                    return Err(E::TributaryUnavailable);
                }
                (
                    penalty,
                    rules.decline_trust.ok_or(E::TributaryUnavailable)?,
                    &rules.broke_free,
                )
            } else {
                (0, 0, &rules.abandoned)
            };
            // Use the general truce length and preserve longer existing truces.
            let months = rules
                .truce_years
                .and_then(|n| n.checked_mul(12))
                .ok_or(E::TributaryUnavailable)?;
            let until = date
                .checked_add_months(months)
                .ok_or(E::ReturnDateOutOfRange)?;
            return Ok(TributaryPlan::Break {
                subject_leaves,
                stability,
                trust,
                opinion: opinion.clone().ok_or(E::TributaryUnavailable)?,
                until,
            });
        }

        self.check_tributary_offer(actor, target, action, date, humans)?;
        if self
            .diplomacy
            .tributary_offers
            .iter()
            .any(|o| o.between(actor, target))
        {
            return Err(E::InvalidTributaryOffer);
        }
        // No AI roster means manual control. Never use acceptance scores for a human seat.
        if humans.is_none_or(|h| h.contains(&target)) {
            if action == A::OfferTributary && rules.decline_trust.is_none() {
                return Err(E::TributaryUnavailable);
            }
            let id = self
                .diplomacy
                .last_tributary_offer
                .checked_add(1)
                .ok_or(E::InvalidTributaryOffer)?;
            // Keep one invitation open for one diplomatic cooldown period.
            let months = rules
                .cooldown_months
                .filter(|m| *m > 0)
                .ok_or(E::TributaryUnavailable)?;
            let expires_on = date
                .checked_add_months(months)
                .ok_or(E::ReturnDateOutOfRange)?;
            return Ok(TributaryPlan::Pending(TributaryOffer {
                id,
                actor: actor.into(),
                target: target.into(),
                action,
                sent_on: date,
                expires_on,
            }));
        }
        let mut base = Money::ZERO;
        if action == A::OfferTributary {
            let dev: u64 = self
                .owned_land_provinces(target)
                .filter_map(|id| self.provinces[&id].development.total())
                .sum();
            base = rules
                .acceptance_per_dev
                .and_then(|rate| rate.checked_mul(Money::from(dev)))
                .ok_or(E::TributaryUnavailable)?;
            if self.celestial_emperor() == Some(actor) {
                base = base
                    .checked_add(Money::from(
                        rules.empire_factor.ok_or(E::TributaryUnavailable)?,
                    ))
                    .ok_or(E::TributaryUnavailable)?;
            }
        }
        Ok(TributaryPlan::Immediate {
            base: i32::try_from(base.round()).map_err(|_| E::TributaryUnavailable)?,
        })
    }

    fn change_tributary_trust(&mut self, owner: &str, subject: &str, delta: i32) {
        if delta != 0 {
            let value = self
                .diplomacy
                .tributary_trust
                .entry((owner.into(), subject.into()))
                .or_default();
            *value = value.saturating_add(delta);
        }
    }

    fn establish_tributary(&mut self, actor: &str, target: &str, action: A) {
        let (owner, subject) = parties(actor, target, action);
        self.establish_tributary_pair(owner, subject);
    }
    pub(in crate::world) fn establish_tributary_pair(&mut self, owner: &str, subject: &str) {
        self.diplomacy
            .tributary_overlords
            .insert(subject.into(), owner.into());
        self.prune_tributary_offers(None);
        for tag in [owner, subject] {
            self.change_log
                .country(D::DIPLOMACY | D::CELESTIAL | D::SCRIPT, tag);
        }
    }

    pub(super) fn commit_tributary(
        &mut self,
        actor: &str,
        target: &str,
        action: A,
        date: GameDate,
        plan: TributaryPlan,
        sink: Option<&mut EventSink>,
    ) {
        match plan {
            TributaryPlan::Pending(offer) => {
                self.diplomacy.last_tributary_offer = offer.id;
                self.diplomacy.tributary_offers.push(offer);
            }
            TributaryPlan::Immediate { .. } => self.establish_tributary(actor, target, action),
            TributaryPlan::Break {
                subject_leaves,
                stability,
                trust,
                mut opinion,
                until,
            } => {
                self.diplomacy
                    .tributary_overlords
                    .remove(if subject_leaves { actor } else { target });
                self.change_tributary_trust(target, actor, trust);
                let list = self
                    .diplomacy
                    .opinions
                    .entry((target.into(), actor.into()))
                    .or_default();
                if let Some(old) = list.iter_mut().find(|m| m.kind == opinion.kind) {
                    opinion.value_milli = opinion.stacked_value(old.value_milli);
                    *old = opinion;
                } else {
                    list.push(opinion);
                }
                if until > date
                    && self
                        .truce_between(actor, target)
                        .is_none_or(|old| old.until() < until)
                {
                    self.upsert_truce(actor, target, until);
                }
                if stability != 0 {
                    let country = self.country_mut(actor).expect("validated participant");
                    let from = country.stability;
                    let to = from + stability;
                    country.stability = to;
                    self.change_log.country(D::TREASURY | D::MODIFIERS, actor);
                    emit(sink, date, || EventKind::StabilityChanged {
                        country: actor.into(),
                        from,
                        to,
                    });
                }
                for tag in [actor, target] {
                    self.change_log.country(D::CELESTIAL | D::SCRIPT, tag);
                }
            }
        }
    }

    pub(crate) fn tributary_decline_trust(&self, offer: &TributaryOffer) -> Result<i32, E> {
        if offer.action == A::OfferTributary {
            self.script_catalog
                .tributary_rules
                .decline_trust
                .ok_or(E::TributaryUnavailable)
        } else {
            Ok(0)
        }
    }

    pub(crate) fn live_tributary_offer(
        &self,
        offer: &TributaryOffer,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> bool {
        offer.sent_on <= date
            && date < offer.expires_on
            && self
                .check_tributary_offer(&offer.actor, &offer.target, offer.action, date, humans)
                .is_ok()
    }

    pub(crate) fn tributary_exit(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Option<crate::query::TributaryExit> {
        let TributaryPlan::Break {
            subject_leaves,
            stability,
            trust,
            opinion,
            until,
        } = self
            .plan_tributary(actor, target, A::BreakTributary, date, None)
            .ok()?
        else {
            return None;
        };
        let until = self
            .truce_between(actor, target)
            .map_or(until, |old| old.until().max(until));
        let previous = self
            .diplomacy
            .opinion_modifiers(target, actor)
            .iter()
            .find(|m| m.kind == opinion.kind)
            .map_or(0, |m| m.value_milli);
        Some(crate::query::TributaryExit {
            subject_leaves,
            stability,
            trust,
            opinion_milli: opinion.stacked_value(previous) - previous,
            truce_until: (until > date).then_some(until),
        })
    }

    pub(crate) fn respond_tributary(
        &mut self,
        actor: &str,
        id: u64,
        accept: bool,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        let (index, offer) = self
            .diplomacy
            .tributary_offers
            .iter()
            .enumerate()
            .find(|(_, o)| {
                o.id == id && o.target == actor && o.sent_on <= date && date < o.expires_on
            })
            .ok_or(E::InvalidTributaryOffer)?;
        if humans.is_some_and(|h| !h.contains(&actor)) {
            return Err(E::InvalidTributaryOffer);
        }
        self.check_tributary_offer(&offer.actor, actor, offer.action, date, humans)?;
        let trust = if accept {
            0
        } else {
            self.tributary_decline_trust(offer)?
        };
        if accept {
            let offer = offer.clone();
            self.run_diplomatic_action_script(
                [&offer.actor, actor],
                offer.action.script_id(),
                (date, humans),
                sink,
                |world, _| {
                    world.diplomacy.tributary_offers.remove(index);
                    world.establish_tributary(&offer.actor, actor, offer.action);
                    Ok(())
                },
            )
        } else {
            let offer = self.diplomacy.tributary_offers.remove(index);
            self.change_tributary_trust(&offer.actor, actor, trust);
            self.change_log.country(D::DIPLOMACY, &offer.actor);
            self.change_log.country(D::DIPLOMACY, actor);
            Ok(())
        }
    }

    pub(super) fn prune_tributary_offers(&mut self, date: Option<GameDate>) {
        if self.diplomacy.tributary_offers.is_empty() {
            return;
        }
        let d = &mut *self.diplomacy;
        d.tributary_offers.retain(|o| {
            let (_, subject) = parties(&o.actor, &o.target, o.action);
            let keep = date.is_none_or(|now| now < o.expires_on)
                && [&o.actor, &o.target].into_iter().all(|tag| {
                    self.owned_land.contains_key(tag)
                        && !d.subjects.contains_key(tag)
                        && !d.tributary_overlords.contains_key(tag)
                })
                && !d.tributary_overlords.values().any(|t| t == subject);
            if !keep {
                self.change_log.country(D::DIPLOMACY, &o.actor);
                self.change_log.country(D::DIPLOMACY, &o.target);
            }
            keep
        });
    }
}
