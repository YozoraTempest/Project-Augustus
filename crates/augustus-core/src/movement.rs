// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::GameDate;

/// 无向陆路距离。行军天数按具体军队的最慢兵种速度计算。
#[derive(Debug, Clone, Copy)]
pub struct LandConnection {
    pub from: u32,
    pub to: u32,
    pub distance: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovementLeg {
    pub from: u32,
    pub to: u32,
    pub started_on: GameDate,
    pub arrives_on: GameDate,
}

impl MovementLeg {
    pub fn progress(&self, date: GameDate) -> f64 {
        let total = self.started_on.days_until(self.arrives_on);
        f64::from(self.started_on.days_until(date)).clamp(0.0, f64::from(total)) / f64::from(total)
    }
}

/// 保留整条路线和当前路段；已走过的路段仍用于显示完整行程。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmyMovement {
    pub(crate) legs: Vec<MovementLeg>,
    pub(crate) leg_index: usize,
}

impl ArmyMovement {
    pub fn legs(&self) -> &[MovementLeg] {
        &self.legs
    }

    pub fn leg_index(&self) -> usize {
        self.leg_index
    }

    pub fn current_leg(&self) -> &MovementLeg {
        &self.legs[self.leg_index]
    }

    pub fn destination(&self) -> u32 {
        self.legs.last().expect("core_text").to
    }

    pub fn started_on(&self) -> GameDate {
        self.legs[0].started_on
    }

    pub fn arrives_on(&self) -> GameDate {
        self.legs.last().expect("core_text").arrives_on
    }

    pub fn days_remaining(&self, date: GameDate) -> u32 {
        date.days_until(self.arrives_on()).max(0) as u32
    }

    pub fn progress(&self, date: GameDate) -> f64 {
        let total = self.started_on().days_until(self.arrives_on());
        f64::from(self.started_on().days_until(date)).clamp(0.0, f64::from(total))
            / f64::from(total)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MovementError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("unknown army")]
    UnknownArmy,
    #[error("army belongs to another country")]
    NotPlayerArmy,
    #[error("army is not moving")]
    NotMoving,
    #[error("army is already in the destination province")]
    SameProvince,
    #[error("destination is not an active land province")]
    InvalidDestination,
    #[error("destination is inaccessible")]
    NoAccess,
    #[error("no traversable land route to destination")]
    NoRoute,
    #[error("enemy fort zone of control blocks the route")]
    FortZone,
    #[error("enemy fleet blocks the strait")]
    StraitBlockade,
    #[error("arrival date is outside the game calendar")]
    DateOutOfRange,
    #[error("army is engaged in battle")]
    InBattle,
    #[error("army is retreating")]
    Retreating,
    #[error("army is not in battle")]
    NotInBattle,
    #[error("deliberate retreat is locked before twelve battle days")]
    RetreatLocked,
    #[error("no legal retreat route")]
    NoRetreatRoute,
    #[error("exiled army must return to an owned province")]
    ExileDestination,
    #[error("exiled army cannot cancel its return movement")]
    Exiled,
}

impl MovementError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "movement.unknown_country",
            Self::UnknownArmy => "movement.unknown_army",
            Self::NotPlayerArmy => "movement.not_player_army",
            Self::NotMoving => "movement.not_moving",
            Self::SameProvince => "movement.same_province",
            Self::InvalidDestination => "movement.invalid_destination",
            Self::NoAccess => "movement.no_access",
            Self::NoRoute => "movement.no_route",
            Self::FortZone => "movement.fort_zone",
            Self::StraitBlockade => "movement.strait_blockade",
            Self::DateOutOfRange => "movement.date_out_of_range",
            Self::InBattle => "movement.in_battle",
            Self::Retreating => "movement.retreating",
            Self::NotInBattle => "movement.not_in_battle",
            Self::RetreatLocked => "movement.retreat_locked",
            Self::NoRetreatRoute => "movement.no_retreat_route",
            Self::ExileDestination => "movement.exile_destination",
            Self::Exiled => "movement.exiled",
        }
    }
}
