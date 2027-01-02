// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use crate::{
    DirtyDomains, Money,
    compute::{BatchSize, per_owner},
    economy::AnnualBudget,
};

use super::timing::stage;
use super::{AiControl, EventSink, GameDate, PeaceAiDecision, WarAiDecision, World};

/// 日结系统的稳定编号。编号段对应日初、账本、行军、战争、决策五个阶段。
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u16)]
enum System {
    Clock = 101,
    MobilizeAtStart = 102,
    Bankruptcies = 103,
    DiplomatTasks = 104,
    TimedModifiers = 105,
    ColonistTasks = 106,
    CompanyExpiry = 107,
    CompanySettlement = 216,
    MonthlyDiplomacy = 201,
    MonthlyFinances = 202,
    Manpower = 203,
    Politics = 204,
    Government = 215,
    Institutions = 209,
    Colonies = 210,
    Ages = 211,
    Debt = 205,
    BudgetForecast = 206,
    TributeTerms = 207,
    Sailors = 208,
    Estates = 212,
    Hre = 213,
    Papacy = 214,
    Construction = 301,
    Movement = 302,
    Attrition = 303,
    Morale = 304,
    ArmyReinforcement = 305,
    GarrisonReinforcement = 306,
    Recruitment = 307,
    NavalOperations = 308,
    Battles = 401,
    Occupation = 402,
    Sieges = 403,
    Coring = 404,
    Conversion = 405,
    ScriptEvents = 406,
    Rebels = 407,
    Disasters = 408,
    PeaceAi = 501,
    MobilizeAfterPeaceAi = 502,
    WarAi = 503,
    Visibility = 504,
    NavalAi = 505,
    CompanyClose = 506,
}

#[derive(Clone, Copy)]
enum When {
    Daily,
    Monthly,
    Ai,
    MonthlyAi,
}

impl When {
    fn applies(self, monthly: bool, ai: bool) -> bool {
        match self {
            Self::Daily => true,
            Self::Monthly => monthly,
            Self::Ai => ai,
            Self::MonthlyAi => monthly && ai,
        }
    }
}

/// 节点的稳定编号、前置节点和执行条件。
type Node = (System, &'static [System], When);

type Budgets = BTreeMap<String, AnnualBudget>;
type TributeTerms = Vec<(String, String, Money)>;

/// 每种准备节点读取同一只读世界，并返回自己的阶段结果。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Preparation {
    BudgetForecast,
    TributeTerms,
}

enum Prepared {
    BudgetForecast((Budgets, Option<crate::world::prosperity::LandMonth>)),
    TributeTerms(TributeTerms),
}

impl Preparation {
    fn run(self, world: &World) -> Prepared {
        match self {
            Self::BudgetForecast => Prepared::BudgetForecast(world.prepare_monthly_budgets()),
            Self::TributeTerms => Prepared::TributeTerms(world.prepare_tribute_terms()),
        }
    }
}

impl System {
    fn preparation(self) -> Option<Preparation> {
        match self {
            Self::BudgetForecast => Some(Preparation::BudgetForecast),
            Self::TributeTerms => Some(Preparation::TributeTerms),
            _ => None,
        }
    }
}

const SYSTEMS: &[Node] = {
    use System::*;
    use When::{Ai, Daily, Monthly, MonthlyAi};
    &[
        (Clock, &[], Daily),
        (MobilizeAtStart, &[Clock], Ai),
        (Bankruptcies, &[MobilizeAtStart], Daily),
        (DiplomatTasks, &[Bankruptcies], Daily),
        (TimedModifiers, &[DiplomatTasks], Daily),
        (CompanyExpiry, &[TimedModifiers], Daily),
        (ColonistTasks, &[CompanyExpiry], Daily),
        (MonthlyDiplomacy, &[ColonistTasks], Monthly),
        (CompanySettlement, &[MonthlyDiplomacy], Monthly),
        (BudgetForecast, &[CompanySettlement], Monthly),
        (TributeTerms, &[CompanySettlement], Monthly),
        (MonthlyFinances, &[BudgetForecast, TributeTerms], Monthly),
        (Manpower, &[MonthlyFinances], Monthly),
        (Sailors, &[Manpower], Monthly),
        (Estates, &[Sailors], Monthly),
        (Politics, &[Estates], Monthly),
        (Government, &[Politics], Monthly),
        (Hre, &[Government], Monthly),
        (Papacy, &[Hre], Monthly),
        (Institutions, &[Papacy], Monthly),
        (Ages, &[Institutions], Monthly),
        (Colonies, &[Ages], Monthly),
        (Debt, &[Colonies], Monthly),
        // 本月账本完成后才落地建筑，抵达后的军队参加本月损耗和补员。
        (Construction, &[Debt], Daily),
        (NavalOperations, &[Construction], Daily),
        (Movement, &[NavalOperations], Daily),
        (Attrition, &[Movement], Monthly),
        (Morale, &[Attrition], Monthly),
        (ArmyReinforcement, &[Morale], Monthly),
        (GarrisonReinforcement, &[ArmyReinforcement], Monthly),
        (Recruitment, &[GarrisonReinforcement], Daily),
        (Battles, &[Recruitment], Daily),
        (Occupation, &[Battles], Daily),
        (Sieges, &[Occupation], Daily),
        (Coring, &[Sieges], Daily),
        (Conversion, &[Coring], Daily),
        (ScriptEvents, &[Conversion], Daily),
        (Rebels, &[ScriptEvents], Daily),
        (Disasters, &[Rebels], Monthly),
        (PeaceAi, &[Disasters], MonthlyAi),
        (MobilizeAfterPeaceAi, &[PeaceAi], MonthlyAi),
        (WarAi, &[MobilizeAfterPeaceAi], Ai),
        (NavalAi, &[WarAi], Ai),
        (CompanyClose, &[NavalAi], Daily),
        (Visibility, &[CompanyClose], Daily),
    ]
};

#[derive(Debug, Eq, PartialEq)]
enum PlanError {
    Duplicate(System),
    MissingDependency { node: System, after: System },
    InactivePreparation { node: System, after: System },
    Cycle,
    UnorderedWriters(System, System),
}

#[derive(Debug, Eq, PartialEq)]
enum Step {
    Prepare(Vec<(System, Preparation)>),
    Ordered(System),
}

type DayPlans = [Vec<Step>; 4];

fn plan_index(monthly: bool, ai: bool) -> usize {
    usize::from(monthly) * 2 + usize::from(ai)
}

/// 校验系统编号和依赖，再按日历与 AI 开关准备四条执行计划。
fn compile(nodes: &[Node]) -> Result<DayPlans, PlanError> {
    let mut pending = BTreeMap::new();
    for &(system, after, when) in nodes {
        if pending.insert(system, (after, when)).is_some() {
            return Err(PlanError::Duplicate(system));
        }
    }
    for (&node, &(after, when)) in &pending {
        for &after in after {
            let Some(&(_, dependency_when)) = pending.get(&after) else {
                return Err(PlanError::MissingDependency { node, after });
            };
            // 旧的有序依赖只约束顺序，可以跳过；准备节点的结果必须实际生成。
            if after.preparation().is_some()
                && [false, true].into_iter().any(|monthly| {
                    [false, true].into_iter().any(|ai| {
                        when.applies(monthly, ai) && !dependency_when.applies(monthly, ai)
                    })
                })
            {
                return Err(PlanError::InactivePreparation { node, after });
            }
        }
    }

    let mut plans = std::array::from_fn(|_| Vec::new());
    let mut committed: BTreeMap<System, BTreeSet<System>> = BTreeMap::new();
    let mut conflict = None;
    while !pending.is_empty() {
        let ready: Vec<_> = pending
            .iter()
            .filter(|&(_, &(after, _))| after.iter().all(|dep| committed.contains_key(dep)))
            .map(|(&system, &(after, when))| (system, after, when))
            .collect();
        if ready.is_empty() {
            return Err(PlanError::Cycle);
        }
        for &(system, after, _) in &ready {
            let mut ancestors = BTreeSet::new();
            for dep in after {
                ancestors.insert(*dep);
                ancestors.extend(committed[dep].iter().copied());
            }
            for &other in committed.keys() {
                if !ancestors.contains(&other)
                    && !matches!((other.preparation(), system.preparation()),
                        (Some(left), Some(right)) if left != right)
                {
                    conflict.get_or_insert(PlanError::UnorderedWriters(other, system));
                }
            }
            pending.remove(&system);
            committed.insert(system, ancestors);
        }
        for monthly in [false, true] {
            for ai in [false, true] {
                let plan = &mut plans[plan_index(monthly, ai)];
                let mut preparations = Vec::new();
                for &(system, _, _) in ready
                    .iter()
                    .filter(|(_, _, when)| when.applies(monthly, ai))
                {
                    if let Some(job) = system.preparation() {
                        preparations.push((system, job));
                    } else {
                        plan.push(Step::Ordered(system));
                    }
                }
                if !preparations.is_empty() {
                    plan.push(Step::Prepare(preparations));
                }
            }
        }
    }
    conflict.map_or(Ok(plans), Err)
}

fn day_plans() -> &'static DayPlans {
    static PLANS: OnceLock<DayPlans> = OnceLock::new();
    PLANS.get_or_init(|| compile(SYSTEMS).expect("invalid built-in simulation day plan"))
}

pub(super) fn validate_builtin_plan() {
    day_plans();
}

pub(super) fn system_ids() -> [Vec<u16>; 4] {
    std::array::from_fn(|index| {
        let mut ids = Vec::new();
        for step in &day_plans()[index] {
            match step {
                Step::Prepare(jobs) => ids.extend(jobs.iter().map(|&(system, _)| system as u16)),
                Step::Ordered(system) => ids.push(*system as u16),
            }
        }
        ids
    })
}

/// Distribute voluntary decisions over days 2..27, leaving the first for the
/// ledger and one day for follow-up events even in February. The opening month
/// is partial. Dynamic tags and player handovers must never shift another slot.
fn domestic_batch(world: &World, date: GameDate, opening: GameDate) -> Vec<String> {
    if date.day() > 27 || (date.year(), date.month()) == (opening.year(), opening.month()) {
        return Vec::new();
    }
    let roster = world.domestic_roster.get_or_init(|| {
        let spread = world
            .country_entries()
            .filter(|(_, c)| c.dynamic_meta.is_none())
            .nth(31)
            .is_some();
        let mut days: [Vec<String>; 27] = Default::default();
        for tag in world.country_tags() {
            let day = if spread { domestic_day(tag) } else { 1 };
            days[usize::from(day - 1)].push(tag.clone());
        }
        days
    });
    roster[usize::from(date.day() - 1)].clone()
}

fn domestic_day(tag: &str) -> u8 {
    let slot = tag
        .bytes()
        .fold(0u32, |slot, b| (slot * 31 + u32::from(b)) % 26);
    2 + slot as u8
}

/// 结算已进入的游戏日。并行准备只读取前一阶段已提交的世界。
pub(super) fn run_day(
    world: &mut World,
    date: GameDate,
    ai: AiControl<'_>,
    opening_date: GameDate,
    mut sink: Option<&mut EventSink>,
) -> (Vec<WarAiDecision>, Vec<PeaceAiDecision>) {
    let humans = match ai {
        AiControl::Disabled => None,
        AiControl::Enabled(humans) | AiControl::Sealed(humans) => Some(humans),
    };
    if let AiControl::Enabled(players) = ai {
        world.set_local_control(players.first().copied());
    }
    world.modifier_date = Some(date);
    world.finish_centralizations(date);
    world.expire_leaders(date);
    world.tick_great_powers(date);
    if date.day() == 1 {
        world.settle_influences(date);
    }
    world.expire_advisors(date);
    world.expire_celestial_decree(date);
    let monthly = date.day() == 1;
    let plan = &day_plans()[plan_index(monthly, humans.is_some())];
    let mut war = Vec::new();
    let mut peace = Vec::new();
    let mut budgets = None;
    let mut land_month = None;
    let mut tribute_terms = None;
    // 月内已中断的议题和刚清空的候选留到下月再抽。自然到期可以同月重新抽题。
    let mut in_progress = BTreeSet::new();
    if monthly {
        for (tag, country) in world.country_entries() {
            if matches!(
                country.parliament().phase,
                crate::ParliamentPhase::Debating { .. } | crate::ParliamentPhase::Offered { .. }
            ) {
                in_progress.insert(tag.clone());
            }
        }
    }

    use System::*;
    for step in plan {
        let system = match step {
            Step::Prepare(jobs) => {
                let _stage = stage(|d| &mut d.prepare);
                let parallel_at = if world.country_tags().nth(31).is_some() {
                    2
                } else {
                    usize::MAX
                };
                for result in per_owner(
                    jobs,
                    parallel_at,
                    BatchSize::Ordinary,
                    |_| 1,
                    |&(_, job)| job.run(world),
                ) {
                    match result {
                        Prepared::BudgetForecast((value, month)) => {
                            budgets = Some(value);
                            land_month = month;
                        }
                        Prepared::TributeTerms(value) => tribute_terms = Some(value),
                    }
                }
                continue;
            }
            Step::Ordered(system) => system,
        };
        match system {
            Clock => {
                world.change_log.mark(DirtyDomains::CLOCK);
                world.change_log.month_ticked |= monthly;
                world.advance_age_dates(date);
                world.court_anniversaries(date);
            }
            MobilizeAtStart => peace = world.mobilize_war_economies(humans.unwrap(), date),
            Bankruptcies => world.expire_bankruptcies(date),
            DiplomatTasks => {
                world.settle_diplomat_tasks(date, sink.as_deref_mut());
                world.settle_merchant_journeys(date);
            }
            ColonistTasks => world.settle_colonist_tasks(date, sink.as_deref_mut()),
            Ages => world.settle_ages(date, humans, sink.as_deref_mut()),
            Colonies => world.settle_colonies(date, sink.as_deref_mut()),
            TimedModifiers => {
                world.expire_script_modifiers(date, sink.as_deref_mut());
                world.expire_parliament_issues(date, humans, sink.as_deref_mut());
                if monthly {
                    world.settle_monthly_policies(date, humans, sink.as_deref_mut());
                    world.settle_traditions(date);
                    world.settle_war_taxes();
                }
            }
            CompanyExpiry => world.expire_trade_companies(date),
            CompanySettlement => {
                world.reconcile_company_merchants();
                world.reconcile_trading_policies(date);
            }
            MonthlyDiplomacy => {
                world.settle_monthly_diplomacy(date, sink.as_deref_mut());
                world.prune_invalid_rivals();
            }
            BudgetForecast | TributeTerms => {
                unreachable!("preparation nodes run on a read-only world")
            }
            MonthlyFinances => world.settle_prepared_monthly_finances(
                date,
                budgets.as_ref().expect("monthly budget forecast"),
                tribute_terms.take().expect("monthly tribute terms"),
            ),
            Manpower => world.recover_monthly_manpower(),
            Sailors => world.recover_sailors(),
            Estates => world.settle_estates(date, humans, sink.as_deref_mut()),
            Politics => {
                world.settle_rivalry(date, humans);
                world.settle_monthly_politics();
                world.settle_monthly_monarch_mortality(
                    humans.unwrap_or_default(),
                    date,
                    sink.as_deref_mut(),
                );
            }
            Government => {
                world.settle_court_accounts(date);
                world.settle_land_conditions(land_month.take());
                world.settle_monthly_government(date);
                world.settle_factions(date);
                world.settle_monthly_mechanics(date, humans, sink.as_deref_mut());
                world.settle_monthly_faith(date, humans, sink.as_deref_mut());
                world.settle_monthly_parliament_seats(date, humans, sink.as_deref_mut());
                world.settle_monthly_parliament_debates(
                    date,
                    humans,
                    &in_progress,
                    sink.as_deref_mut(),
                );
            }
            Hre => world.settle_hre(date, sink.as_deref_mut()),
            Papacy => world.settle_papacy(date, sink.as_deref_mut()),
            Institutions => world.settle_institutions(date),
            Debt => {
                for (tag, budget) in budgets.take().expect("monthly budget forecast") {
                    world.settle_country_debt(
                        &tag,
                        budget.tax + budget.production,
                        date,
                        sink.as_deref_mut(),
                    );
                }
            }
            Construction => world.complete_constructions(date, sink.as_deref_mut()),
            Movement => world.complete_movements(date, sink.as_deref_mut()),
            Attrition => world.settle_attrition(date),
            Morale => world.recover_monthly_morale(),
            ArmyReinforcement => world.reinforce_armies(),
            GarrisonReinforcement => world.reinforce_garrisons(),
            Recruitment => world.complete_recruitments(date, sink.as_deref_mut()),
            NavalOperations => {
                world.advance_navy(date);
                world.advance_landings(date, sink.as_deref_mut());
            }
            Battles => world.resolve_battles(date, sink.as_deref_mut()),
            Occupation => world.tick_occupations(date),
            Sieges => world.tick_sieges(date, sink.as_deref_mut()),
            Coring => world.complete_corings(date, sink.as_deref_mut()),
            Conversion => {
                world.reconcile_trading_policies(date);
                world.advance_conversions(date);
                world.advance_culture_conversions(date);
            }
            ScriptEvents => {
                world.term_elections(date);
                let tags =
                    humans.map_or_else(Vec::new, |_| domestic_batch(world, date, opening_date));
                let ledger = {
                    let _stage = stage(|d| &mut d.script);
                    world.settle_scripts(date, &tags, humans, sink.as_deref_mut())
                };
                if let Some(humans) = humans
                    && !tags.is_empty()
                {
                    let _stage = stage(|d| &mut d.domestic);
                    peace.extend(world.direct_domestic_batch(
                        &tags,
                        humans,
                        date,
                        opening_date,
                        ledger,
                        sink.as_deref_mut(),
                    ));
                }
            }
            Rebels => world.settle_rebels(date, monthly, humans, sink.as_deref_mut()),
            Disasters => world.settle_disasters(date, humans, sink.as_deref_mut()),
            PeaceAi => {
                let _stage = stage(|d| &mut d.peace);
                peace.extend(world.direct_peace_ai(
                    humans.unwrap(),
                    date,
                    opening_date,
                    sink.as_deref_mut(),
                ));
            }
            MobilizeAfterPeaceAi => {
                peace.extend(world.mobilize_war_economies(humans.unwrap(), date))
            }
            WarAi => {
                let _stage = stage(|d| &mut d.war);
                war = world.direct_war_ai_observed(humans.unwrap(), date, sink.as_deref_mut());
            }
            NavalAi => world.direct_naval_ai(humans.unwrap(), date),
            CompanyClose => {
                world.reconcile_company_day(date);
                world.reconcile_trading_policies(date);
                world.reconcile_landless_spies(date);
            }
            Visibility => world.refresh_player_visibility(),
        }
    }
    (war, peace)
}
