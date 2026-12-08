// SPDX-License-Identifier: GPL-3.0-only

use std::time::Duration;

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
}

impl Simulation {
    pub fn new(start_date: GameDate) -> Self {
        Self {
            clock: GameClock::new(start_date),
            opening_date: start_date,
        }
    }

    pub fn clock(&self) -> &GameClock {
        &self.clock
    }

    pub(crate) fn opening_date(&self) -> GameDate {
        self.opening_date
    }

    pub(crate) fn from_clock(opening_date: GameDate, clock: GameClock) -> Self {
        Self {
            opening_date,
            clock,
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
        self.clock.advance_with(elapsed, |date| {
            run_day(world, date, player, self.opening_date);
        })
    }

    /// 界面每一帧最多结算一个游戏日，避免卡顿时在主线程上连跨多天。
    pub fn advance_one_day_for(
        &mut self,
        world: &mut World,
        elapsed: Duration,
        player: Option<&str>,
    ) -> u32 {
        self.clock.advance_at_most_one_day(elapsed, |date| {
            run_day(world, date, player, self.opening_date);
        })
    }

    /// 连续推进指定数量的游戏日。暂停、倍速和日内进度都保持原样。
    /// 每日结算顺序与 [`Self::advance_for`] 相同。
    pub fn advance_days(
        &mut self,
        world: &mut World,
        days: u32,
        player: Option<&str>,
    ) -> DayAdvance {
        let mut decisions = Vec::new();
        let mut peace_decisions = Vec::new();
        let mut advanced = 0;
        for _ in 0..days {
            if !self.clock.step_calendar_day() {
                break;
            }
            let (war, peace) = run_day(world, self.clock.date(), player, self.opening_date);
            decisions.extend(war);
            peace_decisions.extend(peace);
            advanced += 1;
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
    player: Option<&str>,
    opening_date: GameDate,
) -> (Vec<WarAiDecision>, Vec<PeaceAiDecision>) {
    let player = player.filter(|tag| world.country(tag).is_some());
    let mut peace = player.map_or_else(Vec::new, |tag| world.mobilize_war_economies(tag, date));
    world.expire_bankruptcies(date);
    if date.day() == 1 {
        let budgets = world.settle_monthly_finances(date);
        world.recover_monthly_manpower();
        world.settle_monthly_politics();
        for (tag, budget) in budgets {
            world.settle_country_debt(&tag, budget.tax + budget.production, date);
        }
    }
    // 月初先结算上月收支，再完成当天建设，避免新项目影响上月账目。
    world.complete_constructions(date);
    // 先抵达再结算补给，当天完成的招募不计入这次损耗。
    world.complete_movements(date);
    if date.day() == 1 {
        // 损耗先按抵达后的省份扣减兵力，再用本月恢复的人力补员。
        world.settle_attrition(date);
        // 交战中的军队不恢复。当天才会接战的军队先恢复再开战。
        world.recover_monthly_morale();
        world.reinforce_armies();
        world.reinforce_garrisons();
    }
    world.complete_recruitments(date);
    // 行军、损耗和招募落地后，同一日期只结算一次。
    world.resolve_battles(date);
    // 交战结算之后才推进占领：撤退离开的军队不再计进度，当天仍在进行的战斗也不会完成占领。
    world.tick_occupations(date);
    world.tick_sieges(date);
    world.complete_corings(date);
    if date.day() == 1
        && let Some(player) = player
    {
        peace.extend(world.direct_peace_ai(player, date, opening_date));
        peace.extend(world.mobilize_war_economies(player, date));
    }
    (world.direct_war_ai(player, date), peace)
}
