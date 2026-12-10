// SPDX-License-Identifier: GPL-3.0-only

use std::{fmt, time::Duration};

use jomini::common::{Date, PdsDate};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// 游戏使用每年 365 天的历法；日期运算复用 jomini，不依赖显示引擎。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GameDate(Date);

impl GameDate {
    pub fn new(year: i16, month: u8, day: u8) -> Option<Self> {
        if year < 1 {
            return None;
        }
        Date::from_ymd_opt(year, month, day).map(Self)
    }

    pub fn year(self) -> i16 {
        self.0.year()
    }

    pub fn month(self) -> u8 {
        self.0.month()
    }

    pub fn day(self) -> u8 {
        self.0.day()
    }

    pub fn days_until(self, other: Self) -> i32 {
        self.0.days_until(&other.0)
    }

    pub fn checked_add_days(self, days: u32) -> Option<Self> {
        let remaining = self.0.days_until(&Date::from_ymd(i16::MAX, 12, 31));
        (i64::from(days) <= i64::from(remaining)).then(|| self.add_days(days as i32))
    }

    /// 工期按日历月计算；目标月份没有同一天时，使用该月最后一天。
    pub fn checked_add_months(self, months: u32) -> Option<Self> {
        let index = u32::try_from(self.year()).ok()? * 12 + u32::from(self.month() - 1);
        let index = index.checked_add(months)?;
        let year = i16::try_from(index / 12).ok()?;
        let month = (index % 12 + 1) as u8;
        (1..=self.day())
            .rev()
            .find_map(|day| Self::new(year, month, day))
    }

    pub(crate) fn add_days(self, days: i32) -> Self {
        Self(self.0.add_days(days))
    }
}

impl fmt::Display for GameDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.game_fmt().fmt(formatter)
    }
}

// 日期以游戏中使用的年月日文本保存，读取时仍经过历法检查。
impl Serialize for GameDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for GameDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let date = Date::parse(text.as_bytes())
            .ok()
            .and_then(|date| Self::new(date.year(), date.month(), date.day()));
        date.ok_or_else(|| de::Error::custom("core_text"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum GameSpeed {
    One = 1,
    Two,
    Three,
    Four,
    Five,
}

impl GameSpeed {
    pub const fn level(self) -> u32 {
        self as u32
    }

    pub const fn from_level(level: u32) -> Option<Self> {
        match level {
            1 => Some(Self::One),
            2 => Some(Self::Two),
            3 => Some(Self::Three),
            4 => Some(Self::Four),
            5 => Some(Self::Five),
            _ => None,
        }
    }

    /// 返回每个游戏日的最短现实间隔；五档为零，每次调度直接尝试推进一天。
    pub const fn day_interval(self) -> Duration {
        // EU4 1.37.5 Windows: RVA 0x757B09 读 0x1C33E30 的五个浮点秒数。
        Duration::from_millis([2_000, 1_000, 500, 200, 0][self as usize - 1])
    }
}

#[derive(Debug, Clone)]
pub struct GameClock {
    date: GameDate,
    paused: bool,
    speed: GameSpeed,
    // 自上次日结以来的现实时间；实时调度只保留一个待结算日。
    progress: Duration,
}

impl GameClock {
    pub fn new(date: GameDate) -> Self {
        Self {
            date,
            paused: true,
            speed: GameSpeed::Two,
            progress: Duration::ZERO,
        }
    }

    pub fn date(&self) -> GameDate {
        self.date
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused || self.date.0 == Self::last_date();
        if self.paused && self.progress >= self.speed.day_interval() {
            self.progress = Duration::ZERO;
        }
    }

    pub fn speed(&self) -> GameSpeed {
        self.speed
    }

    pub(crate) fn progress(&self) -> Duration {
        self.progress
    }

    /// 返回当前模拟日已走过的比例（0 至 1）；暂停时保持原值，用于插值显示行军位置。
    pub fn day_fraction(&self) -> f64 {
        self.day_fraction_after(Duration::ZERO)
    }

    /// 供显示线程外推行军位置；五档由已提交日期驱动，不预测下一次完成时间。
    pub fn day_fraction_after(&self, elapsed: Duration) -> f64 {
        let interval = self.speed.day_interval();
        if interval.is_zero() {
            return 0.0;
        }
        let progress = self.progress + if self.paused { Duration::ZERO } else { elapsed };
        (progress.as_secs_f64() / interval.as_secs_f64()).min(1.0)
    }

    /// 到下一日可结算还需等待的现实时间；暂停时返回 `None`。
    pub fn time_until_day(&self) -> Option<Duration> {
        (!self.paused).then(|| self.speed.day_interval().saturating_sub(self.progress))
    }

    pub(crate) fn restore(date: GameDate, speed: GameSpeed, progress: Duration) -> Self {
        Self {
            date,
            speed,
            progress,
            // 读取后先暂停，现实中关闭游戏的时间不计入模拟。
            paused: true,
        }
    }

    pub(crate) fn accrue_time(&mut self, elapsed: Duration) {
        if !self.paused {
            self.progress = self
                .progress
                .saturating_add(elapsed)
                .min(self.speed.day_interval());
        }
    }

    pub fn set_speed(&mut self, speed: GameSpeed) {
        if self.speed != speed {
            self.speed = speed;
            self.progress = Duration::ZERO;
        }
    }

    /// 把日期向前推一天；到达历法末日时暂停并清空剩余进度。
    /// 已经停在历法末日时保持原日期并返回 false。
    pub(crate) fn step_calendar_day(&mut self) -> bool {
        let remaining = self.date.0.days_until(&Self::last_date());
        if remaining == 0 {
            return false;
        }
        self.date = self.date.add_days(1);
        if remaining == 1 {
            self.paused = true;
            self.progress = Duration::ZERO;
        }
        true
    }

    /// 消费一个已封好的推进帧；本机墙钟从新的游戏日重新计时。
    pub(crate) fn step_sealed_day(&mut self) -> bool {
        if !self.step_calendar_day() {
            return false;
        }
        self.progress = Duration::ZERO;
        true
    }

    /// 批量消费传入的现实时间；五档不从时间推算天数，每次调用推进至多一天。
    pub fn advance(&mut self, elapsed: Duration) -> u32 {
        self.advance_with(elapsed, |_| {})
    }

    pub(crate) fn advance_with(
        &mut self,
        elapsed: Duration,
        mut on_day: impl FnMut(GameDate),
    ) -> u32 {
        if self.paused {
            return 0;
        }
        let interval = self.speed.day_interval();
        if interval.is_zero() {
            return self.advance_at_most_one_day(elapsed, on_day);
        }
        let nanos = self.progress.saturating_add(elapsed).as_nanos();
        let remaining = self.date.0.days_until(&Self::last_date()) as u64;
        let days = (nanos / interval.as_nanos()).min(u128::from(remaining)) as u32;
        // 逐日交给模拟层处理，单帧跨月或跨年时也不会遗漏任何月初。
        for _ in 0..days {
            self.date = self.date.add_days(1);
            on_day(self.date);
        }
        self.progress = Duration::from_nanos((nanos % interval.as_nanos()) as u64);
        // 到达日期库支持的末日后停止，不能让日期溢出或倒退。
        if u64::from(days) == remaining {
            self.paused = true;
            self.progress = Duration::ZERO;
        }
        days
    }

    /// 实时调度结算至多一天；本次超出间隔的等待时间不留给下一日。
    pub(crate) fn advance_at_most_one_day(
        &mut self,
        elapsed: Duration,
        mut on_day: impl FnMut(GameDate),
    ) -> u32 {
        self.accrue_time(elapsed);
        if self.time_until_day() != Some(Duration::ZERO) || !self.step_sealed_day() {
            return 0;
        }
        on_day(self.date);
        1
    }

    fn last_date() -> Date {
        Date::from_ymd(i16::MAX, 12, 31)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_speed_levels_at_sixteen_seconds_of_virtual_time() {
        let start = GameDate::new(1444, 11, 11).unwrap();
        for (level, days) in [(1, 8), (2, 16), (3, 32), (4, 80)] {
            let mut clock = GameClock::new(start);
            clock.set_speed(GameSpeed::from_level(level).unwrap());
            clock.set_paused(false);
            for _ in 0..1_600 {
                clock.advance_at_most_one_day(Duration::from_millis(10), |_| {});
            }
            assert_eq!(start.days_until(clock.date()), days, "level {level}");
        }
        let mut clock = GameClock::new(start);
        clock.set_speed(GameSpeed::Five);
        clock.set_paused(false);
        for elapsed in [Duration::ZERO, Duration::from_secs(16), Duration::ZERO] {
            assert_eq!(clock.advance(elapsed), 1);
        }
        assert_eq!(start.days_until(clock.date()), 3);
    }

    #[test]
    fn real_time_loop_drops_backlog_on_day_completion_pause_and_speed_change() {
        let mut clock = GameClock::new(GameDate::new(1444, 11, 11).unwrap());
        clock.set_speed(GameSpeed::Four);
        clock.set_paused(false);
        assert_eq!(
            clock.advance_at_most_one_day(Duration::from_secs(10), |_| {}),
            1
        );
        assert_eq!(clock.time_until_day(), Some(Duration::from_millis(200)));

        clock.accrue_time(Duration::from_millis(50));
        clock.set_paused(true);
        clock.accrue_time(Duration::from_secs(10));
        assert_eq!(clock.time_until_day(), None);
        clock.set_paused(false);
        assert_eq!(clock.time_until_day(), Some(Duration::from_millis(150)));
        clock.accrue_time(Duration::from_secs(10));
        clock.set_paused(true);
        clock.set_paused(false);
        assert_eq!(clock.time_until_day(), Some(Duration::from_millis(200)));

        clock.set_speed(GameSpeed::One);
        clock.accrue_time(Duration::from_secs(10));
        clock.set_speed(GameSpeed::Four);
        assert_eq!(clock.advance_at_most_one_day(Duration::ZERO, |_| {}), 0);
        assert_eq!(
            clock.advance_at_most_one_day(Duration::from_millis(200), |_| {}),
            1
        );
    }
}
