// SPDX-License-Identifier: GPL-3.0-only

use super::{debate::evaluate_weight, *};
use crate::{
    AbsolutismAction, Command, EventSink, World,
    script::{Evaluator, ScopeContext, ScopeTarget},
};
use std::cmp::Reverse;

impl World {
    /// 月结已选出缺额所需、发展度最高的合格省份。主动授席不能比自动补席损失更多专制。
    pub(crate) fn assign_ai_parliament_seat(
        &mut self,
        tag: &str,
        province: u32,
        date: GameDate,
        humans: &[&str],
        sink: Option<&mut EventSink>,
    ) -> bool {
        let Ok(expected) = self.quote_parliament_seat(tag, province, date, Some(humans)) else {
            return false;
        };
        if expected.national_bribes_after
            || expected.seat_count >= expected.required_seats
            || self
                .absolutism_after_action(tag, AbsolutismAction::AutomaticSeatInParliament)
                .is_none_or(|n| {
                    i64::from(n)
                        > i64::from(expected.absolutism_milli) + expected.absolutism_delta_milli
                })
        {
            return false;
        }
        self.execute_with_seats(
            Command::AssignParliamentSeat {
                country: tag.into(),
                province,
                expected,
            },
            date,
            sink,
            Some(humans),
        )
        .is_ok()
    }

    pub(crate) fn manage_parliament(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: &[&str],
        mut sink: Option<&mut EventSink>,
    ) {
        let phase = &self.country(tag).unwrap().parliament().phase;
        if !matches!(
            phase,
            ParliamentPhase::Offered { .. } | ParliamentPhase::Debating { .. }
        ) || self
            .ordinary_parliament_status(tag, date, Some(humans))
            .is_err()
        {
            return;
        }
        if let ParliamentPhase::Offered { issues, .. } = phase {
            let Some((_, _, expected)) = issues
                .iter()
                .filter_map(|id| self.score_issue(tag, id, date, humans))
                .max_by_key(|(score, id, _)| (*score, Reverse(*id)))
            else {
                return;
            };
            let command = Command::StartParliamentDebate {
                country: tag.into(),
                issue_id: expected.issue_id.clone(),
                expected,
            };
            if self
                .execute_with_seats(command, date, sink.as_deref_mut(), Some(humans))
                .is_err()
            {
                return;
            }
        }
        // 开题后才有真实逐席报价。每轮至多支付一次，次月按当时的持有者、票面和余额重算。
        if let Some(expected) = self.best_concession(tag, date, humans) {
            let command = Command::ConcedeParliamentSeat {
                country: tag.into(),
                province: expected.province,
                bribe_id: expected.bribe_id.clone(),
                expected,
            };
            let _ = self.execute_with_seats(command, date, sink, Some(humans));
        }
    }

    fn issue_preference(
        &self,
        tag: &str,
        id: &str,
        date: GameDate,
        humans: &[&str],
    ) -> Option<Money> {
        let script = &self
            .script_catalog()
            .parliament_rules
            .issues
            .get(id)?
            .script;
        evaluate_weight(
            Evaluator::new(self, date, Some(humans)),
            &ScopeContext::country(tag),
            script.ai_will_do.as_ref(),
        )
        .ok()
    }

    fn score_issue<'a>(
        &self,
        tag: &str,
        id: &'a str,
        date: GameDate,
        humans: &[&str],
    ) -> Option<(Money, &'a str, ParliamentIssueQuote)> {
        let preference = self.issue_preference(tag, id, date, humans)?;
        let (mut preview, choices, quote) = self
            .preview_parliament_issue(tag, id, date, Some(humans))
            .ok()?;
        // 在预演世界仍处于辩论期时取得各席可行的价格和意愿。不可支付的选项仍占抽取权重。
        let mut offers = Vec::new();
        for (province, options) in choices {
            let mut total = Money::ZERO;
            let mut bids = Vec::new();
            for (bribe, weight) in options {
                total = total.checked_add(weight)?;
                let price = preview
                    .bribe_terms(tag, province, &bribe, date, Some(humans))
                    .ok()?;
                if let Some(bid) = preview.concession_bid(&price, humans) {
                    bids.push((weight, bid));
                }
            }
            if !bids.is_empty() {
                offers.push((total, bids));
            }
        }
        // 复用开题副本预演通过，避免为每个候选再复制一次世界。
        let passage = preview
            .prepare_parliament_passage(tag, date, Some(humans), None)
            .ok()?;
        let stakes = self.debate_stakes(&passage, quote.seat_count)?;
        // 本轮只预算一席，按各类让步的抽取权重估算净收益，不预知实际票面。
        let mut best = Money::ZERO;
        for (total, bids) in offers {
            let mut sum = Money::ZERO;
            for (weight, bid) in bids {
                if let Some(net) = bid.value(stakes.per_vote) {
                    sum = sum.checked_add(weight.checked_mul(net.min(stakes.per_vote))?)?;
                }
            }
            best = best.max(sum.checked_div(total)?);
        }
        let backing = quote.backing_pct / Money::from(100);
        let value = backing * stakes.gain + (Money::ONE - backing) * (best - stakes.loss);
        (value > Money::ZERO).then_some((value.checked_mul(preference)?, id, quote))
    }

    fn best_concession(
        &self,
        tag: &str,
        date: GameDate,
        humans: &[&str],
    ) -> Option<ParliamentBribeQuote> {
        let ParliamentPhase::Debating {
            issue_id, votes, ..
        } = &self.country(tag)?.parliament().phase
        else {
            return None;
        };
        let (yes, no) = parliament_vote_weights(votes);
        if yes > no
            || !votes
                .values()
                .any(|v| matches!(v, SeatVote::Opposed { bribe_id: Some(_) }))
        {
            return None;
        }
        self.issue_preference(tag, issue_id, date, humans)?;
        let passage = self
            .project_parliament_passage(tag, date, Some(humans))
            .ok()?;
        let stakes = self.debate_stakes(&passage, votes.len())?;
        votes
            .iter()
            .filter_map(|(&province, vote)| {
                let SeatVote::Opposed { bribe_id: Some(id) } = vote else {
                    return None;
                };
                let quote = self
                    .quote_parliament_bribe(tag, province, id, date, Some(humans))
                    .ok()?;
                let net = self
                    .concession_bid(&quote, humans)?
                    .value(stakes.per_vote)?;
                Some((net, Reverse(province), quote))
            })
            .max_by_key(|(net, id, _)| (*net, *id))
            .map(|(_, _, quote)| quote)
    }

    fn concession_bid(&self, quote: &ParliamentBribeQuote, humans: &[&str]) -> Option<Bid> {
        let tag = &quote.country;
        let mut scope = ScopeContext::country(tag);
        scope.from = ScopeTarget::Province(quote.province);
        let script = &self
            .script_catalog()
            .parliament_rules
            .bribes
            .get(&quote.bribe_id)?
            .script;
        let willingness = evaluate_weight(
            Evaluator::new(self, quote.date, Some(humans)),
            &scope,
            script.ai_will_do.as_ref(),
        )
        .ok()?;
        let cost = quote
            .balance_before_milli
            .checked_sub(quote.balance_after_milli)?;
        // 保留至少半数存量，且不挪用已能支付的下一层改革费用。
        if quote.balance_after_milli < cost
            || matches!(quote.payment, ParliamentPayment::ReformProgress { .. })
                && self
                    .quote_government_next_tier(tag, quote.date)
                    .is_some_and(|tier| {
                        tier.affordable
                            && tier
                                .cost_milli
                                .is_some_and(|n| n > quote.balance_after_milli)
                    })
        {
            return None;
        }
        Some(Bid {
            cost: Money::from(cost),
            willingness,
        })
    }

    fn debate_stakes(&self, passage: &ParliamentPassage, seats: usize) -> Option<Stakes> {
        // 使用当前上限下实际可得的千分点作为同尺度效用，不预支持续修正。
        let gain = match ParliamentReward::try_from(&passage.actual_reward).ok()? {
            ParliamentReward::DipPower { amount } => i64::from(amount) * 1000,
            ParliamentReward::ReformProgress { milli } => milli,
            ParliamentReward::EstateLoyalty { milli, .. } => i64::from(milli),
        };
        if gain <= 0 {
            return None;
        }
        let gain = Money::from(gain);
        let loss = -Money::from(
            self.script_catalog()
                .parliament_rules
                .params
                .failure_prestige_milli?,
        );
        let per_vote = (gain + loss).checked_div(Money::from(seats))?;
        Some(Stakes {
            gain,
            loss,
            per_vote,
        })
    }
}

struct Stakes {
    gain: Money,
    loss: Money,
    per_vote: Money,
}

struct Bid {
    cost: Money,
    willingness: Money,
}

impl Bid {
    fn value(&self, per_vote: Money) -> Option<Money> {
        let net = per_vote - self.cost;
        if net <= Money::ZERO {
            return None;
        }
        net.checked_mul(self.willingness)
    }
}
