// SPDX-License-Identifier: GPL-3.0-only

use crate::GameDate;
use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ColonistTask {
    Traveling {
        target: u32,
        started_on: GameDate,
        arrives_on: GameDate,
    },
    Settling {
        target: u32,
    },
    Returning {
        from: u32,
        started_on: GameDate,
        arrives_on: GameDate,
    },
}
impl ColonistTask {
    pub fn target(&self) -> Option<u32> {
        match *self {
            Self::Traveling { target, .. } | Self::Settling { target } => Some(target),
            Self::Returning { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ColonyProgress {
    pub owner: String,
    pub population: u32,
    pub started_on: GameDate,
    pub native_uprising_cooldown: Option<GameDate>,
    pub trade_good_revealed: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColonyState {
    pub active_colonies: BTreeMap<u32, ColonyProgress>,
    pub colonists: BTreeMap<String, Vec<ColonistTask>>,
    pub native_populations: BTreeMap<u32, u32>,
    pub rng: RandomStream,
}
impl Default for ColonyState {
    fn default() -> Self {
        Self {
            active_colonies: BTreeMap::new(),
            colonists: BTreeMap::new(),
            native_populations: BTreeMap::new(),
            rng: RandomStream::seeded(0x434F_4C4F_4E59_1444),
        }
    }
}
impl ColonyState {
    pub fn is_empty(&self) -> bool {
        self.active_colonies.is_empty()
            && self.colonists.is_empty()
            && self.native_populations.is_empty()
            && self.rng.count() == 0
    }
    pub fn tasks(&self, tag: &str) -> &[ColonistTask] {
        self.colonists.get(tag).map_or(&[], Vec::as_slice)
    }
    pub fn owned(&self, tag: &str, id: u32) -> bool {
        self.active_colonies
            .get(&id)
            .is_some_and(|p| p.owner == tag)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct NativeGroup {
    pub icon: u32,
    pub provinces: Vec<u32>,
}
#[derive(Debug, Clone, Serialize, Default)]
pub struct ColonySite {
    pub native_population: u32,
    pub aggressiveness: u32,
    pub ferocity: u32,
    pub climate: Option<String>,
    pub placement_penalty_bp: i64,
    pub goods: Vec<(String, u32)>,
    pub original_good: Option<String>,
}
#[derive(Debug, Clone, Serialize)]
pub struct ColonialNameRule {
    pub trigger: Option<crate::script::TriggerExpr>,
    pub name_key: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ColonialRegionDef {
    pub id: String,
    pub color_rgb: [u8; 3],
    pub provinces: Vec<u32>,
    pub names: Vec<ColonialNameRule>,
    pub tax_income: Option<i32>,
    pub native_size: Option<u32>,
    pub native_ferocity: Option<u32>,
    pub native_hostileness: Option<u32>,
    pub trade_goods: Vec<(String, u32)>,
    pub cultures: Vec<(String, u32)>,
    pub religions: Vec<(String, u32)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ColonyRules {
    pub settlement: SettlementRules,
    pub region_defs: BTreeMap<String, ColonialRegionDef>,
    pub max_colonial_nations: usize,
    pub max_crown_colonies: usize,
    pub large_colonial_nation_limit: usize,
    pub large_colonial_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub subject_nation_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,

    pub initial_population: u32,
    pub annual_growth: u32,
    pub climate_growth: BTreeMap<String, crate::Money>,
    pub travel_milli: u32,
    pub autonomy_milli: u32,
    pub cooldown_months: u32,
    pub uprising_per_point_bp: u32,
    pub bankruptcy_growth: i64,
    pub sites: BTreeMap<u32, ColonySite>,
    pub native_groups: BTreeMap<String, NativeGroup>,
    pub regions: BTreeMap<u32, String>,
}
impl Default for ColonyRules {
    fn default() -> Self {
        Self {
            settlement: SettlementRules::default(),
            region_defs: BTreeMap::new(),
            max_colonial_nations: 75,
            max_crown_colonies: 4,
            large_colonial_nation_limit: 10,
            large_colonial_modifiers: Vec::new(),
            subject_nation_modifiers: Vec::new(),
            initial_population: 10,
            annual_growth: 25,
            climate_growth: BTreeMap::new(),
            travel_milli: 300,
            autonomy_milli: 50000,
            cooldown_months: 12,
            uprising_per_point_bp: 100,
            bankruptcy_growth: -200,
            sites: Default::default(),
            native_groups: Default::default(),
            regions: Default::default(),
        }
    }
}
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ColonizationQuote {
    pub distance: u32,
    pub range: u32,
    pub travel_days: u32,
}
#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum ColonyError {
    #[error("invalid colony target")]
    Target,
    #[error("province undiscovered")]
    Undiscovered,
    #[error("no free colonist")]
    Capacity,
    #[error("outside colonial range")]
    Range,
    #[error("no colonist assigned")]
    Unassigned,
    #[error("arrival date out of range")]
    Date,
    #[error("native policy unavailable or already active")]
    NativePolicy,
    #[error("not enough stability to change native policy")]
    Stability,
}
impl ColonyError {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::Target => "colonies.invalid_target",
            Self::Undiscovered => "colonies.undiscovered",
            Self::Capacity => "colonies.capacity",
            Self::Range => "colonies.range",
            Self::Unassigned => "colonies.unassigned",
            Self::Date => "colonies.date",
            Self::NativePolicy => "colonies.native_policy",
            Self::Stability => "colonies.stability",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativePolicy {
    Coexist,
    Trade,
    Hostile,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SettlementRules {
    pub level_declared: bool,
    pub isolated_growth: Option<crate::Money>,
    pub level_tax: Option<crate::Money>,
    pub level_placement: Option<crate::Money>,
    pub aggressive_placement: Option<crate::Money>,
    pub efficiency_placement: Option<crate::Money>,
    pub assimilated_goods: Option<crate::Money>,
    pub trade_assimilation: Option<crate::Money>,
    pub coexist_uprising: Option<crate::Money>,
    pub trade_uprising: Option<crate::Money>,
    pub hostile_growth: Option<crate::Money>,
}
