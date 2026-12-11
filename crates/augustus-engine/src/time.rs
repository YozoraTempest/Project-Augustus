// SPDX-License-Identifier: GPL-3.0-only

use std::{fmt, time::Duration};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

const MONTH_LENGTHS: [u8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const DAYS_PER_YEAR: i32 = 365;

/// A date in a calendar with 365 days every year.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GameDate {
    year: i16,
    month: u8,
    day: u8,
}

impl GameDate {
    const LAST: Self = Self {
        year: i16::MAX,
        month: 12,
        day: 31,
    };

    pub fn new(year: i16, month: u8, day: u8) -> Option<Self> {
        if year < 1
            || !(1..=12).contains(&month)
            || !(1..=MONTH_LENGTHS[usize::from(month - 1)]).contains(&day)
        {
            return None;
        }
        Some(Self { year, month, day })
    }

    pub fn year(self) -> i16 {
        self.year
    }
    pub fn month(self) -> u8 {
        self.month
    }
    pub fn day(self) -> u8 {
        self.day
    }

    fn ordinal(self) -> i32 {
        i32::from(self.year) * DAYS_PER_YEAR
            + MONTH_LENGTHS[..usize::from(self.month - 1)]
                .iter()
                .map(|&days| i32::from(days))
                .sum::<i32>()
            + i32::from(self.day)
            - 1
    }

    fn from_ordinal(ordinal: i32) -> Option<Self> {
        let year = i16::try_from(ordinal / DAYS_PER_YEAR).ok()?;
        let mut day = ordinal % DAYS_PER_YEAR;
        for (index, length) in MONTH_LENGTHS.into_iter().enumerate() {
            if day < i32::from(length) {
                return Self::new(year, index as u8 + 1, (day + 1) as u8);
            }
            day -= i32::from(length);
        }
        unreachable!()
    }

    pub fn days_until(self, other: Self) -> i32 {
        other.ordinal() - self.ordinal()
    }

    pub fn checked_add_days(self, days: u32) -> Option<Self> {
        Self::from_ordinal(self.ordinal().checked_add(i32::try_from(days).ok()?)?)
    }

    pub fn previous_day(self) -> Option<Self> {
        Self::from_ordinal(self.ordinal() - 1)
    }

    /// Use the last day of the target month if it has fewer days.
    pub fn checked_add_months(self, months: u32) -> Option<Self> {
        let index = (self.year as u32 * 12 + u32::from(self.month - 1)).checked_add(months)?;
        let year = i16::try_from(index / 12).ok()?;
        let month = (index % 12) as u8;
        Self::new(
            year,
            month + 1,
            self.day.min(MONTH_LENGTHS[usize::from(month)]),
        )
    }

    fn parse(text: &str) -> Option<Self> {
        if !(5..=12).contains(&text.len()) {
            return None;
        }
        if let Some((year, month_day)) = text.split_once('.') {
            let (month, day) = month_day.split_once('.')?;
            let component = |part: &str| {
                if part.len() > 2 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                part.parse::<u8>().ok()
            };
            // The previous reader accepted a leading plus only on its short
            // and four-byte-year input paths.
            if year.starts_with('+') && text.len() != 8 && year.len() != 4 {
                return None;
            }
            return Self::new(year.parse().ok()?, component(month)?, component(day)?);
        }
        // Older saves can carry a date encoded as an hour count with a 5000-year offset.
        if text.starts_with('+') && text.len() != 8 {
            return None;
        }
        let hours = text.parse::<i32>().ok()?;
        if hours <= 0 || hours % 24 != 0 {
            return None;
        }
        Self::from_ordinal(hours / 24 - 5000 * DAYS_PER_YEAR)
    }
}

impl fmt::Debug for GameDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "GameDate(Date {self})")
    }
}

impl fmt::Display for GameDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.year, self.month, self.day)
    }
}

// Store dates in dotted form and validate them on read.
impl Serialize for GameDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for GameDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| de::Error::custom("core_text"))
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

    /// The minimum wall-clock interval per day. At the highest speed, each call can advance one day.
    pub const fn day_interval(self) -> Duration {
        Duration::from_millis([2_000, 1_000, 500, 200, 0][self as usize - 1])
    }
}

#[derive(Debug, Clone)]
pub struct GameClock {
    date: GameDate,
    paused: bool,
    speed: GameSpeed,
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
        self.paused = paused || self.date == GameDate::LAST;
        if self.paused && self.progress >= self.speed.day_interval() {
            self.progress = Duration::ZERO;
        }
    }

    pub fn speed(&self) -> GameSpeed {
        self.speed
    }

    pub fn progress(&self) -> Duration {
        self.progress
    }

    /// Fraction of the current day elapsed, held steady while paused.
    pub fn day_fraction(&self) -> f64 {
        self.day_fraction_after(Duration::ZERO)
    }

    /// Project the current day fraction without advancing the clock.
    pub fn day_fraction_after(&self, elapsed: Duration) -> f64 {
        let interval = self.speed.day_interval();
        if interval.is_zero() {
            return 0.0;
        }
        let progress = self.progress + if self.paused { Duration::ZERO } else { elapsed };
        (progress.as_secs_f64() / interval.as_secs_f64()).min(1.0)
    }

    /// Time until the next day can be processed. Returns `None` while paused.
    pub fn time_until_day(&self) -> Option<Duration> {
        (!self.paused).then(|| self.speed.day_interval().saturating_sub(self.progress))
    }

    pub fn restore(date: GameDate, speed: GameSpeed, progress: Duration) -> Self {
        Self {
            date,
            speed,
            progress,
            paused: true,
        }
    }

    pub fn accrue_time(&mut self, elapsed: Duration) {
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

    /// Advance one calendar day and pause on the last supported date.
    pub fn step_calendar_day(&mut self) -> bool {
        let remaining = self.date.days_until(GameDate::LAST);
        if remaining == 0 {
            return false;
        }
        self.date = self.date.checked_add_days(1).unwrap();
        if remaining == 1 {
            self.paused = true;
            self.progress = Duration::ZERO;
        }
        true
    }

    /// Commit a day and reset wall-clock progress for the new day.
    pub fn step_sealed_day(&mut self) -> bool {
        if !self.step_calendar_day() {
            return false;
        }
        self.progress = Duration::ZERO;
        true
    }

    /// Consume the elapsed time. At the highest speed, advance at most one day per call.
    pub fn advance(&mut self, elapsed: Duration) -> u32 {
        self.advance_with(elapsed, |_| {})
    }

    pub fn advance_with(&mut self, elapsed: Duration, mut on_day: impl FnMut(GameDate)) -> u32 {
        if self.paused {
            return 0;
        }
        let interval = self.speed.day_interval();
        if interval.is_zero() {
            return self.advance_at_most_one_day(elapsed, on_day);
        }
        let nanos = self.progress.saturating_add(elapsed).as_nanos();
        let remaining = self.date.days_until(GameDate::LAST) as u64;
        let days = (nanos / interval.as_nanos()).min(u128::from(remaining)) as u32;
        for _ in 0..days {
            self.date = self.date.checked_add_days(1).unwrap();
            on_day(self.date);
        }
        self.progress = Duration::from_nanos((nanos % interval.as_nanos()) as u64);
        if u64::from(days) == remaining {
            self.paused = true;
            self.progress = Duration::ZERO;
        }
        days
    }

    /// Process at most one day and discard time beyond that day.
    pub fn advance_at_most_one_day(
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_boundaries() {
        let feb = GameDate::new(2000, 2, 28).unwrap();
        let march = GameDate::new(2000, 3, 1).unwrap();
        assert_eq!(feb.checked_add_days(1), Some(march));
        assert_eq!(march.previous_day(), Some(feb));
        assert_eq!(march.days_until(feb), -1);
        assert_eq!(feb.days_until(feb.checked_add_months(12).unwrap()), 365);
        assert_eq!(
            GameDate::new(2000, 1, 31).unwrap().checked_add_months(1),
            Some(feb)
        );
        assert_eq!(
            GameDate::new(2000, 12, 31).unwrap().checked_add_days(1),
            GameDate::new(2001, 1, 1)
        );
        assert_eq!(
            GameDate::new(2000, 12, 31).unwrap().checked_add_months(2),
            GameDate::new(2001, 2, 28)
        );
        assert_eq!(GameDate::LAST.checked_add_days(0), Some(GameDate::LAST));
        assert_eq!(GameDate::LAST.checked_add_days(1), None);
        assert_eq!(GameDate::LAST.checked_add_months(1), None);
        assert_eq!(feb.checked_add_days(u32::MAX), None);
        assert_eq!(feb.checked_add_months(u32::MAX), None);
    }

    #[test]
    fn date_wire_format() {
        for wire in [r#""2000.2.9""#, r#""2000.02.09""#] {
            let date: GameDate = serde_json::from_str(wire).unwrap();
            assert_eq!(date, GameDate::new(2000, 2, 9).unwrap());
            assert_eq!(serde_json::to_string(&date).unwrap(), r#""2000.2.9""#);
        }
        assert_eq!(
            serde_json::from_str::<GameDate>(r#""43808760""#).unwrap(),
            GameDate::new(1, 1, 1).unwrap()
        );
        for wire in [
            r#""2000.2.29""#,
            r#""0.1.1""#,
            r#""32768.1.1""#,
            r#""1.1.1.1""#,
        ] {
            assert!(serde_json::from_str::<GameDate>(wire).is_err());
        }
    }

    #[test]
    fn clock_stops_at_calendar_end() {
        let mut clock = GameClock::new(GameDate::LAST.previous_day().unwrap());
        clock.set_paused(false);
        assert_eq!(clock.advance(Duration::from_secs(10)), 1);
        assert_eq!(clock.date(), GameDate::LAST);
        assert!(clock.is_paused());
        assert_eq!(clock.progress(), Duration::ZERO);
        clock.set_paused(false);
        assert_eq!(clock.advance(Duration::from_secs(10)), 0);
    }
}
