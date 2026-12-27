// SPDX-License-Identifier: GPL-3.0-only

use crate::{Money, TimedTask};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub mod resources;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReligionRules {
    #[serde(default)]
    pub union_groups: std::collections::BTreeSet<String>,
    pub faiths: BTreeMap<String, Faith>,
    pub base_tolerance: [i32; 3],
    pub base_missionaries: i32,
    pub base_strength_permille: i32,
    pub strength_penalty_per_dev: i32,
    pub intolerance_tax_permille: i64,
    pub disunity_stability_permille: u32,
}

impl Default for ReligionRules {
    fn default() -> Self {
        Self {
            union_groups: Default::default(),
            faiths: BTreeMap::new(),
            base_tolerance: [3, -2, -3],
            base_missionaries: 1,
            base_strength_permille: 20,
            strength_penalty_per_dev: 1,
            intolerance_tax_permille: 100,
            disunity_stability_permille: 1000,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faith {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_date: Option<crate::GameDate>,
    pub group: String,
    pub tolerance: [i32; 3],
    pub missionaries: i32,
    pub strength_permille: i32,
    pub other_strength_permille: [i32; 2],
    pub maintenance_permille: i32,
    pub unity_permille: i32,
    pub resistance_permille: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversion {
    pub country: String,
    pub target: String,
    pub task: TimedTask,
    pub paid: Money,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ConversionError {
    #[error("Province does not belong to this country")]
    Ownership,
    #[error("Province is occupied")]
    Occupied,
    #[error("Province or state faith is unavailable")]
    UnknownFaith,
    #[error("Province already follows the state faith")]
    SameFaith,
    #[error("Province already has a missionary")]
    AlreadyAssigned,
    #[error("No missionary available")]
    Capacity,
    #[error("Missionary strength is not positive")]
    Strength,
    #[error("Insufficient treasury for conversion")]
    Funds,
    #[error("No missionary assigned by this country")]
    NotAssigned,
    #[error("Completion date is outside the supported calendar")]
    Date,
}

impl ConversionError {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::Ownership => "conversion.ownership",
            Self::Occupied => "conversion.occupied",
            Self::UnknownFaith => "conversion.unknown_faith",
            Self::SameFaith => "conversion.same_faith",
            Self::AlreadyAssigned => "conversion.already_assigned",
            Self::Capacity => "conversion.capacity",
            Self::Strength => "conversion.strength",
            Self::Funds => "conversion.funds",
            Self::NotAssigned => "conversion.not_assigned",
            Self::Date => "conversion.date",
        }
    }
}
