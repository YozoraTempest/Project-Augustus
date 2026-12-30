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
    #[serde(default)]
    pub schools: BTreeMap<String, ReligiousSchool>,
    pub base_tolerance: [i32; 3],
    pub base_missionaries: i32,
    pub base_strength_permille: i32,
    pub strength_penalty_per_dev: i32,
    pub maintenance_base: Money,
    pub maintenance_per_dev: Money,
    pub maintenance_dev_cap: u32,
    pub maintenance_autonomy_base: Money,
    pub maintenance_autonomy_factor: Money,
    pub maintenance_per_inflation: Money,
    pub maintenance_yearly: Money,
    pub maintenance_start_year: i16,
    pub tolerance_unrest: Money,
    pub intolerance_unrest: Money,
    pub intolerance_goods_permille: i64,
    pub intolerance_tax_permille: i64,
    pub disunity_stability_permille: u32,
}

impl ReligionRules {
    pub fn group_of(&self, faith: &str) -> Option<&str> {
        Some(&self.faiths.get(faith)?.group)
    }

    /// Resolve ROOT only when requested. Missing definitions stay unknown under NOT.
    pub fn matches_group<'a>(
        &self,
        faith: &str,
        expected: &str,
        root_faith: impl FnOnce() -> Option<&'a str>,
    ) -> Option<bool> {
        let group = self.group_of(faith)?;
        let target = if expected.eq_ignore_ascii_case("root") {
            self.group_of(root_faith()?)?
        } else {
            expected
        };
        Some(group == target)
    }
}

impl Default for ReligionRules {
    fn default() -> Self {
        Self {
            union_groups: Default::default(),
            faiths: BTreeMap::new(),
            schools: BTreeMap::new(),
            base_tolerance: [3, -2, -3],
            base_missionaries: 1,
            base_strength_permille: 20,
            strength_penalty_per_dev: 1,
            maintenance_base: Money::ZERO,
            maintenance_per_dev: Money::new(5, 1),
            maintenance_dev_cap: 30,
            maintenance_autonomy_base: Money::ONE,
            maintenance_autonomy_factor: Money::new(75, 2),
            maintenance_per_inflation: Money::ZERO,
            maintenance_yearly: Money::ZERO,
            maintenance_start_year: 1,
            tolerance_unrest: -Money::ONE,
            intolerance_unrest: -Money::ONE,
            intolerance_goods_permille: 0,
            intolerance_tax_permille: 100,
            disunity_stability_permille: 1000,
        }
    }
}

/// 学派与宗教组的对应关系以及信奉该学派时的常驻修正。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReligiousSchool {
    pub group: String,
    pub picture: String,
    pub show_modifier: bool,
    pub modifiers: BTreeMap<crate::ModifierKey, crate::ModifierValue>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faith {
    #[serde(default)]
    pub modifiers: BTreeMap<crate::ModifierKey, crate::ModifierValue>,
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
    /// 派遣时为单月报价，每次月结更新为该省实付金额，被占领时为零。
    pub paid: Money,
    #[serde(default)]
    pub maintenance_settled: bool,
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
