// SPDX-License-Identifier: GPL-3.0-only

use std::time::Duration;

use crate::EventSink;
use crate::{GameClock, GameDate, GameSpeed, PeaceAiDecision, WarAiDecision, World};

mod stages;
use stages::run_day;

#[cfg(test)]
mod reference;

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

    /// 把经过的现实时间记入当前倍速的进度；由调用方选择下一次日结的时机。
    pub fn accrue_time(&mut self, elapsed: Duration) {
        self.clock.accrue_time(elapsed);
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
        let ai = AiControl::for_player(world, &player);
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
    /// 倍速保持不变；到达历法末日时自动暂停、清空日内进度，其余日期保留暂停状态和日内进度。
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
        let ai = human_countries.map_or(AiControl::Disabled, AiControl::Enabled);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, EventType, LandConnection, Money, SavedGame, UnitKind,
        debug::tests::{date, world},
    };

    #[test]
    fn staged_days_match_original_order_through_monthly_arrivals_and_replay() {
        let fixture = world();
        let (mut countries, mut provinces) = fixture.capture_entities();
        countries[1].finances.refund(Money::from(500));
        provinces.get_mut(&1).unwrap().cores.insert("AAA".into());
        let mut workshop = fixture.building_definitions()["workshop"].clone();
        workshop.tax_modifier = Money::ONE;
        let mut rules = crate::save::codec_tests::rules();
        rules.infantry_days = 1;
        rules.starting_army_size = Money::from(2);
        let content = World::new(
            countries,
            provinces,
            1..=7,
            [workshop],
            rules,
            [(1, 2), (1, 3), (2, 3)].map(|(from, to)| LandConnection {
                from,
                to,
                distance: 1,
            }),
        )
        .unwrap();
        let mut staged = content.clone();
        let first = GameDate::new(1444, 11, 30).unwrap();
        let month = first.add_days(1);
        let mut sim = Simulation::new(first);
        assert!(sim.clock().is_paused());
        staged.spawn_starting_armies();
        staged
            .start_construction("AAA", 1, "workshop", GameDate::new(1444, 11, 1).unwrap())
            .unwrap();
        staged
            .start_recruitment("AAA", 1, UnitKind::Infantry, first)
            .unwrap();
        staged.set_fort_mothballed(2, true).unwrap();
        staged.declare_war("AAA", "BBB", first).unwrap();
        let aaa = staged
            .armies()
            .values()
            .find(|army| army.country == "AAA")
            .unwrap()
            .id();
        let bbb = staged
            .armies()
            .values()
            .find(|army| army.country == "BBB")
            .unwrap()
            .id();
        let split = staged.split_army("AAA", aaa, 2).unwrap();
        let reserves = staged.split_army("BBB", bbb, 8).unwrap();
        staged.disband_army("BBB", reserves).unwrap();
        staged.move_army("AAA", aaa, 3, first).unwrap();
        staged.move_army("BBB", bbb, 3, first).unwrap();
        staged.move_army("AAA", split, 2, first).unwrap();

        let mut serial = staged.clone();
        let mut reference_clock = sim.clone();
        let mut staged_events = EventSink::for_commit();
        let mut serial_events = EventSink::for_commit();
        for day in 1..=45 {
            let today = first.add_days(day);
            let result =
                sim.advance_days_with_events(&mut staged, 1, None, Some(&mut staged_events));
            assert_eq!(result.days, 1);
            assert!(reference_clock.clock.step_calendar_day());
            let (war, peace) = reference::run_day_reference(
                &mut serial,
                today,
                AiControl::Disabled,
                first,
                Some(&mut serial_events),
            );
            assert_eq!(
                (result.decisions, result.peace_decisions),
                (war, peace),
                "{today:?}"
            );
            if day == 1 {
                let actual: Vec<_> = staged_events
                    .query(0, None, None)
                    .map(|event| (event.date, event.kind.event_type()))
                    .collect();
                assert!(
                    actual.starts_with(&[
                        (month, EventType::BuildingCompleted),
                        (month, EventType::BattleStarted),
                        (month, EventType::RecruitmentCompleted),
                    ]),
                    "{actual:?}"
                );
            }
            // 序列化状态包含两条骰流、军事编号、日历和探索记录。
            let state =
                |world, sim| serde_json::to_value(SavedGame::capture(world, sim, "AAA")).unwrap();
            assert_eq!(
                state(&staged, &sim),
                state(&serial, &reference_clock),
                "{today:?}"
            );
            let events = staged_events.drain().collect::<Vec<_>>();
            assert_eq!(
                events,
                serial_events.drain().collect::<Vec<_>>(),
                "{today:?}"
            );
            if day == 15 {
                let restored = SavedGame::capture(&staged, &sim, "AAA")
                    .restore(&content)
                    .unwrap();
                (staged, sim) = (restored.world, restored.simulation);
            }
        }
        assert_eq!(
            staged.province(2).unwrap().controller.as_deref(),
            Some("AAA")
        );
        let peace = Command::MakePeace {
            proposer: "AAA".into(),
            target: "BBB".into(),
            provinces: vec![2],
        };
        let today = sim.clock().date();
        staged
            .execute_with_events(peace.clone(), today, Some(&mut staged_events))
            .unwrap();
        serial
            .execute_with_events(peace, today, Some(&mut serial_events))
            .unwrap();
        assert_eq!(staged.province(2).unwrap().owner.as_deref(), Some("AAA"));
        assert_eq!(
            serde_json::to_value(SavedGame::capture(&staged, &sim, "AAA")).unwrap(),
            serde_json::to_value(SavedGame::capture(&serial, &reference_clock, "AAA")).unwrap(),
        );
        assert_eq!(staged_events.into_events(), serial_events.into_events());
    }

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
        let mut serial = passive.clone();
        let mut enabled = Simulation::new(date());
        let mut disabled = Simulation::new(date());
        let mut observer_events = EventSink::for_commit();
        let result =
            enabled.advance_days_observe_with_events(&mut observer, 20, Some(&mut observer_events));
        let legacy = disabled.advance_days_with_events(&mut passive, 20, None, None);
        assert_eq!(result.days, legacy.days);
        assert!(legacy.peace_decisions.is_empty());

        let mut serial_events = EventSink::for_commit();
        let mut war = Vec::new();
        let mut peace = Vec::new();
        for day in 1..=20 {
            let (day_war, day_peace) = reference::run_day_reference(
                &mut serial,
                date().add_days(day),
                AiControl::Enabled(&[]),
                date(),
                Some(&mut serial_events),
            );
            war.extend(day_war);
            peace.extend(day_peace);
        }
        assert_eq!(result.decisions, war);
        assert_eq!(result.peace_decisions, peace);
        assert_eq!(observer_events.into_events(), serial_events.into_events());
        assert_eq!(
            serde_json::to_value(SavedGame::capture_observing(&observer, &enabled)).unwrap(),
            serde_json::to_value(SavedGame::capture_observing(&serial, &enabled)).unwrap(),
        );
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
