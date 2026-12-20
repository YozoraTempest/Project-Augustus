// SPDX-License-Identifier: GPL-3.0-only

use super::{
    debate::{issue_reward, next_revision, weight},
    *,
};
use crate::{
    DirtyDomains as D, EventKind, EventSink, World,
    events::emit,
    script::{EffectStmt as E, Evaluator, ScopeContext, ScopeTarget, exec::weighted},
};
use DebateBlock::*;
use DebateChangeReason as Reason;
use ParliamentPhase::*;
use augustus_engine::rng::RandomStream;
type Result<T> = std::result::Result<T, DebateBlock>;

impl DebateBlock {
    pub fn error_code(self) -> &'static str {
        match self {
            Parliament(block) => block.error_code(),
            BrokenReference => "parliament.broken_reference",
            Ineligible => "parliament.issue_unavailable",
            Unsupported => "parliament.unsupported",
            Unknown => "parliament.unknown",
            Overflow => "parliament.overflow",
            StaleQuote => "parliament.stale_quote",
            NoSeats => "parliament.no_seats",
            NationalBribesRequired => "parliament.national_bribes_required",
            WrongPhase => "parliament.wrong_phase",
            AlreadyBacking => "parliament.already_backing",
            BribeUnavailable => "parliament.bribe_unavailable",
            InsufficientProgress => "parliament.insufficient_progress",
            InsufficientPrestige => "parliament.insufficient_prestige",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
#[repr(u8)]
pub enum DebateChangeReason {
    Started = 1,
    Conceded = 2,
    Passed = 3,
    Failed = 4,
    Interrupted = 5,
    Expired = 6,
}

impl From<Reason> for u8 {
    fn from(reason: Reason) -> Self {
        reason as u8
    }
}
impl TryFrom<u8> for Reason {
    type Error = &'static str;
    fn try_from(value: u8) -> std::result::Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Started),
            2 => Ok(Self::Conceded),
            3 => Ok(Self::Passed),
            4 => Ok(Self::Failed),
            5 => Ok(Self::Interrupted),
            6 => Ok(Self::Expired),
            _ => Err("invalid parliament debate reason"),
        }
    }
}

pub(super) fn emit_change(
    sink: Option<&mut EventSink>,
    date: GameDate,
    tag: &str,
    issue_id: &str,
    reason: Reason,
    province: Option<u32>,
) {
    emit(sink, date, || EventKind::ParliamentDebateChanged {
        country: tag.into(),
        issue_id: issue_id.into(),
        reason,
        province,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ParliamentReward {
    ReformProgress { milli: i64 },
    DipPower { amount: i32 },
    EstateLoyalty { estate: String, milli: i32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParliamentIssueQuote {
    pub country: String,
    pub government: String,
    pub date: GameDate,
    pub revision: u64,
    pub drawn_on: GameDate,
    pub issue_id: String,
    pub seat_count: usize,
    pub earliest: GameDate,
    pub effect_years: u32,
    pub backing_pct: Money,
    pub decision_pct: Money,
    pub reward: ParliamentReward,
    /// 当前至少有一席可支付的类型。只有实际开题才生成逐席反对票。
    pub bribes: BTreeSet<String>,
}

impl TryFrom<&E> for ParliamentReward {
    type Error = DebateBlock;

    fn try_from(effect: &E) -> Result<Self> {
        Ok(match effect {
            E::AddDipPower(n) => ParliamentReward::DipPower { amount: *n },
            E::ChangeGovernmentReformProgress(n) => ParliamentReward::ReformProgress { milli: *n },
            E::AddEstateLoyalty {
                estate,
                value_milli,
            } => ParliamentReward::EstateLoyalty {
                estate: estate.clone(),
                milli: *value_milli,
            },
            _ => return Err(Unsupported),
        })
    }
}

impl ParliamentParams {
    pub(crate) fn earliest_decision(&self, started_on: GameDate) -> Result<GameDate> {
        years_after(started_on, self.debate_years)
    }
}

/// 表决抽签和查询共用正反票权，不将月度结束概率计入胜率。
pub(crate) fn parliament_vote_weights(votes: &BTreeMap<u32, SeatVote>) -> (usize, usize) {
    let backing = votes.values().filter(|v| **v == SeatVote::Backing).count();
    (backing, votes.len() - backing)
}

fn years_after(date: GameDate, years: Option<u32>) -> Result<GameDate> {
    years
        .and_then(|y| y.checked_mul(12))
        .and_then(|n| date.checked_add_months(n))
        .ok_or(Parliament(ParliamentBlock::InvalidDate))
}

// 同一批权重使用相同十进制倍率。无法无损转为整数时不消耗随机流。
fn integer_weights(weights: &[Money]) -> Result<Vec<u64>> {
    let scale = weights
        .iter()
        .map(|x| x.normalize().scale())
        .max()
        .unwrap_or(0);
    weights
        .iter()
        .map(|x| {
            let n = x.normalize();
            let m = n
                .mantissa()
                .checked_mul(10_i128.pow(scale - n.scale()))
                .ok_or(Overflow)?;
            u64::try_from(m).map_err(|_| Overflow)
        })
        .collect()
}

fn draw(
    rng: &mut RandomStream,
    items: &BTreeMap<String, Money>,
    count: usize,
) -> Result<Vec<String>> {
    let mut names: Vec<_> = items.keys().collect();
    let mut weights = integer_weights(&items.values().copied().collect::<Vec<_>>())?;
    let mut chosen = Vec::new();
    for _ in 0..count.min(names.len()) {
        let i = weighted(rng, &weights).ok_or(Ineligible)?;
        chosen.push(names.remove(i).clone());
        weights.remove(i);
    }
    Ok(chosen)
}

fn ratio(rng: &mut RandomStream, yes: u64, no: u64) -> bool {
    yes > 0 && (no == 0 || weighted(rng, &[yes, no]) == Some(0))
}

fn percent(n: Money) -> Result<(u64, u64)> {
    let rest = Money::from(100).checked_sub(n).ok_or(Overflow)?;
    let weights = integer_weights(&[n, rest])?;
    Ok((weights[0], weights[1]))
}

impl World {
    pub(super) fn debate_seats(
        &self,
        tag: &str,
        state: &ParliamentState,
        date: GameDate,
    ) -> Result<()> {
        if state.seats.is_empty() {
            return Err(NoSeats);
        }
        if self
            .script_catalog()
            .parliament_rules
            .params
            .national_bribes_required(state.seats.len() as u32)
        {
            return Err(NationalBribesRequired);
        }
        for &id in &state.seats {
            self.validate_parliament_seat(tag, id, date)
                .map_err(Parliament)?;
        }
        Ok(())
    }

    pub fn quote_parliament_issue(
        &self,
        tag: &str,
        issue_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<ParliamentIssueQuote> {
        self.preview_parliament_issue(tag, issue_id, date, humans)
            .map(|(_, _, quote)| quote)
    }

    pub(super) fn preview_parliament_issue(
        &self,
        tag: &str,
        issue_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(World, SeatChoices, ParliamentIssueQuote)> {
        let quote = self.issue_terms(tag, issue_id, date, humans)?;
        // 让步的互斥宏依赖正在辩论的议题，只在副本上进入该阶段。
        let mut preview = self.clone();
        let (choices, quote) = preview.opening_choices(quote, humans)?;
        Ok((preview, choices, quote))
    }

    fn issue_terms(
        &self,
        tag: &str,
        issue_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<ParliamentIssueQuote> {
        self.ordinary_parliament_status(tag, date, humans)
            .map_err(Parliament)?;
        let row = self.country(tag).ok_or(Ineligible)?.parliament();
        let Offered { drawn_on, issues } = &row.phase else {
            return Err(WrongPhase);
        };
        self.debate_seats(tag, row, date)?;
        next_revision(row)?;
        let pool = self.offered_parliament_pool(tag, date, humans, issues)?;
        if *drawn_on > date
            || !issues
                .iter()
                .filter(|i| pool.weights.contains_key(*i))
                .take(pool.limit)
                .any(|i| i == issue_id)
        {
            return Err(Ineligible);
        }
        let rules = &self.script_catalog().parliament_rules;
        let p = &rules.params;
        let backing_pct = p.backing_pct.ok_or(BrokenReference)?;
        let decision_pct = p.decision_pct.ok_or(BrokenReference)?;
        percent(backing_pct)?;
        percent(decision_pct)?;
        if decision_pct <= Money::ZERO
            || !p
                .failure_prestige_milli
                .is_some_and(|v| v <= 0 && i32::try_from(v).is_ok())
        {
            return Err(Unsupported);
        }
        let earliest = p.earliest_decision(date)?;
        if years_after(earliest, p.effect_years)? <= earliest {
            return Err(Unsupported);
        }
        let issue = rules.issues.get(issue_id).ok_or(BrokenReference)?;
        let reward = ParliamentReward::try_from(issue_reward(
            Evaluator::new(self, date, humans),
            &ScopeContext::country(tag),
            issue,
        )?)?;
        Ok(ParliamentIssueQuote {
            country: tag.into(),
            government: self.government(tag).ok_or(Unknown)?.kind.clone(),
            date,
            revision: row.revision,
            drawn_on: *drawn_on,
            issue_id: issue_id.into(),
            seat_count: row.seats.len(),
            earliest,
            effect_years: p.effect_years.ok_or(BrokenReference)?,
            backing_pct,
            decision_pct,
            reward,
            bribes: BTreeSet::new(),
        })
    }

    fn opening_choices(
        &mut self,
        mut quote: ParliamentIssueQuote,
        humans: Option<&[&str]>,
    ) -> Result<(SeatChoices, ParliamentIssueQuote)> {
        let tag = &quote.country;
        let date = quote.date;
        let row = &mut self.country_mut(tag).ok_or(Ineligible)?.parliament;
        let seats = row.seats.clone();
        row.phase = Debating {
            issue_id: quote.issue_id.clone(),
            started_on: date,
            votes: seats
                .iter()
                .map(|&id| (id, SeatVote::Opposed { bribe_id: None }))
                .collect(),
        };
        self.validate_debate_hooks(tag, date, humans)?;
        let eval = Evaluator::new(self, date, humans);
        let mut scope = ScopeContext::country(tag);
        let mut choices = BTreeMap::new();
        for id in seats {
            scope.from = ScopeTarget::Province(id);
            let mut options = BTreeMap::new();
            for (name, bribe) in &self.script_catalog().parliament_rules.bribes {
                if bribe.script.support.structural_candidate
                    && self.bribe_terms(tag, id, name, date, humans).is_ok()
                    && let Ok(n) = weight(eval, &scope, &bribe.script)
                {
                    options.insert(name.clone(), n);
                    quote.bribes.insert(name.clone());
                }
            }
            integer_weights(&options.values().copied().collect::<Vec<_>>())?;
            choices.insert(id, options);
        }
        Ok((choices, quote))
    }

    pub(crate) fn start_parliament_debate(
        &mut self,
        tag: &str,
        issue_id: &str,
        expected: &ParliamentIssueQuote,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<()> {
        if tag != expected.country
            || issue_id != expected.issue_id
            || expected.date != date
            || self
                .country(tag)
                .is_none_or(|c| c.parliament().revision != expected.revision)
        {
            return Err(StaleQuote);
        }
        let quote = self.issue_terms(tag, issue_id, date, humans)?;
        let (choices, quote) = self.opening_choices(quote, humans)?;
        if &quote != expected {
            return Err(StaleQuote);
        }
        let (yes, no) = percent(quote.backing_pct)?;
        let mut votes = BTreeMap::new();
        for (id, options) in choices {
            let vote = if ratio(&mut self.script_state.rng, yes, no) {
                SeatVote::Backing
            } else {
                SeatVote::Opposed {
                    bribe_id: draw(&mut self.script_state.rng, &options, 1)?.pop(),
                }
            };
            votes.insert(id, vote);
        }
        let row = &mut self.country_mut(tag).ok_or(Ineligible)?.parliament;
        row.revision = next_revision(row)?;
        row.phase = Debating {
            issue_id: issue_id.into(),
            started_on: date,
            votes,
        };
        self.change_log.country(D::PARLIAMENT | D::SCRIPT, tag);
        emit_change(sink, date, tag, issue_id, Reason::Started, None);
        Ok(())
    }

    pub(crate) fn finish_parliament_vote(
        &mut self,
        tag: &str,
        passed: bool,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> Result<()> {
        let row = self.country(tag).ok_or(Ineligible)?.parliament();
        let Debating { issue_id, .. } = &row.phase else {
            return Err(WrongPhase);
        };
        let issue_id = issue_id.clone();
        let reason = if passed {
            self.prepare_parliament_passage(tag, date, humans, sink.as_deref_mut())?;
            Reason::Passed
        } else {
            self.validate_debate_hooks(tag, date, humans)?;
            let revision = next_revision(row)?;
            let penalty = self
                .script_catalog()
                .parliament_rules
                .params
                .failure_prestige_milli
                .filter(|n| *n <= 0)
                .and_then(|n| i32::try_from(n).ok())
                .ok_or(Unsupported)?;
            self.script_change(
                &ScopeContext::country(tag),
                &E::AddPrestige(penalty),
                date,
                sink.as_deref_mut(),
            )
            .map_err(|_| Unsupported)?;
            let row = &mut self.country_mut(tag).ok_or(Ineligible)?.parliament;
            row.revision = revision;
            row.phase = Idle;
            self.change_log.country(D::PARLIAMENT | D::SCRIPT, tag);
            Reason::Failed
        };
        emit_change(sink, date, tag, &issue_id, reason, None);
        Ok(())
    }

    fn advance_parliament(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<()> {
        let row = self.country(tag).ok_or(Ineligible)?.parliament();
        let p = &self.script_catalog().parliament_rules.params;
        if p.national_bribes_required(row.seats.len() as u32) {
            return Ok(());
        }
        let mut rng = self.script_state.rng.clone();
        match &row.phase {
            Idle => {
                let pool = self.parliament_issue_pool(tag, date, humans)?;
                if pool.limit == 0 {
                    return Ok(());
                }
                let revision = next_revision(row)?;
                let issues = draw(&mut rng, &pool.weights, pool.limit)?;
                let row = &mut self.country_mut(tag).ok_or(Ineligible)?.parliament;
                row.phase = Offered {
                    drawn_on: date,
                    issues,
                };
                row.revision = revision;
                self.change_log.country(D::PARLIAMENT | D::SCRIPT, tag);
            }
            Debating {
                started_on, votes, ..
            } => {
                if date < p.earliest_decision(*started_on)? {
                    return Ok(());
                }
                let (yes, no) = percent(p.decision_pct.ok_or(BrokenReference)?)?;
                if yes == 0 {
                    return Err(Unsupported);
                }
                if ratio(&mut rng, yes, no) {
                    let (yes, no) = parliament_vote_weights(votes);
                    let passed = ratio(&mut rng, yes as u64, no as u64);
                    self.commit_parliament_vote(tag, passed, date, humans, sink)
                        .map_err(|err| match err {
                            crate::script::ScriptError::Debate(block) => block,
                            _ => Unsupported,
                        })?;
                }
            }
            Offered { .. } | Enacted { .. } => return Ok(()),
        }
        // 结算失败时不推进共享脚本随机流。
        self.script_state.rng = rng;
        Ok(())
    }

    pub(crate) fn settle_monthly_parliament_debates(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        in_progress: &BTreeSet<String>,
        mut sink: Option<&mut EventSink>,
    ) {
        let tags: Vec<_> = self
            .country_entries()
            .filter(|(tag, c)| {
                !c.parliament().seats.is_empty()
                    && match c.parliament().phase {
                        Idle => !in_progress.contains(*tag),
                        Debating { .. } => true,
                        _ => false,
                    }
            })
            .map(|(t, _)| t.clone())
            .collect();
        for tag in tags {
            if let Err(block) = self.advance_parliament(&tag, date, humans, sink.as_deref_mut()) {
                self.push_government_diagnostic(
                    &tag,
                    date,
                    block.error_code(),
                    "Cannot advance parliament debate".into(),
                );
            }
        }
    }

    pub(crate) fn emit_debate_interruption(
        &self,
        tag: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        if let Some(Debating { issue_id, .. } | Enacted { issue_id, .. }) =
            self.country(tag).map(|c| &c.parliament().phase)
        {
            emit_change(sink, date, tag, issue_id, Reason::Interrupted, None);
        }
    }

    pub(crate) fn reconcile_debate(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) {
        let Some(row) = self.country(tag).map(|c| c.parliament()) else {
            return;
        };
        let rules = &self.script_catalog().parliament_rules;
        let national = rules
            .params
            .national_bribes_required(row.seats.len() as u32);
        let replacement = match &row.phase {
            Idle => return,
            Enacted { until, .. } => {
                if date < *until {
                    return;
                }
                Idle
            }
            Offered { drawn_on, issues } if !national => {
                let Ok(pool) = self.offered_parliament_pool(tag, date, humans, issues) else {
                    return self.clear_debate(tag, Idle);
                };
                let remaining: Vec<_> = issues
                    .iter()
                    .filter(|id| pool.weights.contains_key(*id))
                    .take(pool.limit)
                    .cloned()
                    .collect();
                if remaining.len() == issues.len() {
                    return;
                }
                if remaining.is_empty() {
                    Idle
                } else {
                    Offered {
                        drawn_on: *drawn_on,
                        issues: remaining,
                    }
                }
            }
            Debating { issue_id, .. } if !national => {
                let eval = Evaluator::new(self, date, humans);
                let scope = ScopeContext::country(tag);
                if self.validate_debate_hooks(tag, date, humans).is_ok()
                    && rules
                        .issues
                        .get(issue_id)
                        .is_some_and(|issue| issue_reward(eval, &scope, issue).is_ok())
                {
                    return;
                }
                Idle
            }
            _ => Idle,
        };
        match &row.phase {
            Enacted { issue_id, .. } => {
                emit_change(sink, date, tag, issue_id, Reason::Expired, None)
            }
            Debating { .. } => self.emit_debate_interruption(tag, date, sink),
            _ => {}
        }
        self.clear_debate(tag, replacement);
    }

    fn clear_debate(&mut self, tag: &str, replacement: ParliamentPhase) {
        let row = &mut self.country_mut(tag).unwrap().parliament;
        // 若无法为最后一次清理保留修订号，立即结束候选阶段。
        row.phase = if next_revision(row).is_ok() {
            replacement
        } else {
            Idle
        };
        row.revision += 1;
        self.change_log
            .country(D::PARLIAMENT | D::SCRIPT | D::MODIFIERS, tag);
    }

    pub(crate) fn expire_parliament_issues(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        let tags: Vec<_> = self
            .country_entries()
            .filter(|(_, c)| !matches!(c.parliament().phase, Idle))
            .map(|(tag, _)| tag.clone())
            .collect();
        for tag in tags {
            self.reconcile_parliament(&tag, date, humans, sink.as_deref_mut());
        }
    }

    pub(crate) fn collect_parliament_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut crate::ModifierAccumulator,
    ) {
        if !matches!(
            key,
            ModifierKey::DevelopmentCost | ModifierKey::ReformProgressGrowth
        ) {
            return;
        }
        let Some(Enacted { issue_id, .. }) = self.country(tag).map(|c| &c.parliament().phase)
        else {
            return;
        };
        let Some(issue) = self.script_catalog().parliament_rules.issues.get(issue_id) else {
            return;
        };
        for item in &issue.modifier {
            if let Some((k, value)) = item.linked
                && k == key
            {
                out.push(crate::ModifierEntry {
                    scope: crate::ModifierScope::Country,
                    source: crate::ModifierSource::ParliamentIssue {
                        issue_id: issue_id.clone(),
                    },
                    value,
                });
            }
        }
    }
}

type SeatChoices = BTreeMap<u32, BTreeMap<String, Money>>;
