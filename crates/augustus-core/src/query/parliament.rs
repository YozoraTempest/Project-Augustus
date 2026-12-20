// SPDX-License-Identifier: GPL-3.0-only

//! 本国议会只读投影。声明中的结构候选和支付分支不能充当已抽议题或单席报价。

use super::{QueryError, View};
use crate::{
    DebateBlock, GameDate, Money, ParliamentBlock, ParliamentBribeQuote, ParliamentIssueQuote,
    ParliamentModifier, ParliamentPayment, ParliamentPhase, ParliamentReward, SeatExpectation,
    SeatVote, parliament_vote_weights,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 普通议会资格由政府和外交规则裁决，与单个动作的可用性分开。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParliamentEligibility {
    Ordinary,
    Ineligible,
    Unknown,
    Subject,
    UnsupportedSpecial,
    InvalidState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParliamentPhaseView {
    Idle,
    Offered {
        drawn_on: GameDate,
        /// 保留已抽取的顺序，不能从声明目录重新枚举。
        issues: Vec<String>,
    },
    Debating {
        issue_id: String,
        started_on: GameDate,
        backing_count: usize,
        /// 反对票只记录抽定的让步标识，不承诺当前可付款。
        votes: BTreeMap<u32, SeatVote>,
    },
    Enacted {
        issue_id: String,
        passed_on: GameDate,
        /// 排他截止日，直接使用保存的日期。
        until: GameDate,
        /// 通过后持续的声明修正，不含通过当日的一次性写入。
        modifiers: Vec<ParliamentModifier>,
    },
}

/// 普通辩论的声明参数。缺失或无法解析的参数保留为空，百分数取值范围为 0 到 100。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentDebateRulesView {
    pub backing_pct: Option<Money>,
    pub debate_years: Option<u32>,
    /// 达到最短辩论期后的月度结束概率，与议题的通过概率分开。
    pub decision_pct: Option<Money>,
    pub effect_years: Option<u32>,
    pub failure_prestige_milli: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentSeatPlanView {
    pub required_seats: u32,
    pub missing_seats: u32,
    pub eligible: Vec<u32>,
    pub assignable: Vec<u32>,
}

/// 单省按需读取，避免在总览里为每个省份重复传输整份提交凭据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentSeatQuoteView {
    pub country: String,
    pub as_of: GameDate,
    pub revision: u64,
    pub province: u32,
    pub read_only: bool,
    pub can_submit: bool,
    pub error_code: Option<String>,
    pub absolutism_milli: Option<u32>,
    pub absolutism_delta_milli: Option<i64>,
    pub national_bribes_after: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<SeatExpectation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentIssuePreview {
    pub earliest: GameDate,
    pub effect_years: u32,
    pub reward: ParliamentReward,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentIssueView {
    pub issue_id: String,
    pub modifiers: Vec<ParliamentModifier>,
    pub preview: Option<ParliamentIssuePreview>,
    pub error_code: Option<String>,
    pub can_submit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<ParliamentIssueQuote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentBribePreview {
    pub halved: bool,
    pub expensive: bool,
    pub payment: ParliamentPayment,
    pub threshold_milli: i64,
    pub balance_before_milli: i64,
    pub balance_after_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentBribeView {
    pub bribe_id: String,
    pub preview: Option<ParliamentBribePreview>,
    pub error_code: Option<String>,
    pub can_submit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<ParliamentBribeQuote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentPassageView {
    pub reward: ParliamentReward,
    pub actual_reward: ParliamentReward,
    pub until: GameDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentDebateView {
    pub earliest: Option<GameDate>,
    /// 当前票型在发生表决时的通过百分比；月度结束率见 debate_rules。
    pub pass_pct: Option<Money>,
    pub modifiers: Vec<ParliamentModifier>,
    /// 以查询日为假设通过日的推演，实际生效期限由 Enacted 给出。
    pub if_passed_today: Option<ParliamentPassageView>,
    pub passage_error: Option<String>,
    /// 仅列出在途反对票实际抽中的让步，按省号索引。
    pub bribes: BTreeMap<u32, ParliamentBribeView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParliamentView {
    pub country: String,
    pub as_of: GameDate,
    pub revision: u64,
    pub read_only: bool,
    /// 仅表示席位的提交权限，各动作能否执行由对应报价决定。
    pub can_submit: bool,
    /// 有效政府层的三态能力，不能单独据此认定普通议会资格。
    pub has_parliament: Option<bool>,
    pub eligibility: ParliamentEligibility,
    pub seats: Vec<u32>,
    pub seat_count: u32,
    pub national_bribes_required: bool,
    /// 无法授席时保留阻断原因，不能把缺少规则误报为零缺额。
    pub seat_plan: Option<ParliamentSeatPlanView>,
    pub seat_plan_error: Option<String>,
    pub phase: ParliamentPhaseView,
    pub issue_quotes: Vec<ParliamentIssueView>,
    pub debate: Option<ParliamentDebateView>,
    pub reform_progress_milli: i64,
    pub prestige_milli: i32,
    pub debate_rules: ParliamentDebateRulesView,
}

impl View<'_> {
    pub(super) fn parliament_seat_quote(
        &self,
        province: u32,
    ) -> Result<ParliamentSeatQuoteView, QueryError> {
        let tag = self.actor()?;
        let country = self.world.country(tag).ok_or(QueryError::NoCountry)?;
        let read_only = self.viewer.observer();
        let quote = self
            .world
            .quote_parliament_seat(tag, province, self.date, self.humans);
        let preview = quote.as_ref().ok();
        Ok(ParliamentSeatQuoteView {
            country: tag.into(),
            as_of: self.date,
            revision: country.parliament().revision,
            province,
            read_only,
            can_submit: !read_only && quote.is_ok(),
            error_code: quote.as_ref().err().map(|e| e.error_code().into()),
            absolutism_milli: preview.map(|q| q.absolutism_milli),
            absolutism_delta_milli: preview.map(|q| q.absolutism_delta_milli),
            national_bribes_after: preview.map(|q| q.national_bribes_after),
            expected: quote.ok().filter(|_| !read_only),
        })
    }

    fn issue_view(&self, tag: &str, issue_id: &str) -> ParliamentIssueView {
        let quote = self
            .world
            .quote_parliament_issue(tag, issue_id, self.date, self.humans);
        let preview = quote.as_ref().ok().map(|q| ParliamentIssuePreview {
            earliest: q.earliest,
            effect_years: q.effect_years,
            reward: q.reward.clone(),
        });
        ParliamentIssueView {
            issue_id: issue_id.into(),
            modifiers: self.issue_modifiers(issue_id),
            preview,
            error_code: quote.as_ref().err().map(|e| e.error_code().into()),
            can_submit: !self.viewer.observer() && quote.is_ok(),
            expected: quote.ok().filter(|_| !self.viewer.observer()),
        }
    }

    fn issue_modifiers(&self, issue_id: &str) -> Vec<ParliamentModifier> {
        self.world
            .script_catalog()
            .parliament_rules
            .issues
            .get(issue_id)
            .map(|issue| issue.modifier.clone())
            .unwrap_or_default()
    }

    fn bribe_view(&self, tag: &str, province: u32, bribe_id: &str) -> ParliamentBribeView {
        let quote =
            self.world
                .quote_parliament_bribe(tag, province, bribe_id, self.date, self.humans);
        let preview = quote.as_ref().ok().map(|q| ParliamentBribePreview {
            halved: q.halved,
            expensive: q.expensive,
            payment: q.payment,
            threshold_milli: q.threshold_milli,
            balance_before_milli: q.balance_before_milli,
            balance_after_milli: q.balance_after_milli,
        });
        ParliamentBribeView {
            bribe_id: bribe_id.into(),
            preview,
            error_code: quote.as_ref().err().map(|e| e.error_code().into()),
            can_submit: !self.viewer.observer() && quote.is_ok(),
            expected: quote.ok().filter(|_| !self.viewer.observer()),
        }
    }

    fn passage_preview(&self, tag: &str) -> Result<ParliamentPassageView, DebateBlock> {
        let p = self
            .world
            .project_parliament_passage(tag, self.date, self.humans)?;
        Ok(ParliamentPassageView {
            reward: ParliamentReward::try_from(&p.reward)?,
            actual_reward: ParliamentReward::try_from(&p.actual_reward)?,
            until: p.until,
        })
    }

    pub(super) fn parliament(&self) -> Result<ParliamentView, QueryError> {
        let tag = self.actor()?;
        let country = self.world.country(tag).ok_or(QueryError::NoCountry)?;
        let state = country.parliament();
        let rules = &self.world.script_catalog().parliament_rules;
        let params = &rules.params;
        let seat_count =
            u32::try_from(state.seats.len()).map_err(|_| QueryError::UnavailableTarget)?;
        let plan = self
            .world
            .parliament_seat_candidates(tag, self.date, self.humans);
        let read_only = self.viewer.observer();
        let eligibility = match self
            .world
            .ordinary_parliament_status(tag, self.date, self.humans)
        {
            Ok(()) => ParliamentEligibility::Ordinary,
            Err(ParliamentBlock::Ineligible) => ParliamentEligibility::Ineligible,
            Err(ParliamentBlock::Unknown) => ParliamentEligibility::Unknown,
            Err(ParliamentBlock::Subject) => ParliamentEligibility::Subject,
            Err(ParliamentBlock::UnsupportedSpecial) => ParliamentEligibility::UnsupportedSpecial,
            Err(
                ParliamentBlock::InvalidRevision
                | ParliamentBlock::InvalidSeat
                | ParliamentBlock::InvalidIssue
                | ParliamentBlock::InvalidVote
                | ParliamentBlock::InvalidDate,
            ) => ParliamentEligibility::InvalidState,
        };
        let mut issue_quotes = Vec::new();
        let mut debate = None;
        let phase = match &state.phase {
            ParliamentPhase::Idle => ParliamentPhaseView::Idle,
            ParliamentPhase::Offered { drawn_on, issues } => {
                issue_quotes = issues.iter().map(|id| self.issue_view(tag, id)).collect();
                ParliamentPhaseView::Offered {
                    drawn_on: *drawn_on,
                    issues: issues.clone(),
                }
            }
            ParliamentPhase::Debating {
                issue_id,
                started_on,
                votes,
            } => {
                let (backing_count, opposed) = parliament_vote_weights(votes);
                let passage = self.passage_preview(tag);
                let bribes = votes
                    .iter()
                    .filter_map(|(&province, vote)| match vote {
                        SeatVote::Opposed { bribe_id: Some(id) } => {
                            Some((province, self.bribe_view(tag, province, id)))
                        }
                        _ => None,
                    })
                    .collect();
                debate = Some(ParliamentDebateView {
                    earliest: params.earliest_decision(*started_on).ok(),
                    pass_pct: (Money::from(backing_count) * Money::from(100))
                        .checked_div(Money::from(backing_count + opposed)),
                    modifiers: self.issue_modifiers(issue_id),
                    passage_error: passage.as_ref().err().map(|e| e.error_code().into()),
                    if_passed_today: passage.ok(),
                    bribes,
                });
                ParliamentPhaseView::Debating {
                    issue_id: issue_id.clone(),
                    started_on: *started_on,
                    backing_count,
                    votes: votes.clone(),
                }
            }
            ParliamentPhase::Enacted {
                issue_id,
                passed_on,
                until,
            } if *passed_on <= self.date && self.date < *until => {
                let issue = rules
                    .issues
                    .get(issue_id)
                    .ok_or(QueryError::UnavailableTarget)?;
                ParliamentPhaseView::Enacted {
                    issue_id: issue_id.clone(),
                    passed_on: *passed_on,
                    until: *until,
                    modifiers: issue.modifier.clone(),
                }
            }
            ParliamentPhase::Enacted { .. } => ParliamentPhaseView::Idle,
        };
        Ok(ParliamentView {
            country: tag.to_owned(),
            as_of: self.date,
            revision: state.revision,
            eligibility,
            seats: state.seats.iter().copied().collect(),
            seat_count,
            national_bribes_required: params.national_bribes_required(seat_count),
            seat_plan_error: plan.as_ref().err().map(|e| e.error_code().into()),
            seat_plan: plan.ok().map(|plan| ParliamentSeatPlanView {
                required_seats: plan.required_seats(),
                missing_seats: plan.missing_seats,
                eligible: plan.eligible.into_iter().collect(),
                assignable: plan.assignable.into_iter().collect(),
            }),
            phase,
            issue_quotes,
            debate,
            read_only,
            can_submit: !read_only,
            has_parliament: self
                .world
                .government_flag_at(tag, "has_parliament", self.date),
            reform_progress_milli: country.reform_progress_milli,
            prestige_milli: country.prestige_milli,
            debate_rules: ParliamentDebateRulesView {
                backing_pct: params.backing_pct,
                debate_years: params.debate_years,
                decision_pct: params.decision_pct,
                effect_years: params.effect_years,
                failure_prestige_milli: params.failure_prestige_milli,
            },
        })
    }
}
