// SPDX-License-Identifier: GPL-3.0-only

use crate::Money;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmyDisbandQuote {
    pub regiment_count: usize,
    pub strength: u64,
    pub monthly_maintenance: Money,
    pub manpower_returned: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ArmyOrganizationError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("unknown army")]
    UnknownArmy,
    #[error("army belongs to another country")]
    NotPlayerArmy,
    #[error("army must be stationary")]
    ArmyMoving,
    #[error("army is engaged in battle")]
    InBattle,
    #[error("armies must be stationary in the same province")]
    DifferentProvince,
    #[error("no source armies selected")]
    NothingToMerge,
    #[error("merge list contains a duplicate or target army")]
    DuplicateArmy,
    #[error("split count must leave at least one regiment in the original army")]
    InvalidRegimentCount,
    #[error("army identifier limit reached")]
    ArmyLimit,
}

impl ArmyOrganizationError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "organization.unknown_country",
            Self::UnknownArmy => "organization.unknown_army",
            Self::NotPlayerArmy => "organization.not_player_army",
            Self::ArmyMoving => "organization.army_moving",
            Self::InBattle => "organization.in_battle",
            Self::DifferentProvince => "organization.different_province",
            Self::NothingToMerge => "organization.nothing_to_merge",
            Self::DuplicateArmy => "organization.duplicate_army",
            Self::InvalidRegimentCount => "organization.invalid_regiment_count",
            Self::ArmyLimit => "organization.army_limit",
        }
    }
}
