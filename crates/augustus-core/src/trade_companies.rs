// SPDX-License-Identifier: GPL-3.0-only

use crate::{GameDate, ModifierKey, ModifierValue, Money, script::EffectStmt};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Coefficients applied to effective autonomy. An omitted channel is neutral.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct AutonomyCurve {
    pub tax: i64,
    pub production: i64,
    pub manpower: i64,
    pub sailors: i64,
    pub trade_power: i64,
    pub land_limit: i64,
    pub naval_limit: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CompanyHooks {
    pub added: Vec<EffectStmt>,
    pub removed: Vec<EffectStmt>,
    pub formed: Vec<EffectStmt>,
    pub dissolved: Vec<EffectStmt>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TradeCompanyRules {
    pub enabled: bool,
    pub investment_areas: BTreeMap<String, Vec<u32>>,
    pub investments: BTreeMap<String, InvestmentRule>,
    pub investment_cost_per_inflation: i64,
    /// Only unambiguous active provinces from the declared company regions.
    pub regions: BTreeMap<String, BTreeSet<u32>>,
    pub cooldown_months: u32,
    pub penalty_months: u32,
    pub strong_permille: i64,
    pub control_permille: i64,
    pub leader_swap_days: u32,
    pub religion_restriction: bool,
    pub territory_floor_milli: u32,
    pub ordinary: AutonomyCurve,
    pub company: AutonomyCurve,
    pub member_modifiers: BTreeMap<ModifierKey, ModifierValue>,
    pub left_permille: i64,
    pub bonus_permille: i64,
    pub strong_merchants: Money,
    pub hooks: CompanyHooks,
}

impl Default for TradeCompanyRules {
    fn default() -> Self {
        use ModifierKey::*;
        use augustus_engine::modifier::ModifierValue::*;
        let ordinary = AutonomyCurve {
            tax: -1000,
            production: -1000,
            manpower: -1000,
            sailors: -1000,
            trade_power: -500,
            land_limit: -1000,
            naval_limit: -1000,
        };
        Self {
            enabled: false,
            investment_areas: BTreeMap::new(),
            investments: BTreeMap::new(),
            investment_cost_per_inflation: 0,
            regions: BTreeMap::new(),
            cooldown_months: 60,
            penalty_months: 60,
            strong_permille: 510,
            control_permille: 600,
            leader_swap_days: 30,
            religion_restriction: false,
            territory_floor_milli: 90_000,
            ordinary,
            company: AutonomyCurve {
                production: -500,
                trade_power: 0,
                naval_limit: 0,
                ..ordinary
            },
            member_modifiers: [
                (ProvinceTradePowerModifier, Permille(1000)),
                (NavalForcelimitFlat, Flat(Money::new(5, 1))),
                (GlobalMissionaryStrength, Permille(-200)),
                (LocalInstitutionSpread, Permille(100)),
                (LocalGoverningCost, Permille(250)),
            ]
            .into(),
            left_permille: -2000,
            bonus_permille: 1000,
            strong_merchants: Money::ONE,
            hooks: CompanyHooks::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyProvince {
    pub id: u32,
    pub owner: String,
    pub region: String,
    pub member: bool,
    pub reentry_on: Option<GameDate>,
    pub penalty_until: Option<GameDate>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeCompanyState {
    pub revision: u64,
    pub provinces: Vec<CompanyProvince>,
    pub controls: BTreeMap<String, CompanyControl>,
}

/// The incumbent can retain leadership during a continuous challenge. A
/// missing leader means the region has not yet completed its first election.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyControl {
    pub leader: Option<String>,
    pub challenge: Option<CompanyChallenge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyChallenge {
    pub owner: String,
    pub since: GameDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompanyShare {
    pub member_weight: i128,
    pub region_weight: i128,
    pub strong: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompanyTarget {
    Province(u32),
    Area(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("trade company: {self:?}")]
pub enum CompanyError {
    Disabled,
    Ownership,
    NotCity,
    Geography,
    SameSuperregion,
    State,
    Religion,
    Cooldown,
    Unchanged,
    EmptyArea,
    Stale,
    Date,
    Hook,
    InvalidState,
    UnknownInvestment,
    UpgradeRequired,
    RegionLimit,
    InsufficientFunds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeCompanyQuote {
    pub country: String,
    pub target: CompanyTarget,
    pub add: bool,
    pub date: GameDate,
    pub revision: u64,
    pub provinces: Vec<u32>,
    pub excluded: BTreeMap<u32, CompanyError>,
    pub reentry_on: Option<GameDate>,
    pub penalty_until: Option<GameDate>,
    pub capacity_before: usize,
    pub capacity_after: usize,
    pub recalled: Vec<(String, String)>,
    pub trade_before: Money,
    pub trade_after: Money,
    pub monthly_balance_delta: Money,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct InvestmentRule {
    pub category: String,
    pub cost: Money,
    pub upgrades_to: Option<String>,
    /// Ordered NOT conditions. Each pair forbids at least this many copies.
    pub exclusions: Vec<(String, u32)>,
    pub member: BTreeMap<ModifierKey, ModifierValue>,
    pub area: BTreeMap<ModifierKey, ModifierValue>,
    pub region: BTreeMap<ModifierKey, ModifierValue>,
    pub owner: BTreeMap<ModifierKey, ModifierValue>,
    pub steering_permille: i64,
    pub global_worth: Money,
    pub area_worth: Money,
    pub region_worth: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CompanyInvestment {
    pub investor: String,
    pub region: String,
    pub area: String,
    pub investment: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvestmentQuote {
    pub revision: u64,
    pub row: CompanyInvestment,
    pub first_province: u32,
    pub replaces: Option<String>,
    pub base: Money,
    pub cost_permille: i64,
    pub inflation_permille: i64,
    pub price: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvestmentBatchQuote {
    pub purchases: Vec<InvestmentQuote>,
    pub total: Money,
    pub trade_before: Money,
    pub trade_after: Money,
    pub monthly_balance_delta: Money,
}
