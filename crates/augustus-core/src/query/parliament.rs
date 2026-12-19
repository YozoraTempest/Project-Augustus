// SPDX-License-Identifier: GPL-3.0-only

//! 本国议会只读投影。声明中的结构候选和支付分支不能充当已抽议题或单席报价。

use super::{QueryError, View};
use crate::{
    GameDate, Money, ParliamentBlock, ParliamentModifier, ParliamentPhase, SeatExpectation,
    SeatVote,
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
            .quote_parliament_seat(tag, province, self.date, Some(&[tag]));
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
            .parliament_seat_candidates(tag, self.date, Some(&[tag]));
        let read_only = self.viewer.observer();
        let eligibility = match self
            .world
            .ordinary_parliament_status(tag, self.date, Some(&[tag]))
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
        let phase = match &state.phase {
            ParliamentPhase::Idle => ParliamentPhaseView::Idle,
            ParliamentPhase::Offered { drawn_on, issues } => ParliamentPhaseView::Offered {
                drawn_on: *drawn_on,
                issues: issues.clone(),
            },
            ParliamentPhase::Debating {
                issue_id,
                started_on,
                votes,
            } => ParliamentPhaseView::Debating {
                issue_id: issue_id.clone(),
                started_on: *started_on,
                backing_count: votes
                    .values()
                    .filter(|v| matches!(v, SeatVote::Backing))
                    .count(),
                votes: votes.clone(),
            },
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
