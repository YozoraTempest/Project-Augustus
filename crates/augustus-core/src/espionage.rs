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
#[derive(Debug, Clone, Copy)]
pub struct SpyRules {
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
        if !network.blocked(date) {
            network.blocked_until = None;
        }
        let Some(rate) = active.filter(|_| !network.blocked(date)) else {
            network.change(-i64::from(self.rules.decay_milli) * 1000);
            if network.balance_milli == 0
                && network.remainder_micro == 0
                && network.blocked_until.is_none()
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EspionageSnapshot {
    pub networks: Vec<NetworkRow>,
    pub assignments: Vec<AssignmentRow>,
    pub streams: SpyStreams,
}
