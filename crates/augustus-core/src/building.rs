// SPDX-License-Identifier: GPL-3.0-only

use crate::{GameDate, Money};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize)]
pub struct ConstructionRules {
    pub slot_limit: u32,
    pub city_slots: Money,
    pub slots_per_development: Money,
    pub arctic_slots: Money,
    pub arctic_provinces: BTreeSet<u32>,
    pub building_slots: BTreeMap<String, Money>,
    pub upgrades: BTreeMap<String, (usize, u32)>,
}

impl Default for ConstructionRules {
    fn default() -> Self {
        Self {
            slot_limit: 12,
            city_slots: Money::from(2),
            slots_per_development: Money::new(1, 1),
            arctic_slots: Money::NEGATIVE_ONE,
            arctic_provinces: BTreeSet::new(),
            building_slots: BTreeMap::new(),
            upgrades: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BuildingDefinition {
    pub id: String,
    pub cost: Money,
    pub months: u32,
    pub tax_modifier: Money,
    pub local_production_efficiency: Money,
    /// 建成后提供的陆军上限，来自建筑 `modifier.land_forcelimit`。
    pub land_forcelimit: Money,
    /// 建成后加入该省招募费用修正。
    pub local_regiment_cost: Money,
    /// 建成后加入该省招募时间修正。负值缩短工期。
    pub regiment_recruit_speed: Money,
    /// 建筑 `modifier.fort_level`。大于 0 时该省不按无要塞占领。
    pub fort_level: u32,
    pub replaces: Option<String>,
    /// 当前内容规则允许新建的建筑；其他定义仍用于读取开局已有建筑。
    pub constructible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Construction {
    pub building: String,
    pub country: String,
    pub started_on: GameDate,
    pub completes_on: GameDate,
}

#[derive(Debug)]
pub struct ConstructionQuote {
    pub cost: Money,
    pub completes_on: GameDate,
    pub monthly_tax_before: Money,
    pub monthly_tax_after: Money,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConstructionError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("construction requires an active land province")]
    InvalidProvince,
    #[error("construction requires an owned and controlled province")]
    NotOwnedAndControlled,
    #[error("building is not constructible")]
    UnavailableBuilding,
    #[error("building or its upgrade is already built")]
    AlreadyBuilt,
    #[error("province already has an active construction")]
    AlreadyConstructing,
    #[error("province has no free building slots")]
    NoBuildingSlots,
    #[error("requires technology branch {branch} level {level}")]
    Technology { branch: usize, level: u32 },
    #[error("insufficient treasury: required {cost}, available {available}")]
    InsufficientFunds { cost: Money, available: Money },
    #[error("construction completion date is outside the game calendar")]
    DateOutOfRange,
}

impl ConstructionError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "construction.unknown_country",
            Self::InvalidProvince => "construction.invalid_province",
            Self::NotOwnedAndControlled => "construction.not_owned_and_controlled",
            Self::UnavailableBuilding => "construction.unavailable_building",
            Self::AlreadyBuilt => "construction.already_built",
            Self::AlreadyConstructing => "construction.already_constructing",
            Self::NoBuildingSlots => "construction.no_building_slots",
            Self::Technology { .. } => "construction.technology",
            Self::InsufficientFunds { .. } => "construction.insufficient_funds",
            Self::DateOutOfRange => "construction.date_out_of_range",
        }
    }
}
