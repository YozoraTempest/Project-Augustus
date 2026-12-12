// SPDX-License-Identifier: GPL-3.0-only

use crate::{GameDate, Money, TaskProgress, TimedTask};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize)]
pub struct ConstructionRules {
    pub slot_limit: u32,
    pub city_slots: Money,
    pub slots_per_development: Money,
    pub arctic_slots: Money,
    pub arctic_provinces: BTreeSet<u32>,
    pub building_effects: BTreeMap<String, BTreeMap<String, Money>>,
    pub building_slots: BTreeMap<String, Money>,
    pub technology_requirements: BTreeMap<String, (usize, u32)>,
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
            building_effects: BTreeMap::new(),
            building_slots: BTreeMap::new(),
            technology_requirements: BTreeMap::new(),
            upgrades: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BuildingDefinition {
    pub id: String,
    pub cost: Money,
    pub months: u32,
    pub modifiers: BTreeMap<crate::ModifierKey, crate::ModifierValue>,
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
impl BuildingDefinition {
    pub fn tax_modifier(&self) -> Money {
        match self.modifiers.get(&crate::ModifierKey::LocalTaxModifier) {
            Some(crate::ModifierValue::Permille(n)) => Money::new(*n, 3),
            _ => Money::ZERO,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Construction {
    pub building: String,
    pub country: String,
    /// 开工时实际扣除的金币，取消按此金额计算。
    pub paid_cost: Money,
    pub started_on: GameDate,
    pub completes_on: GameDate,
}

impl Construction {
    /// 截至游戏日期 `date` 的工程进度，千分比向下取整。
    pub fn progress(&self, date: GameDate) -> TaskProgress {
        TimedTask {
            started_on: self.started_on,
            completes_on: self.completes_on,
        }
        .progress(date)
    }
}

/// 取消工程的报价，也是命令执行时核对的退款比例和金币。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConstructionRefund {
    pub permille: u32,
    pub money: Money,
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
    #[error("province has no matching active construction")]
    NoMatchingConstruction,
    #[error("construction refund changed since confirmation")]
    RefundChanged,
    #[error("construction belongs to a different country")]
    NotPlayerConstruction,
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
    #[error("province construction order IDs are exhausted")]
    OrderIdsExhausted,
}

impl ConstructionError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "construction.unknown_country",
            Self::InvalidProvince => "construction.invalid_province",
            Self::NotOwnedAndControlled => "construction.not_owned_and_controlled",
            Self::UnavailableBuilding => "construction.unavailable_building",
            Self::AlreadyBuilt => "construction.already_built",
            Self::NoMatchingConstruction => "construction.no_matching_project",
            Self::RefundChanged => "construction.refund_changed",
            Self::NotPlayerConstruction => "construction.not_player_project",
            Self::AlreadyConstructing => "construction.already_constructing",
            Self::NoBuildingSlots => "construction.no_building_slots",
            Self::Technology { .. } => "construction.technology",
            Self::InsufficientFunds { .. } => "construction.insufficient_funds",
            Self::DateOutOfRange => "construction.date_out_of_range",
            Self::OrderIdsExhausted => "construction.order_ids_exhausted",
        }
    }
}
