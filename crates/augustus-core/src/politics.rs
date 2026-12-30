// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::{GameDate, TimedTask};

pub const MIN_STABILITY: i8 = -3;
pub const MAX_STABILITY: i8 = 3;
pub const MAX_AUTONOMY_MILLI: u32 = 100_000;
pub const NON_CORE_AUTONOMY_MILLI: u32 = 75_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonarchPowerKind {
    Adm,
    Dip,
    Mil,
}

impl MonarchPowerKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Adm => "adm",
            Self::Dip => "dip",
            Self::Mil => "mil",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        crate::TECHNOLOGY_BRANCHES
            .into_iter()
            .find(|kind| kind.id() == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonarchPowerPool {
    pub adm: u32,
    pub dip: u32,
    pub mil: u32,
    pub cap: u32,
}

impl Default for MonarchPowerPool {
    fn default() -> Self {
        Self {
            adm: 0,
            dip: 0,
            mil: 0,
            cap: PoliticsRules::default().power_cap,
        }
    }
}

impl MonarchPowerPool {
    pub(crate) fn gain(&mut self, kind: MonarchPowerKind, amount: u32) {
        let cap = self.cap;
        let points = self.points_mut(kind);
        *points = points.saturating_add(amount).min(cap);
    }

    pub(crate) fn spend(
        &mut self,
        kind: MonarchPowerKind,
        required: u32,
    ) -> Result<(), PoliticsError> {
        let points = self.points_mut(kind);
        *points = points
            .checked_sub(required)
            .ok_or(PoliticsError::InsufficientMonarchPower {
                kind,
                required,
                available: *points,
            })?;
        Ok(())
    }

    pub(crate) fn points_mut(&mut self, kind: MonarchPowerKind) -> &mut u32 {
        match kind {
            MonarchPowerKind::Adm => &mut self.adm,
            MonarchPowerKind::Dip => &mut self.dip,
            MonarchPowerKind::Mil => &mut self.mil,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreGrade {
    Territorial,
    Full,
    LegacyUnclassified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreOrder {
    LegacyPaid,
    First,
    Upgrade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreTransition {
    pub order: CoreOrder,
    pub to: CoreGrade,
}

impl CoreTransition {
    pub(crate) fn legacy(to: CoreGrade) -> Self {
        Self {
            order: CoreOrder::LegacyPaid,
            to,
        }
    }

    pub fn from_grade(self) -> Option<CoreGrade> {
        (self.order == CoreOrder::Upgrade).then_some(CoreGrade::Territorial)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreQuote {
    pub country: String,
    pub date: GameDate,
    pub targets: Vec<CoreTarget>,
    pub total_adm: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreTarget {
    pub province: u32,
    pub transition: CoreTransition,
    pub paid_adm: u32,
    pub completes_on: GameDate,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coring {
    pub country: String,
    pub task: TimedTask,
    pub paid_adm: u32,
    // v18 仅保存日期与实付，恢复州籍后再确定历史工程目标。
    #[serde(skip)]
    pub transition: Option<CoreTransition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutonomyAction {
    Raise,
    Lower,
}

#[derive(Debug, Clone, Serialize)]
pub struct PoliticsRules {
    pub base_monthly_power: u32,
    pub fallback_ruler_skill: u32,
    pub power_cap: u32,
    pub focus_increase: i64,
    pub focus_decrease: i64,
    pub base_stability_cost: u32,
    pub core_adm_per_dev: u32,
    pub core_months: u32,
    pub core_months_minimum: u32,
    pub core_months_maximum: u32,
    pub core_cancel_full_refund_permille: u32,
    pub autonomy_step_milli: u32,
    pub autonomy_cooldown_years: u32,
    pub autonomy_peace_decay_milli: u32,
    pub conquered_autonomy_milli: u32,
    pub overextension_per_dev_permille: u32,
}

impl Default for PoliticsRules {
    fn default() -> Self {
        Self {
            base_monthly_power: 3,
            fallback_ruler_skill: 3,
            power_cap: 999,
            focus_increase: 2,
            focus_decrease: -1,
            base_stability_cost: 100,
            core_adm_per_dev: 10,
            core_months: 36,
            core_months_minimum: 1,
            core_months_maximum: u32::MAX,
            core_cancel_full_refund_permille: 100,
            autonomy_step_milli: 25_000,
            autonomy_cooldown_years: 30,
            autonomy_peace_decay_milli: 100,
            conquered_autonomy_milli: 50_000,
            overextension_per_dev_permille: 40,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PoliticsError {
    #[error("capital or trade site action is unavailable")]
    InvalidCapitalAction,
    #[error("missing area geography")]
    UnknownArea,
    #[error("area is unowned or already has the requested status")]
    InvalidAreaChange,
    #[error("cannot demote the capital state")]
    CapitalState,
    #[error("cancel the pending core order before changing area status")]
    PendingCore,
    #[error("requires a territorial core in a state")]
    InvalidUpgrade,
    #[error("core targets must be nonempty and unique with a representable cost")]
    InvalidCoreTargets,
    #[error("administration quote has changed")]
    StaleAdministrationQuote,
    #[error("unknown country")]
    UnknownCountry,
    #[error("invalid land province")]
    InvalidProvince,
    #[error("province must be owned and controlled by the country")]
    NotOwnedAndControlled,
    #[error("stability is already at its maximum")]
    AlreadyMaxStability,
    #[error("insufficient {kind:?} power: requires {required}, has {available}")]
    InsufficientMonarchPower {
        kind: MonarchPowerKind,
        required: u32,
        available: u32,
    },
    #[error("province is already a core")]
    AlreadyCore,
    #[error("province is already being cored")]
    AlreadyCoring,
    #[error("province is not being cored")]
    NotCoring,
    #[error("coring is blocked by war with a core holder")]
    CoringBlockedByWar,
    #[error("autonomy is at its limit")]
    AutonomyAtLimit,
    #[error("autonomy is on cooldown until {until:?}")]
    AutonomyOnCooldown { until: GameDate },
    #[error("date is out of range")]
    DateOutOfRange,
}

impl PoliticsError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "politics.unknown_country",
            Self::InvalidProvince => "politics.invalid_province",
            Self::NotOwnedAndControlled => "politics.not_owned_and_controlled",
            Self::AlreadyMaxStability => "politics.already_max_stability",
            Self::InsufficientMonarchPower { .. } => "politics.insufficient_monarch_power",
            Self::UnknownArea => "politics.unknown_area",
            Self::InvalidCapitalAction => "politics.invalid_capital_action",
            Self::InvalidAreaChange => "politics.invalid_area_change",
            Self::CapitalState => "politics.capital_state",
            Self::PendingCore => "politics.pending_core",
            Self::InvalidUpgrade => "politics.invalid_upgrade",
            Self::InvalidCoreTargets => "politics.invalid_core_targets",
            Self::StaleAdministrationQuote => "politics.stale_administration_quote",
            Self::AlreadyCore => "politics.already_core",
            Self::AlreadyCoring => "politics.already_coring",
            Self::NotCoring => "politics.not_coring",
            Self::CoringBlockedByWar => "politics.coring_blocked_by_war",
            Self::AutonomyAtLimit => "politics.autonomy_at_limit",
            Self::AutonomyOnCooldown { .. } => "politics.autonomy_on_cooldown",
            Self::DateOutOfRange => "politics.date_out_of_range",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CultureRules {
    pub promote_cost_dip: u32,
    pub demote_cost_dip: u32,
    pub min_dev_to_promote: u32,
    pub demote_unrest_years: u16,
    pub demote_local_unrest: crate::Money,
    pub base_max_accepted_cultures: u32,
}
