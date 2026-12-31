// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{GameDate, ModifierKey, ModifierSource, Money};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loan {
    pub id: u32,
    pub principal: Money,
    pub annual_interest_permille: u32,
    pub issued_on: GameDate,
    pub due_on: GameDate,
}

impl Loan {
    pub fn annual_interest(&self) -> Money {
        self.principal * Money::new(i64::from(self.annual_interest_permille), 3)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankruptcyState {
    pub until: GameDate,
}

/// 同一直属关系的同名条件取并集，双方各自独立。
#[derive(Debug, Clone, Default, Serialize)]
pub struct SubjectBenefits {
    pub gives_daimyo_bonuses: bool,
    pub subject: BTreeMap<String, SubjectBenefit>,
    pub overlord: BTreeMap<String, SubjectBenefit>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SubjectBenefit {
    pub conditions: Vec<crate::script::TriggerExpr>,
    pub values: BTreeMap<ModifierKey, crate::ModifierValue>,
    /// 宗主原有的显式无条件声明按出现次数计入。
    pub unconditional: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PrivateeringRules {
    pub power: Money,
    pub monopoly: Money,
    pub collection: Money,
    pub truce_threshold: Money,
}

#[derive(Debug, Clone, Serialize)]
pub struct EconomyRules {
    pub weather: crate::climate::ClimateRules,
    pub local_yields:
        BTreeMap<crate::LocalYieldSource, BTreeMap<ModifierKey, crate::ModifierValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privateering: Option<PrivateeringRules>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub infrastructure: Option<crate::InfrastructureRules>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centralization: Option<crate::CentralizationRules>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pasha: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub war_taxes_monthly_mil: u32,
    pub war_taxes_min_mil: u32,
    pub goods_produced_per_dev: Money,
    pub base_merchants: u32,
    pub merchant_speed_milli: Option<std::num::NonZeroU32>,
    /// 缺少发展度系数的微世界按每省一点计算；显式零值保留。
    pub trade_power_per_dev: Option<Money>,
    pub pronoiars_per_hundred: Money,
    pub soyurghals_per_reputation: Money,
    pub coastal_trade_power_permille: i64,
    pub mercantilism_trade_power: Money,
    pub trade_propagate_divider: Money,
    pub trade_propagate_threshold: Money,
    pub trade_power_home_bonus: Money,
    pub trade_power_home_bonus_max: Money,
    pub trade_capital_power: Money,
    pub trade_non_capital_office: Option<Money>,
    pub trade_added_value_modifer: Money,
    pub caravan_factor: Money,
    pub caravan_power_min: Money,
    pub caravan_power_max: Money,
    pub embargo_mercantilism_efficiency: Money,
    pub home_merchant_income_bonus: Money,
    pub merchant_power: Money,
    pub default_trade_good_price: Money,
    pub fort_maintenance_per_level: Money,
    pub mothballed_fort_ratio_permille: u32,
    pub min_morale_milli: u32,
    /// 每个通胀百分点对应的殖民费千分率。
    pub colony_cost_per_inflation: Option<i64>,
    pub advisor_cost_per_inflation: i64,
    /// 各兵种、船型每点通胀的费用千分率，保留声明的零值。
    pub unit_cost_per_inflation: BTreeMap<ModifierKey, i64>,
    /// 州维护按折后小计乘以每点通胀的比例，保留小数精度。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_maintenance_per_inflation: Option<Money>,
    /// 建筑、殖民属国升级、要塞维护、思潮接纳和雇用兵团每点通胀的费用千分率。
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fee_per_inflation: BTreeMap<ModifierKey, i64>,
    pub bankruptcy_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub inflation_per_loan: Money,
    pub base_interest_permille: u32,
    pub loan_months: u32,
    pub loan_size_per_dev: Money,
    pub min_loan_size: Money,
    pub bankruptcy_years: u32,
    pub trade_good_prices: BTreeMap<String, Money>,
    pub base_vassal_tribute_permille: i64,
    pub liberty_desire_per_development: BTreeMap<crate::SubjectKind, Money>,
    /// 固定年税，仅对拥有陆地的非叛军国家生效。
    pub all_nations_tax: Option<Money>,
    pub siege_institution_spread_permille: Option<i64>,
    pub siege_trade_power_permille: Option<i64>,
    pub siege_goods_permille: Option<i64>,
    /// 每 100% 过度扩张的国家效果。腐败与政体资源沿用各自的结算。
    pub overextension_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub war_exhaustion_permille: BTreeMap<ModifierKey, i64>,
    pub devastation_permille: BTreeMap<ModifierKey, i64>,
    pub devastation_goods_permille: Option<i64>,
    pub prosperity_goods_permille: Option<i64>,
    /// 满繁荣当期的省份修正。商品产量另按生产、贸易各自的结算时点读取。
    pub prosperity_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub occupied_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    /// 由生效属国类型重建，不随存档中的外交规则冻结。
    pub subject_nation_by_type: BTreeMap<String, Vec<crate::script::TriggerExpr>>,
    pub officers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub officer_maintenance: Money,
    pub officer_liberty: Money,
    pub league_leader: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub league_member: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub league_goods_permille: i64,
    pub daimyo_modifiers: BTreeMap<String, BTreeMap<ModifierKey, crate::ModifierValue>>,
    pub subject_benefits: BTreeMap<String, SubjectBenefits>,
    pub base_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub opening_modifiers:
        BTreeMap<String, Vec<(ModifierKey, ModifierSource, crate::ModifierValue)>>,
    pub prestige_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub legitimacy_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub mercantilism_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub stability_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub positive_stability_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    pub negative_stability_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
    /// Flat national unrest per full point of war exhaustion.
    pub unrest_per_war_exhaustion: Option<Money>,
    pub autonomy_increased_unrest: Option<Money>,
    pub autonomy_decreased_unrest: Option<Money>,
    pub peace_declared: bool,
    pub peace_modifiers: BTreeMap<ModifierKey, crate::ModifierValue>,
}

impl Default for EconomyRules {
    fn default() -> Self {
        Self {
            weather: Default::default(),
            local_yields: BTreeMap::new(),
            infrastructure: None,
            centralization: None,
            pasha: BTreeMap::new(),
            war_taxes_monthly_mil: 2,
            war_taxes_min_mil: 0,
            goods_produced_per_dev: Money::new(20, 2),
            base_merchants: 2,
            merchant_speed_milli: None,
            trade_power_per_dev: None,
            privateering: None,
            pronoiars_per_hundred: Money::ZERO,
            soyurghals_per_reputation: Money::ZERO,
            coastal_trade_power_permille: 0,
            mercantilism_trade_power: Money::TWO,
            trade_propagate_divider: Money::ZERO,
            trade_propagate_threshold: Money::ZERO,
            trade_power_home_bonus: Money::ZERO,
            trade_power_home_bonus_max: Money::ZERO,
            trade_capital_power: Money::ZERO,
            trade_non_capital_office: None,
            trade_added_value_modifer: Money::ZERO,
            caravan_factor: Money::ZERO,
            caravan_power_min: Money::ZERO,
            caravan_power_max: Money::ZERO,
            embargo_mercantilism_efficiency: Money::ZERO,
            home_merchant_income_bonus: Money::ZERO,
            merchant_power: Money::ZERO,
            default_trade_good_price: Money::from(2),
            fort_maintenance_per_level: Money::new(5, 1),
            mothballed_fort_ratio_permille: 500,
            min_morale_milli: 510,
            colony_cost_per_inflation: None,
            advisor_cost_per_inflation: 0,
            unit_cost_per_inflation: BTreeMap::new(),
            state_maintenance_per_inflation: None,
            fee_per_inflation: BTreeMap::new(),
            bankruptcy_modifiers: BTreeMap::from([(
                ModifierKey::LandMoraleModifier,
                crate::ModifierValue::Permille(-500),
            )]),
            inflation_per_loan: Money::ZERO,
            base_interest_permille: 40,
            loan_months: 60,
            loan_size_per_dev: Money::new(5, 1),
            min_loan_size: Money::from(10),
            bankruptcy_years: 5,
            trade_good_prices: BTreeMap::new(),
            base_vassal_tribute_permille: 100,
            liberty_desire_per_development: BTreeMap::new(),
            all_nations_tax: None,
            siege_institution_spread_permille: None,
            siege_trade_power_permille: None,
            siege_goods_permille: None,
            overextension_modifiers: BTreeMap::from([
                (
                    ModifierKey::GlobalUnrest,
                    crate::ModifierValue::Flat(Money::from(5)),
                ),
                (
                    ModifierKey::StabilityCostModifier,
                    crate::ModifierValue::Permille(500),
                ),
            ]),
            war_exhaustion_permille: BTreeMap::new(),
            devastation_permille: BTreeMap::new(),
            devastation_goods_permille: None,
            prosperity_goods_permille: None,
            prosperity_modifiers: BTreeMap::new(),
            occupied_modifiers: BTreeMap::new(),
            subject_nation_by_type: BTreeMap::new(),
            officers: BTreeMap::new(),
            officer_maintenance: Money::ZERO,
            officer_liberty: Money::ZERO,
            league_leader: BTreeMap::new(),
            league_member: BTreeMap::new(),
            league_goods_permille: 0,
            daimyo_modifiers: BTreeMap::new(),
            subject_benefits: BTreeMap::new(),
            base_modifiers: BTreeMap::from([
                (
                    ModifierKey::PrestigeDecay,
                    crate::ModifierValue::Permille(50),
                ),
                (
                    ModifierKey::ArmyTraditionDecay,
                    crate::ModifierValue::Permille(50),
                ),
                (
                    ModifierKey::NavyTraditionDecay,
                    crate::ModifierValue::Permille(50),
                ),
                (
                    ModifierKey::ToleranceOfHereticsCapacity,
                    crate::ModifierValue::Flat(Money::from(3)),
                ),
                (
                    ModifierKey::ToleranceOfHeathensCapacity,
                    crate::ModifierValue::Flat(Money::from(3)),
                ),
            ]),
            opening_modifiers: BTreeMap::new(),
            prestige_modifiers: BTreeMap::new(),
            legitimacy_modifiers: BTreeMap::new(),
            mercantilism_modifiers: BTreeMap::new(),
            stability_modifiers: BTreeMap::new(),
            positive_stability_modifiers: BTreeMap::from([
                (
                    ModifierKey::GlobalTaxModifier,
                    crate::ModifierValue::Permille(50),
                ),
                (
                    ModifierKey::GlobalUnrest,
                    crate::ModifierValue::Flat(-Money::ONE),
                ),
                (
                    ModifierKey::StabilityCostModifier,
                    crate::ModifierValue::Permille(500),
                ),
            ]),
            negative_stability_modifiers: BTreeMap::from([
                (
                    ModifierKey::GlobalTaxModifier,
                    crate::ModifierValue::Permille(100),
                ),
                (
                    ModifierKey::GlobalUnrest,
                    crate::ModifierValue::Flat(-Money::TWO),
                ),
            ]),
            unrest_per_war_exhaustion: None,
            autonomy_increased_unrest: Some(Money::from(-10)),
            autonomy_decreased_unrest: Some(Money::from(10)),
            peace_declared: false,
            peace_modifiers: BTreeMap::new(),
        }
    }
}

impl EconomyRules {
    pub(crate) fn has_prosperity_modifiers(&self) -> bool {
        self.prosperity_goods_permille.is_some() || !self.prosperity_modifiers.is_empty()
    }

    pub fn trade_good_price(&self, good: &str) -> Money {
        self.trade_good_prices
            .get(good)
            .copied()
            .unwrap_or(self.default_trade_good_price)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EconomyError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("invalid land province")]
    InvalidProvince,
    #[error("province must be owned and controlled")]
    NotOwnedAndControlled,
    #[error("province has no maintainable fort")]
    NoMaintainableFort,
    #[error("army maintenance must be between 0 and 1000, got {ratio_permille}")]
    InvalidMaintenanceRatio { ratio_permille: u32 },
    #[error("loan limit of {max_loans} reached")]
    LoanLimitReached { max_loans: u32 },
    #[error("unknown loan {loan_id}")]
    UnknownLoan { loan_id: u32 },
    #[error("insufficient funds: required {required}, available {available}")]
    InsufficientFunds { required: Money, available: Money },
    #[error("country is already bankrupt")]
    AlreadyBankrupt,
    #[error("country has no loans")]
    NoLoansToBankrupt,
    #[error("economy event date is outside the game calendar")]
    DateOutOfRange,
}

impl EconomyError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "economy.unknown_country",
            Self::InvalidProvince => "economy.invalid_province",
            Self::NotOwnedAndControlled => "economy.not_owned_and_controlled",
            Self::NoMaintainableFort => "economy.no_maintainable_fort",
            Self::InvalidMaintenanceRatio { .. } => "economy.invalid_maintenance_ratio",
            Self::LoanLimitReached { .. } => "economy.loan_limit_reached",
            Self::UnknownLoan { .. } => "economy.unknown_loan",
            Self::InsufficientFunds { .. } => "economy.insufficient_funds",
            Self::AlreadyBankrupt => "economy.already_bankrupt",
            Self::NoLoansToBankrupt => "economy.no_loans_to_bankrupt",
            Self::DateOutOfRange => "economy.date_out_of_range",
        }
    }
}
