// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    GameDate, ModifierKey, ParliamentBlock as Block, ParliamentPhase, ParliamentState,
    ParliamentStatus, SeatVote, World,
    script::{EffectStmt, Evaluator, ScopeContext, ScopeRef, ScopeTarget, TriBool},
};
use std::collections::BTreeSet;
mod seats;
pub use seats::SeatPlan;

// A conditional write is harmless only when its guard is demonstrably false.
fn inactive(evaluator: &Evaluator<'_>, scope: &ScopeContext, body: &[EffectStmt]) -> bool {
    body.iter().all(|stmt| match stmt {
        EffectStmt::If {
            branches,
            otherwise,
        } => {
            otherwise.is_empty()
                && !branches.is_empty()
                && branches
                    .iter()
                    .all(|(condition, _)| evaluator.eval_tri(scope, condition) == TriBool::False)
        }
        EffectStmt::Scope(ScopeRef::Owner, nested) => scope
            .resolve(evaluator.world, &ScopeRef::Owner)
            .and_then(|owner| scope.enter(owner))
            .is_some_and(|owner| inactive(evaluator, &owner, nested)),
        _ => false,
    })
}

impl World {
    pub fn ordinary_parliament_status(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> ParliamentStatus {
        if tag == crate::REBEL_TAG || self.owned_land_provinces(tag).next().is_none() {
            return Err(Block::Ineligible);
        }
        if !self
            .government_flag_with_humans(tag, "has_parliament", date, humans)
            .ok_or(Block::Unknown)?
        {
            return Err(Block::Ineligible);
        }
        if self.diplomacy.subjects.contains_key(tag) {
            return Err(Block::Subject);
        }
        let government = self.government(tag).ok_or(Block::Unknown)?;
        let rules = &self.script_catalog.parliament_rules;
        if self
            .government_flag_with_humans(tag, "revolutionary", date, humans)
            .ok_or(Block::Unknown)?
            || self.government_reform_layers(government).iter().any(|r| {
                r.effective_states_general_mechanic() || rules.special_sources.contains_key(&r.id)
            })
        {
            return Err(Block::UnsupportedSpecial);
        }
        if rules
            .support
            .gaps
            .iter()
            .any(|gap| gap.path == "seat_in_parliament" || gap.key == "has_reached_seat_threshold")
            || rules.seat_modifiers.iter().any(|entry| {
                !matches!(
                    entry.linked,
                    Some((
                        ModifierKey::LocalManpowerModifier
                            | ModifierKey::LocalSailorsModifier
                            | ModifierKey::LocalTaxModifier
                            | ModifierKey::LocalProductionEfficiency,
                        _
                    ))
                )
            })
        {
            return Err(Block::Unknown);
        }
        // A government mechanic is relevant when a loaded parliamentary hook reads it.
        for id in &rules.hook_mechanics {
            if self
                .has_government_mechanic_at(tag, id, date, humans)
                .ok_or(Block::Unknown)?
            {
                return Err(Block::UnsupportedSpecial);
            }
        }
        Ok(())
    }

    pub(super) fn validate_parliament_seat(
        &self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> ParliamentStatus {
        let capital = self
            .country(tag)
            .and_then(|c| c.capital)
            .ok_or(Block::InvalidSeat)?;
        let continent = |p| {
            self.script_geography
                .get(&p)
                .and_then(|g| g.continent.as_ref())
        };
        if !self.owned_core(tag, id)
            || continent(id).is_none()
            || continent(capital) != continent(id)
        {
            return Err(Block::InvalidSeat);
        }
        let scope = ScopeContext::new(ScopeTarget::Province(id));
        let evaluator = Evaluator::new(self, date, None);
        for (name, hooks) in &self.script_catalog.parliament_rules.hooks {
            if name.starts_with("on_parliament_seat_")
                && hooks
                    .iter()
                    .any(|h| !inactive(&evaluator, &scope, &h.effect))
            {
                return Err(Block::UnsupportedSpecial);
            }
        }
        Ok(())
    }

    pub fn validate_parliament_state_at(
        &self,
        tag: &str,
        state: &ParliamentState,
        date: GameDate,
    ) -> ParliamentStatus {
        use ParliamentPhase::*;
        if u64::MAX - state.revision <= state.seats.len() as u64
            || (state.revision == 0 && state.phase != Idle)
        {
            return Err(Block::InvalidRevision);
        }
        if state.seats.is_empty() {
            return if state.phase == Idle {
                Ok(())
            } else {
                Err(Block::InvalidSeat)
            };
        }
        self.ordinary_parliament_status(tag, date, None)?;
        for &id in &state.seats {
            self.validate_parliament_seat(tag, id, date)?;
        }
        let rules = &self.script_catalog.parliament_rules;
        // Debate-only hooks do not invalidate an idle seat. Reset has no supported action.
        if matches!(state.phase, Offered { .. } | Debating { .. }) {
            let evaluator = Evaluator::new(self, date, None);
            let scope = ScopeContext::country(tag);
            for (name, hooks) in &rules.hooks {
                if matches!(
                    name.as_str(),
                    "on_parliament_debate_succeeded" | "on_parliament_debate_failed"
                ) && hooks
                    .iter()
                    .any(|h| !inactive(&evaluator, &scope, &h.effect))
                {
                    return Err(Block::UnsupportedSpecial);
                }
            }
        }
        let check_issue = |id: &str| {
            let issue = rules.issues.get(id).ok_or(Block::InvalidIssue)?;
            if !issue.script.support.structural_candidate
                || issue.effect_duration.is_some()
                || issue.backing_percentage.is_some()
                || issue.scale_estate_influence.is_some()
                || issue.script.support.gaps.iter().any(|gap| {
                    matches!(
                        gap.code,
                        crate::ParliamentGapCode::MissingReference
                            | crate::ParliamentGapCode::UnsupportedModifier
                            | crate::ParliamentGapCode::InvalidParameter
                    )
                })
                || (!matches!(state.phase, Enacted { .. })
                    && Evaluator::new(self, date, None)
                        .eval_tri(&ScopeContext::country(tag), &issue.allow)
                        != TriBool::True)
            {
                return Err(Block::InvalidIssue);
            }
            Ok(())
        };
        let end = |start: GameDate, years: Option<u32>| {
            if start > date {
                return Err(Block::InvalidDate);
            }
            years
                .and_then(|y| y.checked_mul(12))
                .and_then(|m| start.checked_add_months(m))
                .ok_or(Block::InvalidDate)
        };
        match &state.phase {
            Idle => {}
            Offered { drawn_on, issues } => {
                if *drawn_on > date {
                    return Err(Block::InvalidDate);
                }
                let base = rules
                    .params
                    .issue_base
                    .or(rules.params.issue_count)
                    .ok_or(Block::InvalidIssue)?;
                let extra = self.country_flat(tag, ModifierKey::NumOfParliamentIssues);
                let limit = usize::try_from(
                    extra
                        .checked_add(crate::Money::from(base))
                        .ok_or(Block::InvalidIssue)?,
                )
                .map_err(|_| Block::InvalidIssue)?;
                if issues.is_empty()
                    || issues.len() > limit
                    || issues.iter().collect::<BTreeSet<_>>().len() != issues.len()
                {
                    return Err(Block::InvalidIssue);
                }
                for id in issues {
                    check_issue(id)?;
                }
            }
            Debating {
                issue_id,
                started_on,
                votes,
            } => {
                check_issue(issue_id)?;
                end(*started_on, rules.params.debate_years)?;
                if !votes.keys().eq(state.seats.iter()) {
                    return Err(Block::InvalidVote);
                }
                for vote in votes.values() {
                    if let SeatVote::Opposed { bribe_id: Some(id) } = vote
                        && !rules
                            .bribes
                            .get(id)
                            .is_some_and(|b| b.script.support.structural_candidate)
                    {
                        return Err(Block::InvalidVote);
                    }
                }
            }
            Enacted {
                issue_id,
                passed_on,
                until,
            } => {
                check_issue(issue_id)?;
                if *until != end(*passed_on, rules.params.effect_years)? || date >= *until {
                    return Err(Block::InvalidDate);
                }
            }
        }
        Ok(())
    }
}
