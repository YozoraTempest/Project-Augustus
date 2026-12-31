// SPDX-License-Identifier: GPL-3.0-only

use crate::{GameDate, Money, TaskProgress, TimedTask};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize)]
pub struct ConstructionRules {
    pub slot_limit: u32,
    pub trade_center_slots: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city_manufactories: Option<Money>,
    /// Eligible goods per factory. An empty set accepts every good.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub manufactories: BTreeMap<String, BTreeSet<String>>,
    pub city_slots: Money,
    pub slots_per_development: Money,
    pub arctic_slots: Money,
    pub arctic_provinces: BTreeSet<u32>,
    pub building_effects: BTreeMap<String, BTreeMap<String, Money>>,
    pub building_slots: BTreeMap<String, Money>,
    pub technology_requirements: BTreeMap<String, (usize, u32)>,
    pub upgrades: BTreeMap<String, (usize, u32)>,
    pub great_projects: BTreeMap<u32, BTreeMap<String, GreatProjectDefinition>>,
    pub great_project_time_per_tax: Money,
    pub great_project_cost_per_inflation: Money,
    pub bankrupt_great_project_cost: Money,
}

impl Default for ConstructionRules {
    fn default() -> Self {
        Self {
            slot_limit: 12,
            trade_center_slots: 0,
            city_manufactories: None,
            manufactories: BTreeMap::new(),
            city_slots: Money::from(2),
            slots_per_development: Money::new(1, 1),
            arctic_slots: Money::NEGATIVE_ONE,
            arctic_provinces: BTreeSet::new(),
            building_effects: BTreeMap::new(),
            building_slots: BTreeMap::new(),
            technology_requirements: BTreeMap::new(),
            upgrades: BTreeMap::new(),
            great_projects: BTreeMap::new(),
            great_project_time_per_tax: Money::ZERO,
            great_project_cost_per_inflation: Money::ZERO,
            bankrupt_great_project_cost: Money::ZERO,
        }
    }
}

/// 静态奇观声明。未到历史建成日期时，先按建造条款开工，再进入起始等级。
#[derive(Debug, Clone, Serialize)]
pub struct GreatProjectDefinition {
    pub kind: String,
    pub built_at_opening: bool,
    pub starting_tier: u32,
    pub build: Option<GreatProjectTerms>,
    pub build_trigger: crate::script::TriggerExpr,
    pub upgrade_trigger: crate::script::TriggerExpr,
    pub tiers: BTreeMap<u32, GreatProjectTier>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GreatProjectTerms {
    pub cost: Money,
    pub days: u32,
    pub cost_factors: Vec<(Money, crate::script::TriggerExpr)>,
    pub time_factors: Vec<(Money, crate::script::TriggerExpr)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GreatProjectTier {
    pub upgrade: Option<GreatProjectTerms>,
    pub garrison_permille: i32,
}

/// 即使余额不足或条件未满足，省份窗口也需要显示实际费用和工期。
pub struct GreatProjectEstimate {
    pub cost: Money,
    pub task: TimedTask,
    pub available: Money,
    pub requirements_met: bool,
}

impl GreatProjectEstimate {
    pub fn validate(&self) -> Result<(), ConstructionError> {
        if !self.requirements_met {
            return Err(ConstructionError::GreatProjectRequirements);
        }
        if self.available < self.cost {
            return Err(ConstructionError::InsufficientFunds {
                cost: self.cost,
                available: self.available,
            });
        }
        Ok(())
    }
}

/// 省份存档记录奇观已达到的等级及尚未完成的工程。None 表示尚未建造。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreatProjectState {
    pub tier: Option<u32>,
    pub task: Option<TimedTask>,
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
    #[serde(default)]
    pub site_order: u64,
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
    #[error("great project is unavailable at this province")]
    UnavailableGreatProject,
    #[error("great project requirements are not met")]
    GreatProjectRequirements,
    #[error("{reason}")]
    TradeCenter { reason: &'static str },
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
            Self::UnavailableGreatProject => "construction.unavailable_great_project",
            Self::GreatProjectRequirements => "construction.great_project_requirements",
            Self::TradeCenter { reason } => reason,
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
