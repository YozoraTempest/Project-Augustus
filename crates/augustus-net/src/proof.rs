// SPDX-License-Identifier: GPL-3.0-only

use crate::{Result, transport::Rejection};
use augustus_core::{
    CommandOutcome, EventSink, GameDate,
    lockstep::{FrameOutcome, PeerId, StateFingerprint},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum DivergenceKind {
    Frame,
    Calendar,
    Receipts,
    Events,
    State,
    MissingProof,
}

#[derive(Clone, Debug, Serialize, Deserialize, thiserror::Error)]
#[error("OOS generation={generation} frame={frame} peer={peer} kind={kind:?} domains={domains:?}")]
pub struct Divergence {
    pub generation: u64,
    pub frame: u64,
    pub peer: PeerId,
    pub kind: DivergenceKind,
    pub domains: Vec<String>,
}

pub fn check_state(
    generation: u64,
    frame: u64,
    peer: PeerId,
    expected: &StateFingerprint,
    actual: &StateFingerprint,
) -> std::result::Result<(), Divergence> {
    let domains = expected.diff_domains(actual);
    if domains.is_empty() {
        Ok(())
    } else {
        Err(Divergence {
            generation,
            frame,
            peer,
            kind: DivergenceKind::State,
            domains,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Proof {
    pub frame: u64,
    pub date: GameDate,
    pub days: u32,
    pub state: Option<StateFingerprint>,
    pub receipts: Vec<Value>,
    pub events: Vec<Value>,
    pub rejected: Vec<Rejection>,
    pub done: bool,
}

impl Proof {
    pub fn from_execution(
        outcome: &FrameOutcome,
        events: &EventSink,
        date: GameDate,
        state: Option<StateFingerprint>,
        rejected: Vec<Rejection>,
        done: bool,
    ) -> Result<Self> {
        let receipts = outcome
            .receipts
            .iter()
            .map(|receipt| {
                let result = match &receipt.result {
                    Ok((outcome, route_changed)) => {
                        let outcome = match outcome {
                            CommandOutcome::Applied => json!({"type": "applied"}),
                            CommandOutcome::IdeaGroupSelected { group } => json!({"type": "idea_group_selected", "group": group}),
                            CommandOutcome::IdeaBought { group, idea, branch, paid } => json!({"type": "idea_bought", "group": group, "idea": idea, "branch": branch, "paid": paid}),
                            CommandOutcome::TechnologyAdvanced { branch, level, paid } => json!({"type": "technology_advanced", "branch": branch, "level": level, "paid": paid}),
                            CommandOutcome::FleetSplit { new_fleet_id } => {
                                json!({"type": "fleet_split", "new_fleet_id": new_fleet_id})
                            }
                            CommandOutcome::ArmySplit { new_army_id } => {
                                json!({"type": "army_split", "new_army_id": new_army_id})
                            }
                            CommandOutcome::ArmyReorganized {
                                army_id,
                                left_army_id,
                                changed,
                            } => {
                                json!({
                                    "type": "army_reorganized", "army_id": army_id,
                                    "left_army_id": left_army_id, "changed": changed,
                                })
                            }
                        };
                        json!({"ok": outcome, "route_changed": route_changed})
                    }
                    Err(error) => json!({"error": error.error_code()}),
                };
                json!({"seat": receipt.seat, "sequence": receipt.sequence, "result": result})
            })
            .collect();
        Ok(Self {
            frame: outcome.frame,
            date,
            days: outcome.days,
            state,
            receipts,
            events: events
                .query(0, None, None)
                .map(serde_json::to_value)
                .collect::<std::result::Result<_, _>>()?,
            rejected,
            done,
        })
    }

    // Preserve the first failing execution check, even when state also differs.
    pub fn check(
        &self,
        actual: &Self,
        generation: u64,
        peer: PeerId,
    ) -> std::result::Result<(), Divergence> {
        use DivergenceKind::*;
        let failure = if self.frame != actual.frame {
            Some(Frame)
        } else if self.date != actual.date || self.days != actual.days {
            Some(Calendar)
        } else if self.receipts != actual.receipts {
            Some(Receipts)
        } else if self.events != actual.events {
            Some(Events)
        } else {
            None
        };
        let domains = match (&self.state, &actual.state) {
            (Some(a), Some(b)) => a.diff_domains(b),
            _ => Vec::new(),
        };
        let kind = match failure {
            Some(kind) => kind,
            None if self.state.is_some() != actual.state.is_some() => MissingProof,
            None if !domains.is_empty() => State,
            None => return Ok(()),
        };
        Err(Divergence {
            generation,
            frame: actual.frame,
            peer,
            kind,
            domains,
        })
    }
}
