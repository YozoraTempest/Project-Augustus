// SPDX-License-Identifier: GPL-3.0-only

//! 革命与列强的共享值对象。输入来自同一批已结算的事实，不持有世界或会话。

use crate::GameDate;

/// 标签按世界索引的规范形式传入。灭国复归或重用动态标签时由分配方递增世代。
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CountryInstance {
    pub tag: String,
    pub generation: u64,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RevolutionExpectation {
    pub actor: CountryInstance,
    pub seat_generation: u64,
    pub date: GameDate,
    pub scenario_version: u64,
    pub action_sequence: u64,
    pub quote_token: u64,
}

impl RevolutionExpectation {
    /// current 由服务端按当前席位和动作生成。通过后仍须重算行动资格。
    pub fn validate(&self, current: &Self) -> Result<(), RevolutionBlock> {
        if self.actor != current.actor {
            return Err(RevolutionBlock::StaleCountry);
        }
        if self.seat_generation != current.seat_generation {
            return Err(RevolutionBlock::StaleSeat);
        }
        if self.date != current.date
            || self.scenario_version != current.scenario_version
            || self.action_sequence != current.action_sequence
            || self.quote_token != current.quote_token
        {
            return Err(RevolutionBlock::StaleQuote);
        }
        Ok(())
    }
}

/// 绝对点数的千分之一，允许热忱等来源为负。比例另以 permille 表示。
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord,
)]
pub struct MilliPoints(pub i32);

impl MilliPoints {
    pub const ONE: Self = Self(1_000);
}

/// 省传播和操练等 0 到 100 点的进度。读入越界值时拒绝，推进到终点时封顶。
#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord,
)]
#[serde(try_from = "MilliPoints")]
pub struct Progress(MilliPoints);

impl Progress {
    pub const ZERO: Self = Self(MilliPoints(0));
    pub const COMPLETE: Self = Self(MilliPoints(100 * MilliPoints::ONE.0));

    pub fn points(self) -> MilliPoints {
        self.0
    }

    pub fn advance(self, gain: MilliPoints) -> Result<Self, RevolutionError> {
        if gain.0 < 0 {
            return Err(RevolutionError::NegativeGain);
        }
        let remaining = Self::COMPLETE.points().0 - self.points().0;
        Ok(Self(MilliPoints(self.points().0 + gain.0.min(remaining))))
    }
}

impl TryFrom<MilliPoints> for Progress {
    type Error = RevolutionError;

    fn try_from(points: MilliPoints) -> Result<Self, Self::Error> {
        if !(Self::ZERO.points()..=Self::COMPLETE.points()).contains(&points) {
            return Err(RevolutionError::InvalidProgress);
        }
        Ok(Self(points))
    }
}

/// 全球生命周期。目标空缺、中心暂时熄灭都不代表永久终局。
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevolutionPhase {
    Dormant,
    Active,
    Extinguished,
    Ended,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveAuthority {
    None,
    Absolutism,
    Zeal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetChangeCause {
    Embrace,
    Disaster,
    Script,
    Claim,
    Annexation,
    LostRevolutionaryGovernment,
    Defeat,
    Dismantled,
}

#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, thiserror::Error,
)]
pub enum RevolutionBlock {
    #[error("revolution.unavailable")]
    Unavailable,
    #[error("revolution.stale_country")]
    StaleCountry,
    #[error("revolution.stale_seat")]
    StaleSeat,
    #[error("revolution.stale_quote")]
    StaleQuote,
    #[error("revolution.stale_target")]
    StaleTarget,
    #[error("revolution.ended")]
    Ended,
    #[error("revolution.had_revolution")]
    HadRevolution,
    #[error("revolution.already_revolutionary")]
    AlreadyRevolutionary,
    #[error("revolution.active_disaster")]
    ActiveDisaster,
    #[error("revolution.ineligible_government")]
    IneligibleGovernment,
    #[error("revolution.colonial_subject")]
    ColonialSubject,
    #[error("revolution.insufficient_spread")]
    InsufficientSpread,
    #[error("revolution.insufficient_development")]
    InsufficientDevelopment,
    #[error("revolution.not_revolutionary")]
    NotRevolutionary,
    #[error("revolution.not_great_power")]
    NotGreatPower,
    #[error("revolution.already_target")]
    AlreadyTarget,
    #[error("revolution.insufficient_zeal")]
    InsufficientZeal,
    #[error("revolution.target_not_weaker")]
    TargetNotWeaker,
    #[error("revolution.claim_cooldown")]
    ClaimCooldown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RevolutionError {
    #[error("revolution.invalid_progress")]
    InvalidProgress,
    #[error("revolution.negative_gain")]
    NegativeGain,
    #[error("great_powers.development_overflow")]
    DevelopmentOverflow,
    #[error("great_powers.conflicting_subject")]
    ConflictingSubject,
    #[error("great_powers.duplicate_country")]
    DuplicateCountry,
    #[error("great_powers.date_out_of_range")]
    DateOutOfRange,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevolutionRules {
    pub spread_slots: u32,
    pub daily_spread: MilliPoints,
    pub embrace_min_spread: Progress,
    pub embrace_min_development: u64,
    pub zeal_per_spread_development: MilliPoints,
    pub zeal_per_strengthening: MilliPoints,
    pub zeal_per_lost_war: MilliPoints,
    pub zeal_per_wartime_rebel_development: MilliPoints,
    pub zeal_per_rebel_development: MilliPoints,
    pub claim_min_zeal: MilliPoints,
    pub claim_cooldown_months: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct GreatPowerRules {
    pub seats: usize,
    pub grace_years: u16,
    pub subject_contribution_permille: u16,
}

impl Default for GreatPowerRules {
    fn default() -> Self {
        Self {
            seats: 8,
            grace_years: 5,
            subject_contribution_permille: 500,
        }
    }
}

/// 朝贡关系独立于普通附庸，允许单独参榜，不计入宗主的发展。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountryStatus {
    Independent,
    Tributary,
    Subject,
    Extinct,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectDevelopment {
    pub subject: CountryInstance,
    pub overlord: CountryInstance,
    pub development: u64,
    pub tributary: bool,
}

/// 发展取有主陆地原始单位，惩罚仅取当日思潮来源。属国发展不含下级属国。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreInput {
    pub country: CountryInstance,
    pub status: CountryStatus,
    pub own_development: u64,
    pub subjects: Vec<SubjectDevelopment>,
    pub institution_penalty_permille: u32,
}

#[cfg(test)]
mod f00_types {
    use super::*;

    #[test]
    fn quote_cannot_follow_a_reused_tag_or_transferred_seat() {
        let quote = RevolutionExpectation {
            actor: CountryInstance {
                tag: "C01".into(),
                generation: 1,
            },
            seat_generation: 3,
            date: GameDate::new(1740, 1, 1).unwrap(),
            scenario_version: 4,
            action_sequence: 6,
            quote_token: 12,
        };
        let mut current = quote.clone();
        current.actor.generation += 1;
        assert_eq!(quote.validate(&current), Err(RevolutionBlock::StaleCountry));
        assert_eq!(current.validate(&current), Ok(()));
        current.actor = quote.actor.clone();
        current.seat_generation += 1;
        assert_eq!(quote.validate(&current), Err(RevolutionBlock::StaleSeat));
        current.seat_generation = quote.seat_generation;
        current.action_sequence += 1;
        assert_eq!(quote.validate(&current), Err(RevolutionBlock::StaleQuote));
    }

    #[test]
    fn progress_caps_daily_gain_but_rejects_invalid_history() {
        let last_day = Progress::try_from(MilliPoints(99_001)).unwrap();
        assert_eq!(
            last_day.advance(MilliPoints::ONE).unwrap().points(),
            MilliPoints(100_000)
        );
        assert_eq!(
            Progress::ZERO.advance(MilliPoints::ONE).unwrap().points(),
            MilliPoints(1_000)
        );
        assert_eq!(
            last_day.advance(MilliPoints(-1)),
            Err(RevolutionError::NegativeGain)
        );
        for invalid in [-1, 100_001] {
            assert_eq!(
                Progress::try_from(MilliPoints(invalid)),
                Err(RevolutionError::InvalidProgress)
            );
        }
    }
}
