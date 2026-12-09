// SPDX-License-Identifier: GPL-3.0-only

use std::time::Duration;

use crate::EventSink;
use crate::{GameClock, GameDate, GameSpeed, PeaceAiDecision, WarAiDecision, World};

/// 按游戏日推进的结果。决定只供调试读取，不进入世界或存档。
#[derive(Debug)]
pub struct DayAdvance {
    pub days: u32,
    pub decisions: Vec<WarAiDecision>,
    pub peace_decisions: Vec<PeaceAiDecision>,
}

#[derive(Debug)]
pub struct Simulation {
    clock: GameClock,
    opening_date: GameDate,
    manual_advance_revision: Option<u64>,
}

#[derive(Clone, Copy)]
enum AiControl<'a> {
    Disabled,
    Enabled { player: Option<&'a str> },
}

impl<'a> AiControl<'a> {
    fn for_player(world: &World, player: Option<&'a str>) -> Self {
        match player.filter(|tag| world.country(tag).is_some()) {
            Some(player) => Self::Enabled {
                player: Some(player),
            },
            None => Self::Disabled,
        }
    }
}

impl Simulation {
    pub fn new(start_date: GameDate) -> Self {
        Self {
            clock: GameClock::new(start_date),
            opening_date: start_date,
            manual_advance_revision: None,
        }
    }

    pub fn clock(&self) -> &GameClock {
        &self.clock
    }

    /// Revision of the latest explicit advance, separate from real-time clock advancement.
    pub fn manual_advance_revision(&self) -> Option<u64> {
        self.manual_advance_revision
    }

    pub(crate) fn opening_date(&self) -> GameDate {
        self.opening_date
    }

    pub(crate) fn from_clock(opening_date: GameDate, clock: GameClock) -> Self {
        Self {
            opening_date,
            clock,
            manual_advance_revision: None,
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.clock.set_paused(paused);
    }

    pub fn set_speed(&mut self, speed: GameSpeed) {
        self.clock.set_speed(speed);
    }

    /// 时间与世界变化一起推进；只有真正进入新月份时才为所有国家结算一次。
    /// 不指定玩家时不为任何国家代下命令，既有测试和工具因此保持原样。
    pub fn advance(&mut self, world: &mut World, elapsed: Duration) -> u32 {
        self.advance_for(world, elapsed, None)
    }

    /// 与 [`Self::advance`] 相同，并在每个新游戏日结算后运行战时 AI，月初同时运行非玩家的财政与内政 AI。
    /// 暂停不进入新日期；倍速只改变同一段现实时间跨过的日期数，不会把同一天结算两次。
    pub fn advance_for(
        &mut self,
        world: &mut World,
        elapsed: Duration,
        player: Option<&str>,
    ) -> u32 {
        self.advance_for_with_events(world, elapsed, player, None)
    }

    pub fn advance_for_with_events(
        &mut self,
        world: &mut World,
        elapsed: Duration,
        player: Option<&str>,
        mut sink: Option<&mut EventSink>,
    ) -> u32 {
        let ai = AiControl::for_player(world, player);
        self.clock.advance_with(elapsed, |date| {
            run_day(world, date, ai, self.opening_date, sink.as_deref_mut());
        })
    }

    /// 界面每一帧最多结算一个游戏日，避免卡顿时在主线程上连跨多天。
    pub fn advance_one_day_for(
        &mut self,
        world: &mut World,
        elapsed: Duration,
        player: Option<&str>,
    ) -> u32 {
        self.advance_one_day_for_with_events(world, elapsed, player, None)
    }

    pub fn advance_one_day_for_with_events(
        &mut self,
        world: &mut World,
        elapsed: Duration,
        player: Option<&str>,
        mut sink: Option<&mut EventSink>,
    ) -> u32 {
        let ai = AiControl::for_player(world, player);
        self.clock.advance_at_most_one_day(elapsed, |date| {
            run_day(world, date, ai, self.opening_date, sink.as_deref_mut());
        })
    }

    /// Advance the real-time clock by at most one day with every country AI-controlled.
    pub fn advance_one_day_observe_with_events(
        &mut self,
        world: &mut World,
        elapsed: Duration,
        mut sink: Option<&mut EventSink>,
    ) -> u32 {
        self.clock.advance_at_most_one_day(elapsed, |date| {
            run_day(
                world,
                date,
                AiControl::Enabled { player: None },
                self.opening_date,
                sink.as_deref_mut(),
            );
        })
    }

    /// Explicit observer advancement. `advance_days_with_events(..., None, ...)` still disables AI.
    pub fn advance_days_observe_with_events(
        &mut self,
        world: &mut World,
        days: u32,
        sink: Option<&mut EventSink>,
    ) -> DayAdvance {
        self.step_days(world, days, AiControl::Enabled { player: None }, sink)
    }

    /// 连续推进指定数量的游戏日。暂停、倍速和日内进度都保持原样。
    /// 每日结算顺序与 [`Self::advance_for`] 相同。
    pub fn advance_days(
        &mut self,
        world: &mut World,
        days: u32,
        player: Option<&str>,
    ) -> DayAdvance {
        self.advance_days_with_events(world, days, player, None)
    }

    pub fn advance_days_with_events(
        &mut self,
        world: &mut World,
        days: u32,
        player: Option<&str>,
        sink: Option<&mut EventSink>,
    ) -> DayAdvance {
        let ai = AiControl::for_player(world, player);
        self.step_days(world, days, ai, sink)
    }

    pub(crate) fn advance_debug_days(
        &mut self,
        world: &mut World,
        days: u32,
        player: Option<&str>,
        sink: &mut EventSink,
    ) -> DayAdvance {
        self.step_days(world, days, AiControl::Enabled { player }, Some(sink))
    }

    fn step_days(
        &mut self,
        world: &mut World,
        days: u32,
        ai: AiControl<'_>,
        mut sink: Option<&mut EventSink>,
    ) -> DayAdvance {
        let mut decisions = Vec::new();
        let mut peace_decisions = Vec::new();
        let mut advanced = 0;
        for _ in 0..days {
            if !self.clock.step_calendar_day() {
                break;
            }
            let (war, peace) = run_day(
                world,
                self.clock.date(),
                ai,
                self.opening_date,
                sink.as_deref_mut(),
            );
            decisions.extend(war);
            peace_decisions.extend(peace);
            advanced += 1;
        }
        if advanced > 0 {
            self.manual_advance_revision = Some(world.change_log().revision);
        }
        DayAdvance {
            days: advanced,
            decisions,
            peace_decisions,
        }
    }
}

/// 进入新游戏日之后的结算，返回战时和内政决定。
fn run_day(
    world: &mut World,
    date: GameDate,
    ai: AiControl<'_>,
    opening_date: GameDate,
    mut sink: Option<&mut EventSink>,
) -> (Vec<WarAiDecision>, Vec<PeaceAiDecision>) {
    world.change_log.mark(crate::DirtyDomains::CLOCK);
    world.change_log.month_ticked |= date.day() == 1;
    let mut peace = match ai {
        AiControl::Disabled => Vec::new(),
        AiControl::Enabled { player } => world.mobilize_war_economies(player, date),
    };
    world.expire_bankruptcies(date);
    world.settle_diplomat_returns(date);
    world.settle_claims(date, sink.as_deref_mut());
    if date.day() == 1 {
        world.settle_monthly_diplomacy(date);
        world.settle_coalitions(date, sink.as_deref_mut());
        let budgets = world.settle_monthly_finances(date);
        world.recover_monthly_manpower();
        world.settle_monthly_politics();
        for (tag, budget) in budgets {
            world.settle_country_debt(
                &tag,
                budget.tax + budget.production,
                date,
                sink.as_deref_mut(),
            );
        }
    }
    // 月初先结算上月收支，再完成当天建设，避免新项目影响上月账目。
    world.complete_constructions(date, sink.as_deref_mut());
    // 先抵达再结算补给，当天完成的招募不计入这次损耗。
    world.complete_movements(date, sink.as_deref_mut());
    if date.day() == 1 {
        // 损耗先按抵达后的省份扣减兵力，再用本月恢复的人力补员。
        world.settle_attrition(date);
        // 交战中的军队不恢复。当天才会接战的军队先恢复再开战。
        world.recover_monthly_morale();
        world.reinforce_armies();
        world.reinforce_garrisons();
    }
    world.complete_recruitments(date, sink.as_deref_mut());
    // 行军、损耗和招募落地后，同一日期只结算一次。
    world.resolve_battles(date, sink.as_deref_mut());
    // 交战结算之后才推进占领：撤退离开的军队不再计进度，当天仍在进行的战斗也不会完成占领。
    world.tick_occupations(date);
    world.tick_sieges(date, sink.as_deref_mut());
    world.complete_corings(date, sink.as_deref_mut());
    if date.day() == 1
        && let AiControl::Enabled { player } = ai
    {
        peace.extend(world.direct_peace_ai(player, date, opening_date, sink.as_deref_mut()));
        peace.extend(world.mobilize_war_economies(player, date));
    }
    let war = match ai {
        AiControl::Disabled => Vec::new(),
        AiControl::Enabled { player } => world.direct_war_ai_observed(player, date, sink),
    };
    (war, peace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::tests::{date, world};

    #[test]
    fn observer_runs_ai_while_legacy_none_leaves_it_disabled() {
        let mut passive = world();
        passive
            .country_mut("BBB")
            .unwrap()
            .finances
            .refund(crate::Money::from(500));
        let mut observer = passive.clone();
        let mut realtime = passive.clone();
        let mut enabled = Simulation::new(date());
        let mut disabled = Simulation::new(date());
        let result = enabled.advance_days_observe_with_events(&mut observer, 20, None);
        let legacy = disabled.advance_days_with_events(&mut passive, 20, None, None);
        assert_eq!(result.days, legacy.days);
        assert!(legacy.peace_decisions.is_empty());
        assert!(
            result
                .peace_decisions
                .iter()
                .any(|decision| decision.country == "AAA")
        );
        assert!(
            result
                .peace_decisions
                .iter()
                .any(|decision| decision.country == "BBB")
        );

        let mut enabled = Simulation::new(date());
        enabled.set_paused(false);
        let mut sink = EventSink::default();
        for _ in 0..20 {
            assert_eq!(
                enabled.advance_one_day_observe_with_events(
                    &mut realtime,
                    Duration::from_secs(1),
                    Some(&mut sink)
                ),
                1
            );
        }
        assert_eq!(enabled.clock().date(), disabled.clock().date());
        assert_eq!(
            realtime.country("AAA").unwrap().finances.treasury(),
            observer.country("AAA").unwrap().finances.treasury()
        );
        assert_ne!(
            realtime.country("AAA").unwrap().finances.treasury(),
            passive.country("AAA").unwrap().finances.treasury()
        );
    }
}
