// SPDX-License-Identifier: GPL-3.0-only

use crate::{Result, wire::TCP_PROTOCOL_VERSION};
use augustus_core::{
    SAVE_SCHEMA_VERSION, Simulation, World,
    lockstep::{
        Host, PROTOCOL_VERSION, RANDOM_VERSION, RULES_VERSION, SeatRoster, StateFingerprint,
        content_fingerprint,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize, thiserror::Error)]
#[error("{code} {fields:?}")]
pub struct Reject {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<u64>,
    pub fields: Vec<String>,
}

impl Reject {
    pub fn new(code: &str, fields: Vec<String>) -> Self {
        Self {
            code: code.into(),
            request_id: None,
            fields,
        }
    }
}

pub fn validate_peers(seats: &SeatRoster) -> std::result::Result<(), Reject> {
    let mut peers = BTreeSet::new();
    for peer in seats.values().filter_map(|s| s.peer) {
        if !peers.insert(peer) {
            return Err(Reject::new("duplicate_peer", vec![peer.to_string()]));
        }
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Identity {
    pub protocol: u32,
    pub transport: u32,
    pub rules: u32,
    pub rng: u32,
    pub schema: u32,
    pub content: StateFingerprint,
    pub opening: StateFingerprint,
    pub seats: SeatRoster,
    pub ai: bool,
}

impl Identity {
    pub fn new(world: &World, simulation: &Simulation, host: &Host, ai: bool) -> Result<Self> {
        validate_peers(host.seats())?;
        Ok(Self {
            protocol: PROTOCOL_VERSION,
            transport: TCP_PROTOCOL_VERSION,
            rules: RULES_VERSION,
            rng: RANDOM_VERSION,
            schema: SAVE_SCHEMA_VERSION,
            content: content_fingerprint(world)?,
            opening: host.fingerprint(world, simulation)?,
            seats: host.seats().clone(),
            ai,
        })
    }

    pub fn check(&self, other: &Self) -> std::result::Result<(), Reject> {
        let mut fields = Vec::new();
        for (name, different) in [
            ("transport", self.transport != other.transport),
            ("protocol", self.protocol != other.protocol),
            ("rules", self.rules != other.rules),
            ("rng", self.rng != other.rng),
            ("schema", self.schema != other.schema),
            ("seats", self.seats != other.seats),
            ("ai", self.ai != other.ai),
        ] {
            if different {
                fields.push(name.to_owned());
            }
        }
        for (name, left, right) in [
            ("content", &self.content, &other.content),
            ("opening", &self.opening, &other.opening),
        ] {
            fields.extend(
                left.diff_domains(right)
                    .into_iter()
                    .map(|d| format!("{name}.{d}")),
            );
        }
        if fields.is_empty() {
            Ok(())
        } else {
            Err(Reject::new("identity_mismatch", fields))
        }
    }
}
