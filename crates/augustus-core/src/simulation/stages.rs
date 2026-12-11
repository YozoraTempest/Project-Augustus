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

use super::{AiControl, EventSink, GameDate, PeaceAiDecision, WarAiDecision, World};

/// 日结系统的稳定编号。编号段对应日初、账本、行军、战争、决策五个阶段。
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u16)]
enum System {
    Clock = 101,
    MobilizeAtStart = 102,
    Bankruptcies = 103,
    DiplomatTasks = 104,
    MonthlyDiplomacy = 201,
    MonthlyFinances = 202,
    Manpower = 203,
    Politics = 204,
    Debt = 205,
    BudgetForecast = 206,
    TributeTerms = 207,
    Sailors = 208,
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
    PeaceAi = 501,
    MobilizeAfterPeaceAi = 502,
    WarAi = 503,
    Visibility = 504,
    NavalAi = 505,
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
    BudgetForecast(Budgets),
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
        (MonthlyDiplomacy, &[DiplomatTasks], Monthly),
        (BudgetForecast, &[MonthlyDiplomacy], Monthly),
        (TributeTerms, &[MonthlyDiplomacy], Monthly),
        (MonthlyFinances, &[BudgetForecast, TributeTerms], Monthly),
        (Manpower, &[MonthlyFinances], Monthly),
        (Sailors, &[Manpower], Monthly),
        (Politics, &[Sailors], Monthly),
        (Debt, &[Politics], Monthly),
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
        (PeaceAi, &[Conversion], MonthlyAi),
        (MobilizeAfterPeaceAi, &[PeaceAi], MonthlyAi),
        (WarAi, &[MobilizeAfterPeaceAi], Ai),
        (NavalAi, &[WarAi], Ai),
        (Visibility, &[NavalAi], Daily),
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
        AiControl::Enabled(humans) => Some(humans),
    };
    let monthly = date.day() == 1;
    let plan = &day_plans()[plan_index(monthly, humans.is_some())];
    let mut war = Vec::new();
    let mut peace = Vec::new();
    let mut budgets = None;
    let mut tribute_terms = None;

    use System::*;
    for step in plan {
        let system = match step {
            Step::Prepare(jobs) => {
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
                        Prepared::BudgetForecast(value) => budgets = Some(value),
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
            }
            MobilizeAtStart => peace = world.mobilize_war_economies(humans.unwrap(), date),
            Bankruptcies => world.expire_bankruptcies(date),
            DiplomatTasks => world.settle_diplomat_tasks(date, sink.as_deref_mut()),
            MonthlyDiplomacy => world.settle_monthly_diplomacy(date, sink.as_deref_mut()),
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
            Politics => world.settle_monthly_politics(),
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
            NavalOperations => world.advance_navy(date),
            Battles => world.resolve_battles(date, sink.as_deref_mut()),
            Occupation => world.tick_occupations(date),
            Sieges => world.tick_sieges(date, sink.as_deref_mut()),
            Coring => world.complete_corings(date, sink.as_deref_mut()),
            Conversion => {
                world.advance_conversions(date);
                world.advance_culture_conversions(date);
            }
            PeaceAi => peace.extend(world.direct_peace_ai(
                humans.unwrap(),
                date,
                opening_date,
                sink.as_deref_mut(),
            )),
            MobilizeAfterPeaceAi => {
                peace.extend(world.mobilize_war_economies(humans.unwrap(), date))
            }
            WarAi => {
                war = world.direct_war_ai_observed(humans.unwrap(), date, sink.as_deref_mut());
            }
            NavalAi => world.direct_naval_ai(humans.unwrap(), date),
            Visibility => world.refresh_player_visibility(),
        }
    }
    (war, peace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use System::{Bankruptcies, Clock, MobilizeAtStart, Visibility};
    use When::Daily;

    #[test]
    fn rejects_invalid_dependencies_and_unordered_world_writers() {
        assert_eq!(
            compile(&[(Clock, &[], Daily), (Clock, &[], Daily)]),
            Err(PlanError::Duplicate(Clock))
        );
        assert_eq!(
            compile(&[(Clock, &[Visibility], Daily)]),
            Err(PlanError::MissingDependency {
                node: Clock,
                after: Visibility
            })
        );
        assert_eq!(
            compile(&[(Clock, &[Visibility], Daily), (Visibility, &[Clock], Daily)]),
            Err(PlanError::Cycle)
        );
        assert_eq!(
            compile(&[
                (Bankruptcies, &[Clock], Daily),
                (MobilizeAtStart, &[Clock], Daily),
                (Clock, &[], Daily),
            ]),
            Err(PlanError::UnorderedWriters(MobilizeAtStart, Bankruptcies))
        );
    }

    #[test]
    fn registration_order_does_not_change_any_day_plan() {
        let mut reversed = SYSTEMS.to_vec();
        reversed.reverse();
        assert_eq!(compile(&reversed).unwrap(), *day_plans());
    }

    #[test]
    fn monthly_preparations_share_a_step_before_the_finance_writer() {
        use System::{BudgetForecast, MonthlyFinances, TributeTerms};

        let plans = compile(&[
            (Clock, &[], Daily),
            (BudgetForecast, &[Clock], Daily),
            (TributeTerms, &[Clock], Daily),
            (MonthlyFinances, &[BudgetForecast, TributeTerms], Daily),
        ])
        .unwrap();
        assert_eq!(
            plans[0],
            [
                Step::Ordered(Clock),
                Step::Prepare(vec![
                    (BudgetForecast, Preparation::BudgetForecast),
                    (TributeTerms, Preparation::TributeTerms)
                ]),
                Step::Ordered(MonthlyFinances),
            ]
        );
        assert_eq!(
            compile(&[
                (Clock, &[], Daily),
                (BudgetForecast, &[Clock], Daily),
                (TributeTerms, &[Clock], Daily),
                (MonthlyFinances, &[BudgetForecast], Daily),
            ]),
            Err(PlanError::UnorderedWriters(TributeTerms, MonthlyFinances))
        );
        assert_eq!(
            compile(&[
                (BudgetForecast, &[], When::Monthly),
                (MonthlyFinances, &[BudgetForecast], Daily),
            ]),
            Err(PlanError::InactivePreparation {
                node: MonthlyFinances,
                after: BudgetForecast
            })
        );
    }

    #[test]
    fn monthly_budget_and_tribute_match_the_sequential_reference() {
        use super::super::{Simulation, reference::run_day_reference};
        use crate::{
            Country, DiplomacyState, SavedGame, SubjectKind,
            compute::testing::{Mode, with_plan},
        };

        let fixture = crate::debug::tests::world();
        let (mut countries, provinces) = fixture.capture_entities();
        countries.extend((0..30).map(|n| Country::new(format!("X{n:02}"))));
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
        let fixture = World::new(
            countries,
            provinces,
            1..=7,
            [],
            crate::save::codec_tests::rules(),
            [],
        )
        .unwrap()
        .with_diplomacy(diplomacy);
        let opening = GameDate::new(1444, 11, 30).unwrap();
        let date = opening.add_days(1);
        let mut reference = fixture.clone();
        let mut expected_events = EventSink::for_commit();
        crate::compute::with_serial(|| {
            run_day_reference(
                &mut reference,
                date,
                AiControl::Disabled,
                opening,
                Some(&mut expected_events),
            )
        });
        let sim = Simulation::new(date);
        let state =
            |world: &World| serde_json::to_value(SavedGame::capture(world, &sim, "AAA")).unwrap();
        let expected = state(&reference);
        for (workers, mode) in [(1, Mode::Serial), (2, Mode::Fixed), (4, Mode::Reversed)] {
            let mut actual = fixture.clone();
            let mut events = EventSink::for_commit();
            with_plan(workers, mode, || {
                run_day(
                    &mut actual,
                    date,
                    AiControl::Disabled,
                    opening,
                    Some(&mut events),
                )
            });
            let settlement = actual
                .country("BBB")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap();
            assert!(settlement.vassal_fee > Money::ZERO);
            assert_eq!(settlement.vassal_fee, settlement.tax * Money::new(1, 1));
            assert_eq!(state(&actual), expected, "{mode:?}");
            assert_eq!(
                events.drain().collect::<Vec<_>>(),
                expected_events
                    .query(0, None, None)
                    .cloned()
                    .collect::<Vec<_>>()
            );
        }
    }
}
