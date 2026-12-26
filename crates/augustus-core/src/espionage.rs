// SPDX-License-Identifier: GPL-3.0-only

//! Private networks use thousandths of a point, carrying millionths between ticks.
use crate::{GameDate, SpyAssignment};
use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_NETWORK_MILLI: u32 = 100_000;
pub const ESPIONAGE_SCHEMA_VERSION: u32 = 20;

/// Directed actor and network host. Callers resolve the host before spending.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NetworkKey {
    pub actor: String,
    pub host: String,
}

impl NetworkKey {
    pub fn new(actor: &str, host: &str) -> Self {
        Self {
            actor: actor.into(),
            host: host.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpyNetwork {
    pub balance_milli: u32,
    pub remainder_micro: u16,
    pub last_settled: Option<GameDate>,
    /// First day on which building can resume. Spending remains available.
    pub blocked_until: Option<GameDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovered_until: Option<GameDate>,
}

impl SpyNetwork {
    pub fn blocked(self, date: GameDate) -> bool {
        self.blocked_until.is_some_and(|end| date < end)
    }

    pub(crate) fn valid(self, date: GameDate) -> bool {
        self.balance_milli <= MAX_NETWORK_MILLI
            && self.remainder_micro < 1000
            && (self.balance_milli < MAX_NETWORK_MILLI || self.remainder_micro == 0)
            && self.last_settled.is_none_or(|last| last <= date)
            && self
                .blocked_until
                .is_none_or(|end| self.last_settled.is_some_and(|last| last < end))
    }

    pub(crate) fn change(&mut self, micro: i64) {
        let total =
            (i64::from(self.balance_milli) * 1000 + i64::from(self.remainder_micro) + micro)
                .clamp(0, i64::from(MAX_NETWORK_MILLI) * 1000);
        self.balance_milli = (total / 1000) as u32;
        self.remainder_micro = (total % 1000) as u16;
    }
}

/// Simulation inputs. Defaults are an original monthly model, pending runtime calibration.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct SpyRules {
    pub share_wartime_infiltration: bool,
    pub siege_permille: u16,
    pub ae_discount_permille: u16,
    pub study_per_level_permille: u16,
    pub study_cap_permille: u16,
    pub growth_milli: u32,
    pub decay_milli: u32,
    pub discovery_threshold_milli: u32,
    pub monthly_discovery_ppm: u32,
    pub counter_speed_permille: i32,
    pub counter_detection_permille: i32,
    pub loss_min_points: u16,
    pub loss_max_points: u16,
    pub cooldown_months: u32,
}

impl Default for SpyRules {
    fn default() -> Self {
        Self {
            share_wartime_infiltration: false,
            siege_permille: 200,
            ae_discount_permille: 300,
            study_per_level_permille: 50,
            study_cap_permille: 300,
            growth_milli: 1500,
            decay_milli: 1000,
            discovery_threshold_milli: 25_000,
            monthly_discovery_ppm: 250_000 / 12,
            counter_speed_permille: -500,
            counter_detection_permille: 330,
            loss_min_points: 10,
            loss_max_points: 30,
            cooldown_months: 12,
        }
    }
}

/// Effective, reversible sources for a single directed pair.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpyModifiers {
    pub offence_permille: i32,
    pub targeted_offence_permille: i32,
    pub rival_permille: i32,
    pub distance_penalty_permille: i32,
    pub defence_permille: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpyRateBreakdown {
    pub modifiers: SpyModifiers,
    pub counterespionage: bool,
    pub growth_micro: i64,
    pub monthly_discovery_ppm: u32,
    pub loss_min_points: u16,
    pub loss_max_points: u16,
}

impl SpyRules {
    pub fn rates(self, modifiers: SpyModifiers, counter: bool) -> SpyRateBreakdown {
        let speed = 1000
            + i64::from(modifiers.offence_permille)
            + i64::from(modifiers.targeted_offence_permille)
            + i64::from(modifiers.rival_permille)
            - i64::from(modifiers.distance_penalty_permille)
            + if counter {
                i64::from(self.counter_speed_permille)
            } else {
                0
            };
        let detection = 1000
            + i64::from(modifiers.defence_permille)
            + if counter {
                i64::from(self.counter_detection_permille)
            } else {
                0
            };
        SpyRateBreakdown {
            modifiers,
            counterespionage: counter,
            growth_micro: (i64::from(self.growth_milli).saturating_mul(speed))
                .clamp(0, i64::from(MAX_NETWORK_MILLI) * 1000),
            monthly_discovery_ppm: (i64::from(self.monthly_discovery_ppm).saturating_mul(detection)
                / 1000)
                .clamp(0, 1_000_000) as u32,
            loss_min_points: self.loss_min_points,
            loss_max_points: self.loss_max_points.max(self.loss_min_points),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpyStreams {
    #[serde(deserialize_with = "RandomStream::deserialize_complete")]
    discovery: RandomStream,
    #[serde(deserialize_with = "RandomStream::deserialize_complete")]
    loss: RandomStream,
}

impl Default for SpyStreams {
    fn default() -> Self {
        Self {
            discovery: RandomStream::seeded(0x5350_595f_4649_4e44),
            loss: RandomStream::seeded(0x5350_595f_4c4f_5353),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct EspionageState {
    pub rules: SpyRules,
    pub serial: u64,
    pub revisions: BTreeMap<String, u64>,
    pub operations: BTreeMap<u64, CovertOperation>,
    pub privileges: BTreeMap<String, CovertPrivileges>,
    pub idea_privileges: std::sync::Arc<CovertIdeas>,
    pub scripts: std::sync::Arc<BTreeMap<String, CovertScript>>,
    pub capabilities: CovertCapabilities,
    pub modifiers: BTreeMap<NetworkKey, SpyModifiers>,
    pub networks: BTreeMap<NetworkKey, SpyNetwork>,
    pub streams: SpyStreams,
}

impl EspionageState {
    /// Returns true only on discovery, when the caller must send the assigned diplomat home.
    pub fn settle(
        &mut self,
        key: &NetworkKey,
        date: GameDate,
        active: Option<SpyRateBreakdown>,
    ) -> bool {
        let Some(network) = self.networks.get_mut(key) else {
            return false;
        };
        if network
            .last_settled
            .is_some_and(|last| (last.year(), last.month()) >= (date.year(), date.month()))
        {
            return false;
        }
        network.last_settled = Some(date);
        if network.discovered_until.is_some_and(|end| date >= end) {
            network.discovered_until = None;
        }
        if !network.blocked(date) {
            network.blocked_until = None;
        }
        let Some(rate) = active.filter(|_| !network.blocked(date)) else {
            network.change(-i64::from(self.rules.decay_milli) * 1000);
            if network.balance_milli == 0
                && network.remainder_micro == 0
                && network.blocked_until.is_none()
                && network.discovered_until.is_none()
            {
                self.networks.remove(key);
            }
            return false;
        };
        network.change(rate.growth_micro);
        let above = network.balance_milli > self.rules.discovery_threshold_milli
            || (network.balance_milli == self.rules.discovery_threshold_milli
                && network.remainder_micro > 0);
        if !above
            || rate.monthly_discovery_ppm == 0
            || self.streams.discovery.next_bounded(1_000_000)
                >= u64::from(rate.monthly_discovery_ppm)
        {
            return false;
        }
        let span = u64::from(rate.loss_max_points - rate.loss_min_points) + 1;
        let loss = u64::from(rate.loss_min_points) + self.streams.loss.next_bounded(span);
        network.change(-(loss as i64) * 1_000_000);
        network.blocked_until = date
            .checked_add_months(self.rules.cooldown_months)
            .filter(|&end| end > date);
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SpyError {
    #[error("invalid country pair or unknown target")]
    InvalidTarget,
    #[error("mission already assigned")]
    Duplicate,
    #[error("no free diplomat")]
    NoDiplomat,
    #[error("mission is not assigned")]
    NotAssigned,
    #[error("network building blocked until {0}")]
    Blocked(GameDate),
    #[error("insufficient network balance")]
    InsufficientBalance,
    #[error("diplomat return date outside calendar")]
    Calendar,
    #[error("covert order changed")]
    Stale,
    #[error("action unavailable")]
    Unavailable,
    #[error("insufficient treasury")]
    Treasury,
    #[error("unsupported covert script")]
    Script,
    #[error("invalid espionage state")]
    InvalidState,
}

/// Dynamic countries are distinguished by their founding dates across loads.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkRow {
    pub key: NetworkKey,
    pub actor_founded: Option<GameDate>,
    pub host_founded: Option<GameDate>,
    pub network: SpyNetwork,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssignmentRow {
    pub actor: String,
    pub actor_founded: Option<GameDate>,
    pub target_founded: Option<GameDate>,
    pub slot: usize,
    pub assignment: SpyAssignment,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct EspionageSnapshot {
    pub serial: u64,
    pub revisions: BTreeMap<String, u64>,
    pub operations: Vec<CovertOperation>,
    pub privileges: BTreeMap<String, CovertPrivileges>,
    pub networks: Vec<NetworkRow>,
    pub assignments: Vec<AssignmentRow>,
    pub streams: SpyStreams,
}

/// Installed from the effective technology files. Missing entries grant no capability.
#[derive(Debug, Clone)]
pub struct CovertCapabilities(pub BTreeMap<String, (crate::MonarchPowerKind, u32)>);

impl Default for CovertCapabilities {
    fn default() -> Self {
        use crate::MonarchPowerKind::{Adm, Dip};
        Self(
            [
                ("may_fabricate_claims", Dip, 0),
                ("may_support_rebels", Adm, 3),
                ("may_steal_maps", Dip, 6),
                ("may_study_technology", Dip, 9),
                ("may_slander_merchants", Dip, 12),
                ("may_sabotage_recruitment", Dip, 15),
                ("may_sow_discontent", Dip, 18),
                ("may_sabotage_reputation", Dip, 21),
                ("may_corrupt_officials", Dip, 24),
                ("may_agitate_for_liberty", Dip, 27),
                ("may_infiltrate_administration", Dip, 30),
            ]
            .into_iter()
            .map(|(k, b, l)| (k.into(), (b, l)))
            .collect(),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CovertKind {
    StartNetwork,
    RecallNetwork,
    StartCounterespionage,
    RecallCounterespionage,
    FabricateClaim,
    ClaimState,
    JustifyTradeConflict,
    SupportRebels,
    StealMaps,
    SlanderMerchants,
    SabotageRecruitment,
    SowDiscontent,
    SabotageReputation,
    CorruptOfficials,
    AgitateForLiberty,
    InfiltrateAdministration,
    Scripted(String),
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CovertSelection {
    None,
    Province { province: u32, beneficiary: String },
    Area { area: String, beneficiary: String },
    Node(String),
    Faction(u32),
    Region(String),
    Operation(u64),
}

/// Only this summary is suitable for a seat. The authoritative order never leaves the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CovertQuote {
    pub network_milli: u32,
    pub treasury: crate::Money,
    pub count: usize,
    pub expires_on: Option<GameDate>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CovertOrder {
    pub(crate) actor: String,
    pub(crate) target: String,
    pub(crate) kind: CovertKind,
    pub(crate) selection: CovertSelection,
    pub(crate) expected: ExpectedCovert,
}

/// Public confirmation. Never serialize the authoritative order or its map difference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CovertConfirmation {
    pub target: String,
    pub kind: CovertKind,
    pub selection: CovertSelection,
    pub date: GameDate,
    pub revision: u64,
    pub founded: [Option<GameDate>; 4],
    pub balance_milli: u32,
    pub treasury: crate::Money,
    pub quote: CovertQuote,
}
impl CovertOrder {
    pub fn confirmation(&self) -> CovertConfirmation {
        let e = &self.expected;
        CovertConfirmation {
            target: self.target.clone(),
            kind: self.kind.clone(),
            selection: self.selection.clone(),
            date: e.date,
            revision: e.revision,
            founded: e.founded,
            balance_milli: e.network.balance_milli,
            treasury: e.treasury,
            quote: e.quote.clone(),
        }
    }
    pub fn quote(&self) -> &CovertQuote {
        &self.expected.quote
    }
    pub fn target(&self) -> &str {
        &self.target
    }
    pub fn kind(&self) -> &CovertKind {
        &self.kind
    }
    pub fn selection(&self) -> &CovertSelection {
        &self.selection
    }
}
impl std::fmt::Debug for CovertOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CovertOrder")
            .field("actor", &self.actor)
            .field("target", &self.target)
            .field("kind", &self.kind)
            .field("selection", &self.selection)
            .field("quote", self.quote())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ExpectedCovert {
    pub quote: CovertQuote,
    pub date: GameDate,
    pub revision: u64,
    pub slot: Option<usize>,
    pub network: SpyNetwork,
    pub host: String,
    pub founded: [Option<GameDate>; 4],
    pub treasury: crate::Money,
    pub tech: [Option<u32>; 2],
    pub provinces: Vec<u32>,
    pub effect: Option<CovertEffect>,
    pub resources: Vec<(String, String, i64)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CovertEffect {
    Claims {
        beneficiary: String,
        provinces: Vec<u32>,
    },
    CasusBelli(String),
    Support {
        faction: u32,
        kind: String,
        uprising: bool,
    },
    Agitation {
        amount: u8,
        winding_down: bool,
    },
    Infiltration {
        war: Option<u32>,
    },
    Modifier(String),
    Visit(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CovertOperation {
    pub id: u64,
    pub actor: String,
    pub target: String,
    pub host: String,
    pub founded: [Option<GameDate>; 4],
    pub started_on: GameDate,
    pub expires_on: GameDate,
    pub kind: CovertKind,
    pub effect: CovertEffect,
    pub paid_milli: u32,
    pub paid_gold: crate::Money,
}

/// The content layer strips unsupported operators and parameterized clauses by rejecting the action.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CovertClause {
    pub key: String,
    pub value: Option<String>,
    pub children: Vec<CovertClause>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CovertScript {
    pub visible: Vec<CovertClause>,
    pub allowed: Vec<CovertClause>,
    pub accept: Vec<CovertClause>,
    pub ai: Vec<CovertClause>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CovertPrivileges {
    pub claim_states: bool,
    pub action_cost_permille: i16,
    pub support_efficiency_permille: i16,
    pub actions: std::collections::BTreeSet<String>,
}

/// Group -> idea ID (or completion bonus) -> directional action permissions.
pub type CovertIdeas = BTreeMap<String, BTreeMap<String, CovertPrivileges>>;

/// Declaration and treaty constraints for the next protocol's typed war command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CovertWarGoal {
    SpyDiscovered,
    BlockadePorts,
    EnforceRebelDemands { faction: u32 },
    EstablishEyalet,
    ForceTributary,
    SpreadFaith,
}
impl CovertWarGoal {
    pub const ALL: [Self; 6] = [
        Self::SpyDiscovered,
        Self::BlockadePorts,
        Self::EnforceRebelDemands { faction: 0 },
        Self::ForceTributary,
        Self::EstablishEyalet,
        Self::SpreadFaith,
    ];
    pub fn war_goal(self) -> &'static str {
        match self {
            Self::SpyDiscovered => "superiority_spy",
            Self::BlockadePorts => "blockade_ports",
            Self::EnforceRebelDemands { .. } => "take_capital_support_rebels",
            Self::ForceTributary => "take_capital_force_tributary",
            Self::EstablishEyalet => "take_capital_eyalet_war",
            Self::SpreadFaith => "superiority_spread_the_true_faith",
        }
    }
    pub fn objective(self) -> &'static str {
        match self {
            Self::SpyDiscovered | Self::SpreadFaith => "superiority",
            Self::BlockadePorts => "blockade_ports",
            _ => "take_capital",
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::SpyDiscovered => "cb_spy_discovered",
            Self::BlockadePorts => "cb_trade_conflict",
            Self::EnforceRebelDemands { .. } => "cb_support_rebels",
            Self::EstablishEyalet => "cb_ottoman_subjugation_war",
            Self::ForceTributary => "cb_force_tributary_mission",
            Self::SpreadFaith => "cb_spread_the_true_faith",
        }
    }
    pub fn attacker_terms(self) -> &'static [&'static str] {
        match self {
            Self::SpyDiscovered => &["po_revoke_cores", "po_gold", "po_concede_defeat"],
            Self::BlockadePorts => &[
                "po_gold",
                "po_concede_defeat",
                "po_trade_power",
                "po_steer_trade",
            ],
            Self::EnforceRebelDemands { .. } => &["po_enforce_rebel_demands"],
            Self::EstablishEyalet => &["po_establish_eyalet", "po_demand_provinces"],
            Self::ForceTributary => &["po_subjugate_tributary_state"],
            Self::SpreadFaith => &[
                "po_change_religion",
                "po_gold",
                "po_change_culture",
                "po_change_culture_same_culture_group",
            ],
        }
    }
    pub fn allows_attacker_terms(self, terms: &[&str]) -> bool {
        terms
            .iter()
            .all(|term| self.attacker_terms().contains(term))
            && (!terms.contains(&"po_demand_provinces") || terms.contains(&"po_establish_eyalet"))
    }
}
