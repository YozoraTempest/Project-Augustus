// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    World,
    script::{
        CompareOp, EffectStmt as E, Evaluator, Metric, ScopeContext, ScopeTarget, TriBool,
        TriggerExpr as T, VariableOp, VariableOperand,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebateBlock {
    Parliament(ParliamentBlock),
    BrokenReference,
    Ineligible,
    Unsupported,
    Unknown,
    Overflow,
    StaleQuote,
    NoSeats,
    NationalBribesRequired,
    WrongPhase,
    AlreadyBacking,
    BribeUnavailable,
    InsufficientProgress,
    InsufficientPrestige,
}

use DebateBlock::*;
type Result<T> = std::result::Result<T, DebateBlock>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParliamentIssuePool {
    pub limit: usize,
    pub weights: BTreeMap<String, Money>,
    pub excluded: BTreeMap<String, DebateBlock>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ParliamentPayment {
    ReformProgress { cost_milli: i64 },
    Prestige { cost_milli: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParliamentBribeQuote {
    pub country: String,
    pub issue_id: String,
    pub started_on: GameDate,
    pub province: u32,
    pub bribe_id: String,
    pub date: GameDate,
    pub revision: u64,
    pub government: String,
    pub backing_count: usize,
    pub halved: bool,
    pub expensive: bool,
    pub payment: ParliamentPayment,
    pub threshold_milli: i64,
    pub balance_before_milli: i64,
    pub balance_after_milli: i64,
}

/// 按当前余额与上限预估通过后的即时变化，不预测表决日或胜负。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParliamentPassage {
    pub issue_id: String,
    pub until: GameDate,
    pub reward: E,
    pub actual_reward: E,
    pub issues_passed_milli: i64,
}

pub(super) fn next_revision(state: &ParliamentState) -> Result<u64> {
    state
        .revision
        .checked_add(1)
        .filter(|v| u64::MAX - *v > state.seats.len() as u64 + 1)
        .ok_or(Overflow)
}

fn active_debate<'a>(
    world: &World,
    tag: &str,
    state: &'a ParliamentState,
    date: GameDate,
) -> Result<(&'a str, GameDate, &'a BTreeMap<u32, SeatVote>)> {
    let ParliamentPhase::Debating {
        issue_id,
        started_on,
        votes,
    } = &state.phase
    else {
        return Err(WrongPhase);
    };
    if *started_on > date {
        return Err(Parliament(ParliamentBlock::InvalidDate));
    }
    if votes.is_empty() || !votes.keys().eq(state.seats.iter()) {
        return Err(Parliament(ParliamentBlock::InvalidVote));
    }
    world.debate_seats(tag, state, date)?;
    Ok((issue_id, *started_on, votes))
}

fn condition(eval: Evaluator<'_>, scope: &ScopeContext, gate: &T) -> Result<bool> {
    // 条件分支是否适用也必须可判定，尤其不能因分支体碰巧为真而跳过未知 DLC。
    if let T::TriggerIf { limit, body } = gate {
        return Ok(!condition(eval, scope, limit)? || condition(eval, scope, body)?);
    }
    if let T::And(terms) = gate {
        for term in terms {
            if !condition(eval, scope, term)? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    match eval.eval_tri(scope, gate) {
        TriBool::True => Ok(true),
        TriBool::False => Ok(false),
        TriBool::Unknown => Err(Unknown),
    }
}

// 逐层选择生效的分支，不能把未知条件视为假而走到较低价格。
fn selected<'a>(eval: Evaluator<'_>, scope: &ScopeContext, mut body: &'a [E]) -> Result<&'a E> {
    loop {
        match body {
            [
                E::If {
                    branches,
                    otherwise,
                },
            ] => {
                body = otherwise;
                for (gate, branch) in branches {
                    if condition(eval, scope, gate)? {
                        body = branch;
                        break;
                    }
                }
            }
            [stmt] => return Ok(stmt),
            _ => return Err(Unsupported),
        }
    }
}

// 普通议会只允许成功时在国家作用域递增一次通过计数。其他写入必须确实不可达。
fn success_counter<'a>(eval: Evaluator<'a>, scope: &ScopeContext) -> Result<Option<&'a E>> {
    let mut counter = None;
    let hooks = &eval.world.script_catalog().parliament_rules.hooks;
    for name in [
        "on_parliament_debate_succeeded",
        "on_parliament_debate_failed",
    ] {
        for hook in hooks.get(name).into_iter().flatten() {
            if hook
                .support
                .gaps
                .iter()
                .any(|gap| gap.code == ParliamentGapCode::InvalidParameter)
            {
                return Err(Unsupported);
            }
            for stmt in &hook.effect {
                match stmt {
                    E::If {
                        branches,
                        otherwise,
                    } if otherwise.is_empty() && !branches.is_empty() => {
                        for (gate, _) in branches {
                            if condition(eval, scope, gate)? {
                                return Err(Unsupported);
                            }
                        }
                    }
                    E::Variable(key, VariableOp::Change, VariableOperand::Literal(delta))
                        if name == "on_parliament_debate_succeeded"
                            && counter.is_none()
                            && key == "issues_passed"
                            && *delta > 0 =>
                    {
                        eval.world
                            .script_state()
                            .variable(&scope.current, key)
                            .checked_add(*delta)
                            .ok_or(Overflow)?;
                        counter = Some(stmt);
                    }
                    _ => return Err(Unsupported),
                }
            }
        }
    }
    Ok(counter)
}

pub(super) fn weight(
    eval: Evaluator<'_>,
    scope: &ScopeContext,
    script: &ParliamentScript,
) -> Result<Money> {
    evaluate_weight(eval, scope, script.chance.as_ref())
}

pub(super) fn evaluate_weight(
    eval: Evaluator<'_>,
    scope: &ScopeContext,
    declaration: Option<&ParliamentChance>,
) -> Result<Money> {
    let Some(chance) = declaration else {
        return Ok(Money::ONE);
    };
    let mut n = chance.factor.ok_or(Unsupported)?;
    for (factor, gate) in &chance.modifiers {
        if condition(eval, scope, gate)? {
            let factor = factor.ok_or(Unsupported)?;
            let a = n.normalize();
            let b = factor.normalize();
            let product = a.mantissa().checked_mul(b.mantissa()).ok_or(Overflow)?;
            n = Money::try_from_i128_with_scale(product, a.scale() + b.scale())
                .map_err(|_| Overflow)?;
        }
    }
    if n <= Money::ZERO {
        return Err(Ineligible);
    }
    Ok(n)
}

pub(super) fn issue_reward<'a>(
    eval: Evaluator<'_>,
    scope: &ScopeContext,
    issue: &'a IssueDef,
) -> Result<&'a E> {
    let support = &issue.script.support;
    if !support.structural_candidate {
        return Err(Unsupported);
    }
    if support
        .gaps
        .iter()
        .any(|g| g.code == ParliamentGapCode::MissingReference)
    {
        return Err(BrokenReference);
    }
    if let T::HasEstate(id) = &issue.allow
        && !eval
            .world
            .estate_rules()
            .definitions
            .iter()
            .any(|d| d.id == *id)
    {
        return Err(BrokenReference);
    }
    if !condition(eval, scope, &issue.allow)? {
        return Err(Ineligible);
    }
    let reward = selected(eval, scope, &issue.script.effect)?;
    match reward {
        E::AddEstateLoyalty { value_milli, .. } if *value_milli > 0 => {}
        E::AddDipPower(n) if *n > 0 => {}
        E::ChangeGovernmentReformProgress(n) if *n > 0 => {}
        _ => return Err(Unsupported),
    }
    Ok(reward)
}

fn threshold(gate: &T, resource: &Metric) -> Result<Option<i64>> {
    match gate {
        T::And(terms) => {
            let mut found = None;
            for term in terms {
                if let Some(n) = threshold(term, resource)? {
                    found = Some(found.map_or(n, |old: i64| old.max(n)));
                }
            }
            Ok(found)
        }
        T::Compare(key, op, n) if key == resource => match op {
            CompareOp::Ge => Ok(Some(*n)),
            CompareOp::Gt => Ok(Some(n.checked_add(1).ok_or(Overflow)?)),
            _ => Err(Unsupported),
        },
        _ => Ok(None),
    }
}

impl ParliamentPayment {
    fn from_effect(effect: &E) -> Result<Self> {
        match effect {
            E::AddPrestige(n) if *n < 0 => Ok(Self::Prestige {
                cost_milli: -i64::from(*n),
            }),
            E::ChangeGovernmentReformProgress(n) if *n < 0 => Ok(Self::ReformProgress {
                cost_milli: n.checked_neg().ok_or(Overflow)?,
            }),
            _ => Err(Unsupported),
        }
    }

    fn balance(self, country: &crate::Country) -> i64 {
        match self {
            Self::ReformProgress { .. } => country.reform_progress_milli,
            Self::Prestige { .. } => country.prestige_milli.into(),
        }
    }

    fn terms(self) -> (Metric, i64, DebateBlock) {
        match self {
            Self::ReformProgress { cost_milli } => (
                Metric::GovernmentReformProgress,
                cost_milli,
                InsufficientProgress,
            ),
            Self::Prestige { cost_milli } => (Metric::Prestige, cost_milli, InsufficientPrestige),
        }
    }
}

impl World {
    /// 只计算议题权重和容量，保留每项未入池原因，不抽签或更换已提供的议题。
    pub fn parliament_issue_pool(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<ParliamentIssuePool> {
        self.issue_pool_for(
            tag,
            date,
            humans,
            self.script_catalog().parliament_rules.issues.iter(),
        )
    }

    pub(super) fn offered_parliament_pool(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        ids: &[String],
    ) -> Result<ParliamentIssuePool> {
        let rules = &self.script_catalog().parliament_rules;
        self.issue_pool_for(
            tag,
            date,
            humans,
            ids.iter().filter_map(|id| rules.issues.get_key_value(id)),
        )
    }

    fn issue_pool_for<'a>(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        issues: impl Iterator<Item = (&'a String, &'a IssueDef)>,
    ) -> Result<ParliamentIssuePool> {
        let mut weights = BTreeMap::new();
        let mut excluded = BTreeMap::new();
        let capacity = self.evaluate_issue_pool(tag, date, humans, None, issues, |id, result| {
            match result {
                Ok(n) => {
                    weights.insert(id.clone(), n);
                }
                Err(reason) => {
                    excluded.insert(id.clone(), reason);
                }
            }
        })?;
        Ok(ParliamentIssuePool {
            limit: capacity.min(weights.len()),
            weights,
            excluded,
        })
    }

    /// 在原候选顺序内保留仍可选且在容量内的议题。返回 `None` 表示无需改动。
    pub(super) fn reconcile_offered_issues(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        checked_status: Option<ParliamentStatus>,
        ids: &[String],
    ) -> Result<Option<Vec<String>>> {
        let rules = &self.script_catalog().parliament_rules;
        let issues = ids.iter().filter_map(|id| rules.issues.get_key_value(id));
        let mut eligible = BTreeSet::new();
        let capacity =
            self.evaluate_issue_pool(tag, date, humans, checked_status, issues, |id, result| {
                if result.is_ok() {
                    eligible.insert(id.as_str());
                }
            })?;
        let limit = capacity.min(eligible.len());
        Ok((limit != ids.len()).then(|| {
            ids.iter()
                .filter(|id| eligible.contains(id.as_str()))
                .take(limit)
                .cloned()
                .collect()
        }))
    }

    fn evaluate_issue_pool<'a>(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        checked_status: Option<ParliamentStatus>,
        issues: impl Iterator<Item = (&'a String, &'a IssueDef)>,
        mut visit: impl FnMut(&'a String, Result<Money>),
    ) -> Result<usize> {
        checked_status
            .unwrap_or_else(|| self.ordinary_parliament_status(tag, date, humans))
            .map_err(Parliament)?;
        let eval = Evaluator::new(self, date, humans);
        let scope = ScopeContext::country(tag);
        success_counter(eval, &scope)?;
        let rules = &self.script_catalog().parliament_rules;
        if rules.support.gaps.iter().any(|g| {
            g.code == ParliamentGapCode::InvalidParameter && g.key == "num_of_parliament_issues"
        }) {
            return Err(Unsupported);
        }
        let base = rules
            .params
            .issue_base
            .or(rules.params.issue_count)
            .ok_or(BrokenReference)?;
        let total = self
            .country_flat(tag, ModifierKey::NumOfParliamentIssues)
            .checked_add(base.into())
            .ok_or(Overflow)?;
        if total != total.trunc() {
            return Err(Unsupported);
        }
        for (id, issue) in issues {
            visit(
                id,
                issue_reward(eval, &scope, issue)
                    .and_then(|_| weight(eval, &scope, &issue.script)),
            );
        }
        usize::try_from(total.max(Money::ZERO)).map_err(|_| Overflow)
    }

    pub(crate) fn validate_debate_hooks(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<()> {
        success_counter(
            Evaluator::new(self, date, humans),
            &ScopeContext::country(tag),
        )
        .map(|_| ())
    }

    pub fn quote_parliament_bribe(
        &self,
        tag: &str,
        province: u32,
        bribe_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<ParliamentBribeQuote> {
        self.ordinary_parliament_status(tag, date, humans)
            .map_err(Parliament)?;
        let country = self.country(tag).ok_or(Ineligible)?;
        let state = country.parliament();
        let (issue_id, _, votes) = active_debate(self, tag, state, date)?;
        if !state.seats.contains(&province) {
            return Err(Parliament(ParliamentBlock::InvalidSeat));
        }
        match votes.get(&province) {
            Some(SeatVote::Backing) => return Err(AlreadyBacking),
            Some(SeatVote::Opposed { bribe_id: Some(id) }) if id == bribe_id => {}
            _ => return Err(BribeUnavailable),
        }

        let rules = &self.script_catalog().parliament_rules;
        let eval = Evaluator::new(self, date, humans);
        let scope = ScopeContext::country(tag);
        success_counter(eval, &scope)?;
        let issue = rules.issues.get(issue_id).ok_or(BrokenReference)?;
        issue_reward(eval, &scope, issue)?;
        next_revision(state)?;
        self.bribe_terms(tag, province, bribe_id, date, humans)
    }

    // 开题抽取前也要用在途议题、席位和真实余额判定该让步。
    pub(super) fn bribe_terms(
        &self,
        tag: &str,
        province: u32,
        bribe_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<ParliamentBribeQuote> {
        let country = self.country(tag).ok_or(Ineligible)?;
        let state = country.parliament();
        let ParliamentPhase::Debating {
            issue_id,
            started_on,
            votes,
        } = &state.phase
        else {
            return Err(WrongPhase);
        };
        let rules = &self.script_catalog().parliament_rules;
        let eval = Evaluator::new(self, date, humans);
        let mut scope = ScopeContext::country(tag);
        scope.from = ScopeTarget::Province(province);
        let bribe = rules.bribes.get(bribe_id).ok_or(BrokenReference)?;
        if !bribe.script.support.structural_candidate {
            return Err(Unsupported);
        }
        let flag = |name: &str| {
            bribe
                .script
                .price_conditions
                .get(name)
                .map_or(Ok(false), |gate| condition(eval, &scope, gate))
        };
        let halved = flag("halved_parliament_bribes")?;
        let expensive = flag("has_expensive_debate")?;
        let payment =
            ParliamentPayment::from_effect(selected(eval, &scope, &bribe.script.effect)?)?;
        let (metric, cost, insufficient) = payment.terms();
        let threshold_milli = threshold(&bribe.trigger, &metric)?.ok_or(Unsupported)?;
        let balance_before_milli = payment.balance(country);
        if balance_before_milli < cost.max(threshold_milli) {
            return Err(insufficient);
        }
        if !condition(eval, &scope, &bribe.trigger)? {
            return Err(BribeUnavailable);
        }
        Ok(ParliamentBribeQuote {
            country: tag.into(),
            date,
            revision: state.revision,
            government: self.government(tag).ok_or(Unknown)?.kind.clone(),
            issue_id: issue_id.clone(),
            started_on: *started_on,
            province,
            bribe_id: bribe_id.into(),
            backing_count: votes.values().filter(|v| **v == SeatVote::Backing).count(),
            halved,
            expensive,
            payment,
            threshold_milli,
            balance_before_milli,
            balance_after_milli: balance_before_milli.checked_sub(cost).ok_or(Overflow)?,
        })
    }

    /// 命令持有候选世界，重算完整报价后才扣款，改票或结算失败由命令一起回滚。
    pub(crate) fn prepare_parliament_concession(
        &mut self,
        tag: &str,
        expected: &ParliamentBribeQuote,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut crate::EventSink>,
    ) -> Result<()> {
        let province = expected.province;
        let state = self.country(tag).ok_or(Ineligible)?.parliament();
        if expected.date != date || expected.country != tag || expected.revision != state.revision {
            return Err(StaleQuote);
        }
        let quote = self.quote_parliament_bribe(tag, province, &expected.bribe_id, date, humans)?;
        if &quote != expected {
            return Err(StaleQuote);
        }
        let revision = next_revision(state)?;
        let payment = quote.payment;
        let (_, cost, insufficient) = payment.terms();
        let mut scope = ScopeContext::country(tag);
        scope.from = ScopeTarget::Province(province);
        match payment {
            ParliamentPayment::ReformProgress { .. } => self
                .deduct_reform_progress(tag, cost)
                .map_err(|_| insufficient)?,
            ParliamentPayment::Prestige { .. } => {
                let delta = i32::try_from(-cost).map_err(|_| Overflow)?;
                self.script_change(&scope, &E::AddPrestige(delta), date, None)
                    .map_err(|_| Unsupported)?;
            }
        }
        let after = self.country_mut(tag).ok_or(Ineligible)?;
        let balance_after_milli = payment.balance(after);
        if quote.balance_after_milli != balance_after_milli {
            return Err(insufficient);
        }
        let ParliamentPhase::Debating { votes: updated, .. } = &mut after.parliament.phase else {
            return Err(WrongPhase);
        };
        updated.insert(province, SeatVote::Backing);
        after.parliament.revision = revision;
        let single = updated.len() == 1;
        self.change_log.country(
            crate::DirtyDomains::PARLIAMENT | crate::DirtyDomains::SCRIPT,
            tag,
        );
        super::runtime::emit_change(
            sink.as_deref_mut(),
            date,
            tag,
            &quote.issue_id,
            DebateChangeReason::Conceded,
            Some(province),
        );
        // 仅已确认的单席让步当日通过；普通多席仍走月度表决。
        if single {
            self.finish_parliament_vote(tag, true, date, humans, sink)?;
        }
        Ok(())
    }

    pub fn project_parliament_passage(
        &self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<ParliamentPassage> {
        self.clone()
            .prepare_parliament_passage(tag, date, humans, None)
    }

    /// 表决获胜后才可提交候选世界。资格、即时收益、国家钩子及阶段切换必须一起成功。
    pub(super) fn prepare_parliament_passage(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut crate::EventSink>,
    ) -> Result<ParliamentPassage> {
        self.ordinary_parliament_status(tag, date, humans)
            .map_err(Parliament)?;
        let before = self.country(tag).ok_or(Ineligible)?.clone();
        let state = before.parliament();
        let (issue_id, _, _) = active_debate(self, tag, state, date)?;
        let eval = Evaluator::new(self, date, humans);
        let scope = ScopeContext::country(tag);
        let rules = &self.script_catalog().parliament_rules;
        let until = rules
            .params
            .effect_years
            .and_then(|n| n.checked_mul(12))
            .and_then(|n| date.checked_add_months(n))
            .filter(|end| *end > date)
            .ok_or(Parliament(ParliamentBlock::InvalidDate))?;
        let issue = rules.issues.get(issue_id).ok_or(BrokenReference)?;
        let reward = issue_reward(eval, &scope, issue)?.clone();
        let mut effects = vec![reward.clone()];
        if let Some(counter) = success_counter(eval, &scope)? {
            effects.push(counter.clone());
        }
        let revision = next_revision(state)?;
        let loyalty = |w: &World| {
            let E::AddEstateLoyalty { estate, .. } = &reward else {
                return None;
            };
            w.estates
                .countries
                .get(tag)?
                .slots
                .get(estate)
                .map(|s| s.loyalty_milli)
        };
        let old_loyalty = loyalty(self);
        self.run_debate_effects(tag, &effects, date, humans, sink)
            .map_err(|_| Unsupported)?;
        let after = self.country(tag).ok_or(Ineligible)?;
        let actual_reward = match &reward {
            E::AddDipPower(_) => E::AddDipPower(
                i32::try_from(
                    after
                        .monarch_power
                        .dip
                        .checked_sub(before.monarch_power.dip)
                        .ok_or(Overflow)?,
                )
                .map_err(|_| Overflow)?,
            ),
            E::ChangeGovernmentReformProgress(_) => E::ChangeGovernmentReformProgress(
                after
                    .reform_progress_milli
                    .checked_sub(before.reform_progress_milli)
                    .ok_or(Overflow)?,
            ),
            E::AddEstateLoyalty { estate, .. } => {
                let delta = loyalty(self)
                    .ok_or(Ineligible)?
                    .checked_sub(old_loyalty.ok_or(Ineligible)?)
                    .ok_or(Overflow)?;
                E::AddEstateLoyalty {
                    estate: estate.clone(),
                    value_milli: i32::try_from(delta).map_err(|_| Overflow)?,
                }
            }
            _ => return Err(Unsupported),
        };
        let result = ParliamentPassage {
            issue_id: issue_id.into(),
            until,
            reward: reward.clone(),
            actual_reward,
            issues_passed_milli: self
                .script_state()
                .variable(&scope.current, "issues_passed"),
        };
        let row = &mut self.country_mut(tag).ok_or(Ineligible)?.parliament;
        row.revision = revision;
        row.phase = ParliamentPhase::Enacted {
            issue_id: issue_id.into(),
            passed_on: date,
            until,
        };
        self.change_log.country(
            crate::DirtyDomains::PARLIAMENT
                | crate::DirtyDomains::SCRIPT
                | crate::DirtyDomains::MODIFIERS,
            tag,
        );
        Ok(result)
    }
}
