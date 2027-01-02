// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::{
    DiplomacyError, DiplomatTask, DirtyDomains, EventSink, GameDate, Money, World,
    espionage::CovertScript,
    script::{EffectStmt, Evaluator, ScopeContext, ScopeTarget, ScriptedDiplomaticAction},
};

impl CovertScript {
    /// Returns whether a declaration with this script ID in the covert category uses espionage costs.
    pub fn handles_action(id: &str) -> bool {
        matches!(
            id,
            "fabricate_ottoman_invasion_cb"
                | "fabricate_tributary_cb"
                | "steal_modern_ideas"
                | "fabricate_spread_the_true_faith_cb"
                | "send_royal_ambassador"
        )
    }
}

/// Presentation and authority result for a content-defined diplomatic action.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptedActionQuote {
    pub id: String,
    pub category: String,
    pub visible: bool,
    pub allowed: bool,
    /// Why the action is blocked, or why an eligible request will be declined by the AI.
    pub reason: Option<String>,
    pub require_acceptance: bool,
    /// Whether the acting country's script allows AI initiation.
    pub ai_will_do: bool,
    pub score: Option<Money>,
    pub factors: Vec<(String, Money)>,
}

struct ScriptedOrder<'a> {
    rule: &'a ScriptedDiplomaticAction,
    dispatch: Option<(usize, DiplomatTask)>,
    ai_accepts: Option<bool>,
}

fn context(actor: &str, target: &str) -> ScopeContext {
    let mut context = ScopeContext::country(actor);
    context.from = ScopeTarget::Country(target.into());
    context
}

impl World {
    /// Quotes visibility, eligibility and recipient AI reasons at `date`, using actor as ROOT and target as FROM.
    /// When `humans` is absent, control is manual and no recipient AI score is calculated.
    pub fn quote_scripted_action(
        &self,
        actor: &str,
        target: &str,
        id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> ScriptedActionQuote {
        let mut quote = ScriptedActionQuote {
            id: id.into(),
            ..Default::default()
        };
        match self.evaluate_scripted_action((actor, target, id), date, humans, false, &mut quote) {
            Ok(order) => {
                // A human reply has no selected branch until the invitation is answered.
                if let Some(accepted) = order
                    .ai_accepts
                    .or_else(|| (!order.rule.require_acceptance).then_some(true))
                    && let Err(error) = self.scripted_choice_candidate(
                        (actor, target, id),
                        date,
                        humans,
                        accepted,
                        order.dispatch,
                    )
                {
                    quote.reason = Some(error.error_code().into());
                    return quote;
                }
                quote.allowed = true;
                if order.ai_accepts == Some(false) {
                    quote.reason = Some(DiplomacyError::Refused.error_code().into());
                }
            }
            Err(error) => quote.reason = Some(error.error_code().into()),
        }
        quote
    }

    fn evaluate_scripted_action<'a>(
        &'a self,
        (actor, target, id): (&str, &str, &str),
        date: GameDate,
        humans: Option<&[&str]>,
        dispatched: bool,
        quote: &mut ScriptedActionQuote,
    ) -> Result<ScriptedOrder<'a>, DiplomacyError> {
        use DiplomacyError as E;
        let rule = self
            .script_catalog
            .scripted_diplomatic_actions
            .get(id)
            .filter(|rule| rule.category != "covert" || !CovertScript::handles_action(id))
            .ok_or(E::ScriptRequirements)?;
        quote.category.clone_from(&rule.category);
        quote.require_acceptance = rule.require_acceptance;
        if [actor, target]
            .into_iter()
            .any(|tag| tag == crate::REBEL_TAG || self.country(tag).is_none())
        {
            return Err(E::UnknownCountry);
        }
        if actor == target {
            return Err(E::SameCountry);
        }
        let scope = context(actor, target);
        let evaluator = Evaluator::new(self, date, humans);
        quote.visible = evaluator.eval_bool(&scope, &rule.is_visible);
        if !quote.visible || !evaluator.eval_bool(&scope, &rule.is_allowed) {
            return Err(E::ScriptRequirements);
        }
        quote.ai_will_do = evaluator.eval_bool(&scope, &rule.ai_will_do);
        let dispatch =
            if dispatched {
                None
            } else {
                if rule.require_acceptance && self.has_diplomatic_offer(actor, target, |kind|
                matches!(kind, crate::DiplomaticOfferKind::Scripted(name) if name == id))
            {
                return Err(E::PendingOffer);
            }
                let slot = self
                    .diplomacy
                    .diplomat_pool(actor)
                    .available_slot(date, self.diplomat_capacity(actor))
                    .ok_or(E::NoDiplomat)?;
                let arrives_on = self
                    .diplomat_return_date(actor, target, date)
                    .ok_or(E::ReturnDateOutOfRange)?;
                Some((slot, DiplomatTask::Returning { arrives_on }))
            };
        let ai_accepts = if !dispatched && rule.require_acceptance && evaluator.is_ai(target) {
            let mut total = Money::ZERO;
            let mut factors = Vec::new();
            for entry in &rule.ai_acceptance {
                let score = self
                    .diplomatic_score(actor, target, &entry.score, date, humans)
                    .ok_or(E::ScriptRequirements)?;
                total = total.checked_add(score).ok_or(E::ScriptRequirements)?;
                if score != Money::ZERO {
                    factors.push((entry.name.clone(), score));
                }
            }
            quote.score = Some(total);
            quote.factors = factors;
            Some(self.yesman_enabled() || total > Money::ZERO)
        } else {
            None
        };

        Ok(ScriptedOrder {
            rule,
            dispatch,
            ai_accepts,
        })
    }

    pub(crate) fn issue_scripted_action(
        &mut self,
        (actor, target): (&str, &str),
        id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        players: &[&str],
        sink: Option<&mut EventSink>,
    ) -> Result<(), DiplomacyError> {
        let known = self.visibility_for(Some(actor));
        if !self.is_playable_country(actor)
            || !self
                .owned_land_provinces(target)
                .any(|p| known.get(p as usize).is_some_and(|v| *v > 0))
        {
            return Err(DiplomacyError::UnknownCountry);
        }
        let request = players.contains(&target) || humans.is_some_and(|h| h.contains(&target));
        self.run_scripted_choice((actor, target, id), date, humans, sink, request, None)
    }

    pub(super) fn answer_scripted_action(
        &mut self,
        (actor, target): (&str, &str),
        id: &str,
        accept: bool,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), DiplomacyError> {
        self.run_scripted_choice((actor, target, id), date, humans, sink, false, Some(accept))
    }

    /// Resolves a trusted command and rechecks the current eligibility and diplomat slot.
    /// For a human target, the caller must have verified the reply to a pending invitation.
    /// The selected effects, diplomat trip and resulting events commit together, including on decline.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_scripted_action(
        &mut self,
        actor: &str,
        target: &str,
        id: &str,
        accepted: bool,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), DiplomacyError> {
        let parties = (actor, target, id);
        let order = self.evaluate_scripted_action(
            parties,
            date,
            humans,
            false,
            &mut ScriptedActionQuote::default(),
        )?;
        let accepted = !order.rule.require_acceptance || order.ai_accepts.unwrap_or(accepted);
        let dispatch = order.dispatch;
        self.commit_scripted_choice(parties, date, humans, sink, accepted, dispatch)?;
        self.reconcile_spy_targets(date);
        Ok(())
    }

    fn run_scripted_choice(
        &mut self,
        parties: (&str, &str, &str),
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
        request: bool,
        reply: Option<bool>,
    ) -> Result<(), DiplomacyError> {
        let (actor, target, id) = parties;
        let order = match self.evaluate_scripted_action(
            parties,
            date,
            humans,
            reply.is_some(),
            &mut ScriptedActionQuote::default(),
        ) {
            Ok(order) => order,
            // 失效的提案只允许关闭，不运行已经不适用的拒绝效果。
            Err(_) if reply == Some(false) => return Ok(()),
            Err(err) => return Err(err),
        };
        if request && order.rule.require_acceptance {
            let trip = order.dispatch.ok_or(DiplomacyError::NoDiplomat)?;
            return self.send_diplomatic_offer(
                actor,
                target,
                crate::DiplomaticOfferKind::Scripted(id.into()),
                date,
                trip,
            );
        }
        let accepted = !order.rule.require_acceptance || reply.or(order.ai_accepts).unwrap_or(true);
        let dispatch = order.dispatch;
        self.commit_scripted_choice(parties, date, humans, sink, accepted, dispatch)
    }

    fn commit_scripted_choice(
        &mut self,
        (actor, target, id): (&str, &str, &str),
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
        accepted: bool,
        dispatch: Option<(usize, DiplomatTask)>,
    ) -> Result<(), DiplomacyError> {
        let (candidate, mut staged) =
            self.scripted_choice_candidate((actor, target, id), date, humans, accepted, dispatch)?;
        *self = candidate;
        if let Some(sink) = sink {
            for event in staged.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(())
    }
    fn scripted_choice_candidate(
        &self,
        (actor, target, id): (&str, &str, &str),
        date: GameDate,
        humans: Option<&[&str]>,
        accepted: bool,
        dispatch: Option<(usize, DiplomatTask)>,
    ) -> Result<(Self, EventSink), DiplomacyError> {
        let rule = &self.script_catalog.scripted_diplomatic_actions[id];
        let effects: &[EffectStmt] = if accepted {
            &rule.on_accept
        } else {
            &rule.on_decline
        };
        let mut candidate = self.clone();
        let mut staged = EventSink::for_commit();
        if let Some((slot, task)) = dispatch {
            candidate
                .diplomacy
                .diplomats
                .entry(actor.into())
                .or_default()
                .assign(slot, task);
        }
        candidate.change_log.country(DirtyDomains::DIPLOMACY, actor);
        candidate
            .diplomatic_script_effects(
                &mut context(actor, target),
                effects,
                date,
                humans,
                Some(&mut staged),
            )
            .map_err(DiplomacyError::ScriptEffect)?;
        Ok((candidate, staged))
    }
}
