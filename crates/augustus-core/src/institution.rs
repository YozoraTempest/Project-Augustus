// SPDX-License-Identifier: GPL-3.0-only
use crate::{GameDate, ModifierKey, ModifierValue, Money, script::TriggerExpr};
use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const FULL_PROGRESS: u32 = 100_000;

/// Combined multiplier for passive spread. Keep both permille rates at full precision.
pub fn institution_spread_factor_millionths(global: i64, local: i64) -> i128 {
    (1000 + i128::from(global)).max(0) * (1000 + i128::from(local)).max(0)
}

#[derive(Debug, Clone, Serialize)]
pub struct InstitutionRules {
    pub knowledge_sharing: Option<KnowledgeSharingRules>,
    pub definitions: Vec<InstitutionDef>,
    pub embrace_cost: Money,
    pub development_cost: u32,
    pub development_bonus: u32,
    pub development_cap: u32,
    pub development_base: u32,
    pub governments: BTreeMap<String, String>,
    pub reforms: BTreeMap<String, Vec<String>>,
    pub technology_groups: BTreeMap<String, String>,
    pub primitive_technology_groups: BTreeSet<String>,
    pub trade_centers: BTreeMap<u32, u8>,
    pub trade_center_tiers: Vec<TradeCenterTier>,
    pub trade_center_downgrade_prestige_milli: Option<i32>,
    pub trade_center_inflation_cost: Money,
}
#[derive(Debug, Clone, Copy, Serialize)]
pub struct KnowledgeSharingRules {
    pub duration_months: u32,
    pub income_fraction: Money,
    /// 与省份自然传播一致，以千分进度/年计。
    pub growth_milli_per_year: i64,
}
impl Default for InstitutionRules {
    fn default() -> Self {
        Self {
            knowledge_sharing: None,
            definitions: vec![],
            embrace_cost: Money::new(25, 1),
            development_cost: 50,
            development_bonus: 5,
            development_cap: 10,
            development_base: 30,
            governments: Default::default(),
            reforms: Default::default(),
            technology_groups: Default::default(),
            primitive_technology_groups: Default::default(),
            trade_centers: Default::default(),
            trade_center_tiers: Vec::new(),
            trade_center_downgrade_prestige_milli: None,
            trade_center_inflation_cost: Money::ZERO,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TradeCenterTier {
    pub id: String,
    pub level: u8,
    pub coastal: bool,
    pub development: u64,
    pub cost: Option<Money>,
    pub province: Vec<TradeCenterModifier>,
    pub area: Vec<TradeCenterModifier>,
    pub country: Vec<TradeCenterModifier>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TradeCenterModifier {
    pub key: String,
    pub amount: Money,
    pub effect: Option<(ModifierKey, ModifierValue)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TradeCenterQuote {
    pub level: u8,
    pub cost: Money,
    pub prestige_milli: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstitutionDef {
    pub id: String,
    pub historical_start_year: u16,
    pub historical_start_province: Option<u32>,
    /// Declared coefficient only. Absence is distinct from an explicit zero.
    pub trade_company_efficiency: Option<Money>,
    pub bonus: Vec<(ModifierKey, ModifierValue)>,
    pub history_trigger: TriggerExpr,
    pub can_start: TriggerExpr,
    pub can_embrace: TriggerExpr,
    pub spread_rules: Vec<SpreadRule>,
}
#[derive(Debug, Clone, Serialize)]
pub struct SpreadRule {
    pub factor: i64,
    pub scale: bool,
    pub trigger: TriggerExpr,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstitutionOrigin {
    pub province: u32,
    pub date: GameDate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstitutionState {
    pub origins: BTreeMap<String, InstitutionOrigin>,
    pub province_progress: BTreeMap<u32, BTreeMap<String, u32>>,
    pub country_embraced: BTreeMap<String, BTreeSet<String>>,
    #[serde(default, deserialize_with = "crate::unique_map::deserialize")]
    pub trade_center_levels: BTreeMap<u32, u8>,
    pub rng: RandomStream,
}
impl Default for InstitutionState {
    fn default() -> Self {
        Self {
            origins: Default::default(),
            province_progress: Default::default(),
            country_embraced: Default::default(),
            trade_center_levels: Default::default(),
            rng: RandomStream::seeded(0x494E_5354_4954_1444),
        }
    }
}
impl InstitutionState {
    pub fn is_empty(&self) -> bool {
        self.origins.is_empty()
            && self.country_embraced.is_empty()
            && self.province_progress.is_empty()
            && self.trade_center_levels.is_empty()
            && self.rng.count() == 0
            && self.rng.state() == Self::default().rng.state()
    }
    pub fn progress(&self, id: u32, key: &str) -> u32 {
        self.province_progress
            .get(&id)
            .and_then(|m| m.get(key))
            .copied()
            .unwrap_or_default()
    }
    pub fn embraced(&self, tag: &str, key: &str) -> bool {
        self.country_embraced
            .get(tag)
            .is_some_and(|s| s.contains(key))
    }
    pub(crate) fn advance(&mut self, id: u32, key: &str, delta: i64) {
        let value = i64::from(self.progress(id, key))
            .saturating_add(delta)
            .clamp(0, FULL_PROGRESS.into()) as u32;
        if value > 0 {
            self.province_progress
                .entry(id)
                .or_default()
                .insert(key.into(), value);
        } else if let Some(map) = self.province_progress.get_mut(&id) {
            map.remove(key);
            if map.is_empty() {
                self.province_progress.remove(&id);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevelopmentKind {
    Tax,
    Production,
    Manpower,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InstitutionError {
    #[error("Institution is not active")]
    Inactive,
    #[error("Already embraced")]
    AlreadyEmbraced,
    #[error("Requires ten percent of effective development")]
    Threshold,
    #[error("Institution prerequisites unmet")]
    Prerequisite,
    #[error("Insufficient treasury")]
    Funds,
    #[error("Requires a controlled core with available development")]
    InvalidProvince,
}
impl InstitutionError {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::Inactive => "institution_inactive",
            Self::AlreadyEmbraced => "institution_embraced",
            Self::Threshold => "institution_threshold",
            Self::Prerequisite => "institution_prerequisite",
            Self::Funds => "institution_funds",
            Self::InvalidProvince => "development_invalid_province",
        }
    }
}
