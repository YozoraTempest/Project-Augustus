// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    GameDate,
    script::{EffectStmt, WeightSpec},
};
use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const REBEL_TAG: &str = "REB";
pub const NATIVE_RAID_KIND: &str = "native_uprising";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum RebelBehavior {
    Separatist,
    Particularist,
    Noble,
    Peasant,
    Religious,
    Pretender,
}

#[derive(Debug, Clone, Serialize)]
pub struct RebelTypeDef {
    pub id: String,
    pub behavior: RebelBehavior,
    pub religion: Option<String>,
    pub morale_permille: u32,
    pub infantry_pct: u8,
    pub cavalry_pct: u8,
    pub artillery_pct: u8,
    pub general: bool,
    pub resilient: bool,
    pub can_negotiate: bool,
    pub defect_delay_months: u16,
    pub spawn_weight: WeightSpec,
    pub siege_won_effects: Vec<EffectStmt>,
    pub demands_enforced_effects: Vec<EffectStmt>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RebelRules {
    pub types: BTreeMap<String, RebelTypeDef>,
    pub years_of_nationalism: i64,
    pub break_days: u32,
    pub morale_per_tech: u32,
    pub revolt_base: u32,
    pub development_multiplier: u32,
    pub chance_per_point_bp: u64,
    pub min_cost: u32,
    pub max_cost: u32,
    pub harsh_reduction: u32,
    pub recent_uprising_months: u32,
    pub provoke_threshold: u32,
    pub provoke_bonus: u32,
    pub unrest_per_year: Option<crate::Money>,
    pub unrest_per_suppression: Option<crate::Money>,
    pub suppression: [u32; 3],
    pub max_suppression: u32,
}
impl Default for RebelRules {
    fn default() -> Self {
        Self {
            types: BTreeMap::new(),
            years_of_nationalism: 30,
            break_days: 730,
            morale_per_tech: 10,
            revolt_base: 5,
            development_multiplier: 100,
            chance_per_point_bp: 50,
            min_cost: 5,
            max_cost: 200,
            harsh_reduction: 30000,
            recent_uprising_months: 0,
            provoke_threshold: 50000,
            provoke_bonus: 500,
            unrest_per_year: None,
            unrest_per_suppression: None,
            suppression: [250; 3],
            max_suppression: 5000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct RebelFaction {
    pub owner_country: String,
    pub kind: String,
    pub target_tag: Option<String>,
    pub friend: Option<String>,
    pub religion: Option<String>,
    pub culture: Option<String>,
    pub leader: Option<String>,
    pub provinces: BTreeSet<u32>,
    pub total_unrest_milli: u64,
    pub progress: u32,
    pub enforce_days: u32,
    pub treated_on: Option<GameDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RebelState {
    pub next_faction_id: u32,
    pub factions: BTreeMap<u32, RebelFaction>,
    pub army_factions: BTreeMap<u32, u32>,
    pub besiegers: BTreeMap<u32, u32>,
    pub province_occupiers: BTreeMap<u32, u32>,
    pub tolerance_penalty_until: BTreeMap<String, GameDate>,
    pub occupied_since: BTreeMap<u32, GameDate>,
    pub separatism_milli: BTreeMap<u32, u32>,
    pub rng: RandomStream,
}
impl Default for RebelState {
    fn default() -> Self {
        Self {
            next_faction_id: 1,
            factions: Default::default(),
            army_factions: Default::default(),
            besiegers: Default::default(),
            province_occupiers: Default::default(),
            tolerance_penalty_until: Default::default(),
            occupied_since: Default::default(),
            separatism_milli: Default::default(),
            rng: RandomStream::seeded(0x5245_4245_4C53_1444),
        }
    }
}
impl RebelState {
    pub fn is_empty(&self) -> bool {
        self.next_faction_id == 1
            && self.factions.is_empty()
            && self.army_factions.is_empty()
            && self.province_occupiers.is_empty()
            && self.occupied_since.is_empty()
            && self.besiegers.is_empty()
            && self.tolerance_penalty_until.is_empty()
            && self.separatism_milli.is_empty()
            && self.rng.count() == 0
    }
    pub fn has_army(&self, id: u32) -> bool {
        self.army_factions.values().any(|&f| f == id)
    }
    pub fn active(&self, id: u32) -> bool {
        self.has_army(id) || self.province_occupiers.values().any(|&f| f == id)
    }
}
