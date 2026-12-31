// SPDX-License-Identifier: GPL-3.0-only

use crate::{Army, Money, TimedTask};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipKind {
    Light,
    Heavy,
    Galley,
    Transport,
}

#[derive(Debug, Clone, Copy, PartialOrd, Ord, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecialShip {
    Geobukseon,
    Galleass,
    VocIndiamen,
    Galleon,
    Caravel,
    ManOfWar,
}

impl ShipKind {
    pub const ALL: [Self; 4] = [Self::Light, Self::Heavy, Self::Galley, Self::Transport];
    pub const fn id(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Heavy => "heavy",
            Self::Galley => "galley",
            Self::Transport => "transport",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipDefinition {
    pub id: String,
    pub kind: ShipKind,
    pub dip_tech: u32,
    pub cost: Money,
    pub days: u32,
    pub sailors: u32,
    pub speed: Money,
    pub annual_maintenance: Money,
    pub hull: u32,
    pub cannons: u32,
    #[serde(default)]
    pub trade_power: Money,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct FlagshipRules {
    pub dip_tech: u32,
    pub required_sailors: u32,
    pub cost: Money,
    pub sailors: u32,
    pub days: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct NavalRules {
    pub ships: BTreeMap<String, ShipDefinition>,
    /// 贸易商品定义的 `province.naval_forcelimit` 固定省份加成。
    pub goods_naval_forcelimit: BTreeMap<String, Money>,
    pub ports: BTreeMap<u32, u32>,
    pub flagship: Option<FlagshipRules>,
    pub unload_friendly: Option<u32>,
    pub unload_enemy: Option<u32>,
    pub landing_coasts: BTreeMap<u32, BTreeSet<u32>>,
    pub port_anchors: BTreeMap<u32, [u32; 2]>,
    pub port_distances: BTreeMap<u32, u32>,
    pub sea_edges: BTreeMap<u32, BTreeMap<u32, u32>>,
    pub straits: BTreeMap<u32, BTreeMap<u32, u32>>,
    pub inland_seas: BTreeSet<u32>,
    pub galley_inland_bonus: Money,
    /// 未声明基础宽度的内容沿用全舰交火。
    pub engagement_base: Option<u32>,
    pub engagement_by_tech: BTreeMap<u32, u32>,
    pub engagement_cost: BTreeMap<ShipKind, u32>,
    pub coastal_engagement_modifier: Money,
    /// 每月损耗上限，单位为满船体的千分之一。
    pub sea_attrition_cap: Option<u32>,
    pub sailors_per_development: u32,
    pub recovery_months: u32,
    pub min_monthly_sailors: u32,
    pub sailor_upkeep: Money,
    pub tech_maintenance: Money,
    /// 海图有补给范围定义时，按与陆地接壤的海区索引范围内港口。
    pub coastal_supply: Option<BTreeMap<u32, Vec<u32>>>,
    pub open_sea_path_penalty: u32,
    pub exploration_travel_time: Option<u32>,
    pub sailor_shortage_attrition: Money,
    pub reduced_attrition_tech: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fleet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mission: Option<FleetMission>,
    /// 建造国随船号保留。战利品不占俘获国建造名额。
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::unique_map::deserialize"
    )]
    pub flagships: BTreeMap<u32, String>,

    pub country: String,
    pub province: u32,
    pub ships: BTreeMap<u32, String>,
    pub movement: Option<Voyage>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub condition: BTreeMap<u32, ShipCondition>,
    #[serde(default)]
    pub retreating: bool,
    /// 指向将领名册中的提督或探险家；无指挥官时为空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admiral: Option<u32>,
    /// 探险家已受招募并随这支舰队行动。
    #[serde(default)]
    pub explorer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipCondition {
    pub hull: u32,
    pub morale: u32,
}

impl Default for ShipCondition {
    fn default() -> Self {
        Self {
            hull: 1000,
            morale: 1000,
        }
    }
}

impl Fleet {
    pub fn ship_condition(&self, id: u32) -> ShipCondition {
        self.condition.get(&id).copied().unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voyage {
    pub path: Vec<u32>,
    pub leg: TimedTask,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShipQuote {
    pub model: String,
    pub cost: Money,
    pub sailors: u32,
    pub task: TimedTask,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipOrder {
    #[serde(default)]
    pub site_order: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flagship_payment: Option<(Money, u32)>,

    pub id: u32,
    pub country: String,
    pub model: String,
    pub task: TimedTask,
}

/// Private battle ledger. Only class totals appear in visible reports.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PendingShipLoss {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flagship: Option<String>,
    pub owner: String,
    pub war: u32,
    pub sea: u32,
    pub attackers: BTreeSet<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NavalState {
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::unique_map::deserialize"
    )]
    pub special_ships: BTreeMap<u32, SpecialShip>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::unique_map::deserialize"
    )]
    pub ship_payments: BTreeMap<u32, (Money, u32)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pending_ship_losses: BTreeMap<u32, PendingShipLoss>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub blockade_participation: BTreeMap<u32, BTreeMap<String, Money>>,
    pub fleets: BTreeMap<u32, Fleet>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub expeditions: BTreeMap<String, Expedition>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cargo: BTreeMap<u32, BTreeMap<u32, Army>>,
    pub orders: BTreeMap<u32, Vec<ShipOrder>>,
    // Absent entries are full pools.
    pub sailors: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub months_at_sea: BTreeMap<u32, u32>,
    pub last_id: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub battles: Vec<NavalBattle>,
    #[serde(default, skip_serializing_if = "std::collections::VecDeque::is_empty")]
    pub battle_reports: std::collections::VecDeque<NavalBattleReport>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct NavalBattleSide {
    pub countries: BTreeSet<String>,
    pub ships: BTreeMap<u32, ShipKind>,
    pub sunk: BTreeSet<u32>,
}

impl NavalBattleSide {
    fn totals(&self, ships: impl Iterator<Item = ShipKind>) -> [u32; 4] {
        let mut counts = [0; 4];
        for ship in ships {
            let index = ShipKind::ALL.iter().position(|kind| *kind == ship).unwrap();
            counts[index] += 1;
        }
        counts
    }

    pub fn report(&self) -> NavalBattleTotals {
        NavalBattleTotals {
            countries: self.countries.iter().cloned().collect(),
            entered: self.totals(self.ships.values().copied()),
            captured: [0; 4],
            sunk: self.totals(self.sunk.iter().map(|id| self.ships[id])),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NavalBattle {
    pub war: u32,
    pub sea: u32,
    pub started: crate::GameDate,
    pub sides: [NavalBattleSide; 2],
}

/// 舰队交战后交给海战报告的真实参战及击沉数据。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NavalBattleReport {
    pub seq: u64,
    pub sea: u32,
    pub ended: crate::GameDate,
    pub winner: Option<usize>,
    pub sides: [NavalBattleTotals; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavalBattleTotals {
    pub countries: Vec<String>,
    /// 按 `ShipKind::ALL` 排列的累计参战船数。
    pub entered: [u32; 4],
    /// 按 `ShipKind::ALL` 排列的实际击沉船数。
    pub sunk: [u32; 4],
    /// Ships lost to the opposing side, excluded from sunk.
    #[serde(default, skip_serializing_if = "no_captures")]
    pub captured: [u32; 4],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expedition {
    pub army: u32,
    pub carrier: u32,
    pub port: u32,
    pub sea: u32,
    pub target: u32,
    pub enemy: String,
    pub regiments: usize,
    pub returning: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportLoad {
    pub capacity: usize,
    pub loaded: usize,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum NavalError {
    #[error("Recruiting explorers is not available")]
    ExplorerUnavailable,
    #[error("This fleet already has an explorer")]
    ExplorerAssigned,
    #[error("No active mission")]
    NoActiveMission,
    #[error("Fleet embarked")]
    FleetEmbarked,
    #[error("Fleet in combat")]
    FleetInCombat,
    #[error("Trade node inland")]
    TradeNodeInland,
    #[error("Unknown trade node")]
    UnknownTradeNode,
    #[error("No light ships")]
    NoLightShips,
    #[error("Unknown country")]
    Country,
    #[error("Select a port")]
    Port,
    #[error("The port must be owned and controlled by your country")]
    Control,
    #[error("No ship of this class is enabled by your diplomatic technology")]
    Technology,
    #[error("Requires {cost} ducats, only {available} available")]
    Funds { cost: Money, available: Money },
    #[error("Requires {cost} sailors, only {available} available")]
    Sailors { cost: u32, available: u32 },
    #[error("No usable fleet with that identifier")]
    Fleet,
    #[error("No sea route to this destination")]
    Route,
    #[error("Fleets must be stationary and in the same location to regroup")]
    Stationary,
    #[error("Fleet is engaged in battle or retreating")]
    Engaged,
    #[error("Select some, but not all, ships in the fleet")]
    Split,
    #[error("The port has another country's shipbuilding queue")]
    Queue,
    #[error("No eligible army with that identifier")]
    Army,
    #[error("Transport operations require a stationary fleet")]
    TransportMoving,
    #[error("The army and fleet must be stationary in the same owned and controlled port")]
    EmbarkPort,
    #[error("Requires {required} transport slots, only {available} available")]
    Capacity { required: usize, available: usize },
    #[error("Cannot land here from the fleet's present location")]
    Landing,
    #[error("Naval order exceeds the game limit")]
    Limit,
    #[error("Cannot privateer in this trade node")]
    PrivateeringUnavailable,
}

impl NavalError {
    pub const fn error_code(&self) -> &'static str {
        match self {
            Self::ExplorerUnavailable => "naval.explorer_unavailable",
            Self::ExplorerAssigned => "naval.explorer_assigned",
            Self::FleetEmbarked => "naval.fleet_embarked",
            Self::FleetInCombat => "naval.fleet_in_combat",
            Self::TradeNodeInland => "naval.trade_node_inland",
            Self::UnknownTradeNode => "naval.unknown_trade_node",
            Self::NoLightShips => "naval.no_light_ships",
            Self::Country => "naval.unknown_country",
            Self::Port => "naval.not_port",
            Self::Control => "naval.not_controlled",
            Self::Technology => "naval.technology",
            Self::Funds { .. } => "naval.funds",
            Self::Sailors { .. } => "naval.sailors",
            Self::Fleet => "naval.unknown_fleet",
            Self::Route => "naval.no_route",
            Self::Stationary => "naval.regroup_location",
            Self::Engaged => "naval.engaged",
            Self::Split => "naval.split",
            Self::Queue => "naval.foreign_queue",
            Self::Army => "naval.transport_army",
            Self::TransportMoving => "naval.transport_moving",
            Self::EmbarkPort => "naval.embark_port",
            Self::Capacity { .. } => "naval.transport_capacity",
            Self::Landing => "naval.illegal_landing",
            Self::PrivateeringUnavailable => "naval.privateering_unavailable",
            Self::Limit => "naval.limit",
            Self::NoActiveMission => "naval.no_active_mission",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FleetMission {
    ProtectTrade { node_id: String },
    Privateer { node_id: String },
}
impl FleetMission {
    pub fn node_id(&self) -> &str {
        match self {
            Self::ProtectTrade { node_id } | Self::Privateer { node_id } => node_id,
        }
    }
}

fn no_captures(counts: &[u32; 4]) -> bool {
    *counts == [0; 4]
}
