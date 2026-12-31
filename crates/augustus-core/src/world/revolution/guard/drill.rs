// SPDX-License-Identifier: GPL-3.0-only

use super::RegimentClass;
use crate::{
    GameDate, Money,
    revolution_types::{MilliPoints, Progress},
};
use serde::{Deserialize, Serialize};

/// 日期同时表达开关，无法产生已停练却残留开始日的状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmyDrill {
    started_on: Option<GameDate>,
}

#[derive(Clone, Copy)]
pub struct DrillAccess {
    pub enabled: bool,
    pub has_leader: bool,
    pub owned_and_controlled: bool,
    pub has_eligible_regiment: bool,
    /// 军令层排除移动、附属行军、运输、战斗、撤退、流放及不可行动状态。
    pub stationary_and_available: bool,
}

impl ArmyDrill {
    pub fn set(&mut self, date: GameDate, requested: bool, access: DrillAccess) {
        if requested
            && access.enabled
            && access.has_leader
            && access.owned_and_controlled
            && access.has_eligible_regiment
            && access.stationary_and_available
        {
            self.started_on.get_or_insert(date);
        } else {
            self.started_on = None;
        }
    }

    pub fn drilling(self) -> bool {
        self.started_on.is_some()
    }

    pub fn morale_cap(self, normal: Money, drilling_factor: Money) -> Money {
        if self.drilling() {
            normal * drilling_factor
        } else {
            normal
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DrillModifiers {
    pub gain_permille: i32,
    pub decay_permille: i32,
}

#[derive(Clone, Copy)]
pub struct DrillRates {
    /// 两个年率均为正的千分点数，方向由当月是否有效操练决定。
    pub yearly_gain: MilliPoints,
    pub yearly_decay: MilliPoints,
    pub common: DrillModifiers,
    pub guard: DrillModifiers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drill {
    progress: Progress,
    /// 年率按千分比修正后分摊到 12 个月，未满一个千分点的部分留至下月。
    remainder: i64,
}

const DENOMINATOR: i64 = 12 * 1000;
const MAX_DRILL: i32 = 100 * MilliPoints::ONE.0;

impl Drill {
    pub fn capture(self) -> (i32, i64) {
        (self.progress.points().0, self.remainder)
    }

    pub fn restore((milli, remainder): (i32, i64)) -> Option<Self> {
        if remainder.unsigned_abs() >= DENOMINATOR as u64
            || (milli == 0 && remainder < 0)
            || (milli == MAX_DRILL && remainder > 0)
        {
            return None;
        }
        Some(Self {
            progress: Progress::try_from(MilliPoints(milli)).ok()?,
            remainder,
        })
    }

    pub fn progress(self) -> Progress {
        self.progress
    }

    /// 在军事域月游标推进时对每团调用一次。非合格团和停练团只结算衰减。
    pub fn settle(&mut self, rates: DrillRates, class: RegimentClass, training: bool) {
        let guard = class.guard_only(rates.guard);
        let (annual, common, special) = if training {
            (
                rates.yearly_gain.0,
                rates.common.gain_permille,
                guard.gain_permille,
            )
        } else {
            (
                -rates.yearly_decay.0,
                rates.common.decay_permille,
                guard.decay_permille,
            )
        };
        let factor = (1000 + i64::from(common) + i64::from(special)).max(0);
        let total = i64::from(annual) * factor + self.remainder;
        let next = i64::from(self.progress.points().0) + total / DENOMINATOR;
        let milli = next.clamp(0, i64::from(MAX_DRILL)) as i32;
        let mut remainder = total % DENOMINATOR;
        if (milli == 0 && remainder < 0) || (milli == MAX_DRILL && remainder > 0) {
            remainder = 0;
        }
        *self = Self::restore((milli, remainder)).expect("bounded drill");
    }

    /// survivors 已扣除伤亡。零操练新兵仅按本次实补人数稀释一次，余量一同加权。
    pub fn reinforce(&mut self, survivors: u32, added: u32) {
        if added == 0 {
            return;
        }
        let total = i64::from(self.progress.points().0) * DENOMINATOR + self.remainder;
        let diluted = total * i64::from(survivors) / (i64::from(survivors) + i64::from(added));
        *self = Self::restore(((diluted / DENOMINATOR) as i32, diluted % DENOMINATOR))
            .expect("diluted drill");
    }
}

pub fn movement_factor(regiments: impl IntoIterator<Item = Progress>, full_bonus: Money) -> Money {
    let mut sum = 0_i64;
    let mut count = 0_i64;
    for progress in regiments {
        sum += i64::from(progress.points().0);
        count += 1;
    }
    if count == 0 {
        return Money::ONE;
    }
    Money::ONE + full_bonus * Money::from(sum) / Money::from(count * i64::from(MAX_DRILL))
}

/// 国家职业度以百万分之一为可用余额，与陆军传统分开。余数单位为余额单位的 1/12。
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedBalance", into = "SavedBalance")]
pub struct ProfessionalismSave {
    pub slackening: bool,
    pub ppm: u32,
    pub remainder: Money,
    pub last_month: Option<(i16, u8)>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Professionalism(ProfessionalismSave);

// 未开启沿用原有数字。开启时旧读端无法把对象解作余额，避免静默撤销措施。
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedBalance {
    ppm: SavedPoints,
    remainder: Money,
    last_month: Option<(i16, u8)>,
}
#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum SavedPoints {
    Normal(u32),
    Active { slackening: u32 },
}
impl From<ProfessionalismSave> for SavedBalance {
    fn from(s: ProfessionalismSave) -> Self {
        Self {
            ppm: if s.slackening {
                SavedPoints::Active { slackening: s.ppm }
            } else {
                SavedPoints::Normal(s.ppm)
            },
            remainder: s.remainder,
            last_month: s.last_month,
        }
    }
}
impl From<SavedBalance> for ProfessionalismSave {
    fn from(s: SavedBalance) -> Self {
        let (ppm, slackening) = match s.ppm {
            SavedPoints::Normal(n) => (n, false),
            SavedPoints::Active { slackening: n } => (n, true),
        };
        Self {
            ppm,
            slackening,
            remainder: s.remainder,
            last_month: s.last_month,
        }
    }
}

impl Professionalism {
    pub(super) fn set_slackening(&mut self, enabled: bool) {
        self.0.slackening = enabled;
    }
    pub fn capture(self) -> ProfessionalismSave {
        self.0
    }

    pub fn restore(saved: ProfessionalismSave) -> Option<Self> {
        if saved.ppm > 1_000_000
            || saved.remainder < Money::ZERO
            || saved.remainder >= Money::from(12)
            || (saved.ppm == 1_000_000 && !saved.remainder.is_zero())
            || saved
                .last_month
                .is_some_and(|(year, month)| GameDate::new(year, month, 1).is_none())
        {
            return None;
        }
        Some(Self(saved))
    }

    pub fn balance(self) -> Money {
        Money::new(i64::from(self.0.ppm), 6)
    }

    /// 按剧本上限写入职业度比例。保留操练的月份游标，触及上限后清除小数余量。
    pub(in crate::world) fn set_balance(&mut self, value: Money, limit: Money) {
        let cap = limit.min(Money::ONE);
        let points = value.clamp(Money::ZERO, cap);
        self.0.ppm = u32::try_from((points * Money::from(1_000_000)).trunc())
            .expect("bounded professionalism");
        if points == cap || value < Money::ZERO {
            self.0.remainder = Money::ZERO;
        }
    }

    /// 返回本月是否首次结算，调用方据此推进各团，避免重读存档后重复训练。
    pub fn settle_month(
        &mut self,
        date: GameDate,
        eligible_training: u64,
        land_limit: u64,
        annual_ppm: u32,
    ) -> bool {
        self.settle_with_recruitment(date, eligible_training, land_limit, annual_ppm, Money::ZERO)
    }
    pub(super) fn settle_with_recruitment(
        &mut self,
        date: GameDate,
        eligible_training: u64,
        land_limit: u64,
        annual_ppm: u32,
        annual: Money,
    ) -> bool {
        let month = (date.year(), date.month());
        if self.0.last_month.is_some_and(|last| last >= month) {
            return false;
        }
        self.0.last_month = Some(month);
        if land_limit != 0 || !annual.is_zero() {
            let training = if land_limit == 0 {
                Money::ZERO
            } else {
                Money::from(annual_ppm) * Money::from(eligible_training) / Money::from(land_limit)
            };
            let total = self.0.remainder + training + annual;
            let gain = (total / Money::from(12)).floor();
            let balance = Money::from(self.0.ppm) + gain;
            if balance < Money::ZERO {
                self.0.ppm = 0;
                self.0.remainder = Money::ZERO;
            } else if balance >= Money::from(1_000_000) {
                self.0.ppm = 1_000_000;
                self.0.remainder = Money::ZERO;
            } else {
                self.0.ppm = u32::try_from(balance).expect("bounded professionalism");
                self.0.remainder = total - gain * Money::from(12);
            }
        }
        true
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/world/revolution/guard/drill/f42_drill.rs"]
mod f42_drill;
