// SPDX-License-Identifier: GPL-3.0-only

use std::time::Duration;

use crate::EventSink;
use crate::{GameClock, GameDate, GameSpeed, PeaceAiDecision, WarAiDecision, World};

mod stages;
pub mod timing;
use stages::run_day;

/// 按游戏日推进的结果。决定只供调试读取，不进入世界或存档。
#[derive(Debug)]
pub struct DayAdvance {
    pub days: u32,
    pub decisions: Vec<WarAiDecision>,
    pub peace_decisions: Vec<PeaceAiDecision>,
}

#[derive(Debug, Clone)]
pub struct Simulation {
    clock: GameClock,
    opening_date: GameDate,
    manual_advance_revision: Option<u64>,
}

#[derive(Clone, Copy)]
enum AiControl<'a> {
    Disabled,
    Enabled(&'a [&'a str]),
    Sealed(&'a [&'a str]),
}

impl<'a> AiControl<'a> {
    fn for_player(world: &World, player: &'a Option<&'a str>) -> Self {
        if player.is_some_and(|tag| world.country(tag).is_some()) {
            Self::Enabled(player.as_slice())
        } else {
            Self::Disabled
        }
    }
}

impl Simulation {
    pub fn new(start_date: GameDate) -> Self {
        stages::validate_builtin_plan();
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

    /// 联机校验用的系统编号：平日无 AI、平日有 AI、月初无 AI、月初有 AI。
    pub(crate) fn day_systems() -> [Vec<u16>; 4] {
        stages::system_ids()
    }

    pub(crate) fn from_clock(opening_date: GameDate, clock: GameClock) -> Self {
        stages::validate_builtin_plan();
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

    /// 记录当前档位日结所需的现实时间；由调用方决定何时提交下一日。
    pub fn accrue_time(&mut self, elapsed: Duration) {
        self.clock.accrue_time(elapsed);
    }

    /// 时间与世界变化一起推进；只有真正进入新月份时才为所有国家结算一次。
    /// 不指定玩家时不为任何国家代下命令，既有测试和工具因此保持原样。
    pub fn advance(&mut self, world: &mut World, elapsed: Duration) -> u32 {
        self.advance_for(world, elapsed, None)
    }

    /// 与 [`Self::advance`] 相同，并在每个新游戏日结算后运行战时 AI，月初同时运行非玩家的财政与内政 AI。
    /// 暂停不进入新日期；每个游戏日按同一顺序结算一次。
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
        let ai = AiControl::for_player(world, &player);
        self.clock.advance_with(elapsed, |date| {
            run_day(world, date, ai, self.opening_date, sink.as_deref_mut());
        })
    }

    /// 一次实时调度最多结算一个游戏日，便于在日结之间处理玩家命令。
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
        let ai = AiControl::for_player(world, &player);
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
                AiControl::Enabled(&[]),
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
        self.step_days(world, days, AiControl::Enabled(&[]), sink)
    }

    /// 连续推进指定数量的游戏日，日结顺序与 [`Self::advance_for`] 相同。
    /// 档位保持不变；到达历法末日时自动暂停、清空日内进度，其余日期保留暂停状态和日内进度。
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
        let ai = AiControl::for_player(world, &player);
        self.step_days(world, days, ai, sink)
    }

    /// 结算封帧指定的一个游戏日；None 禁用 AI，空席位列表表示全 AI 观战。
    /// 由调用方决定何时封帧；已到历法末日时返回 false，不改动世界或事件。
    pub(crate) fn advance_sealed_day(
        &mut self,
        world: &mut World,
        human_countries: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> bool {
        if !self.clock.step_sealed_day() {
            return false;
        }
        let ai = human_countries.map_or(AiControl::Disabled, AiControl::Sealed);
        run_day(world, self.clock.date(), ai, self.opening_date, sink);
        true
    }

    pub(crate) fn advance_debug_days(
        &mut self,
        world: &mut World,
        days: u32,
        player: Option<&str>,
        sink: &mut EventSink,
    ) -> DayAdvance {
        self.step_days(
            world,
            days,
            AiControl::Enabled(player.as_slice()),
            Some(sink),
        )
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
