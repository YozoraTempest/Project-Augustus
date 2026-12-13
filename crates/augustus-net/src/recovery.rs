// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Result,
    identity::{Identity, Reject, validate_peers},
    proof::{Proof, check_state},
    transport::{Game, Input, LocalReplica, Verification, view},
    wire::{Response, receive_frame, response, write_message},
};
use augustus_core::lockstep::{Checkpoint, PeerId, SeatRoster, StateFingerprint};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, net::TcpStream};

pub const HISTORY: usize = 256;

#[derive(Clone, Serialize, Deserialize)]
pub struct RecoveryPoint {
    identity: Identity,
    room_id: u64,
    generation: u64,
    base_frame: u64,
    base_state: StateFingerprint,
    seats: SeatRoster,
    checkpoint: Checkpoint,
}

impl RecoveryPoint {
    fn capture(game: &Game, room_id: u64, base_state: StateFingerprint) -> Result<Self> {
        Ok(Self {
            identity: game.identity.clone(),
            room_id,
            generation: game.host.generation(),
            base_frame: game.host.last_frame(),
            base_state,
            seats: game.host.seats().clone(),
            checkpoint: game.host.checkpoint(&game.world, &game.simulation)?,
        })
    }

    fn restore(
        self,
        opening: &Game,
        peer: PeerId,
        verification: Verification,
    ) -> Result<LocalReplica> {
        opening.identity.check(&self.identity)?;
        if self.generation != opening.host.generation()
            || self.checkpoint.generation() != self.generation
            || self.checkpoint.last_frame() != self.base_frame
        {
            return Err(Reject::new("checkpoint_context", vec![]).into());
        }
        let (mut world, simulation, replica) = self.checkpoint.restore(&opening.world, 32)?;
        validate_peers(replica.seats())?;
        if replica.seats() != &self.seats
            || self.seats.iter().any(|(id, s)| {
                opening
                    .identity
                    .seats
                    .get(id)
                    .is_none_or(|original| original.country != s.country)
            })
            || self.seats.len() != opening.identity.seats.len()
        {
            return Err(Reject::new("checkpoint_roster", vec![]).into());
        }
        world.track_player_visibility(view(replica.seats(), peer));
        let local = LocalReplica {
            world,
            simulation,
            replica,
            peer,
            verification,
        };
        let actual = local.fingerprint()?;
        check_state(
            self.generation,
            self.base_frame,
            peer,
            &self.base_state,
            &actual,
        )?;
        if self.base_frame == 0 {
            check_state(self.generation, 0, peer, &opening.identity.opening, &actual)?;
        }
        Ok(local)
    }
}

pub struct Journal {
    base: RecoveryPoint,
    pending: Option<RecoveryPoint>,
    proofs: VecDeque<Proof>,
    verification: Verification,
}

impl Journal {
    pub fn new(game: &Game, verification: Verification) -> Result<Self> {
        let room_id = getrandom::u64().map_err(|e| e.to_string())?;
        Ok(Self {
            base: RecoveryPoint::capture(game, room_id, game.identity.opening.clone())?,
            pending: None,
            proofs: VecDeque::new(),
            verification,
        })
    }

    pub fn room_id(&self) -> u64 {
        self.base.room_id
    }

    pub fn append(&mut self, game: &Game, proof: &Proof) -> Result<()> {
        self.proofs.push_back(proof.clone());
        if self.proofs.len() >= HISTORY {
            // Roll forward even when a disconnected peer cannot acknowledge.
            let state = game.host.fingerprint(&game.world, &game.simulation)?;
            self.base = RecoveryPoint::capture(game, self.room_id(), state)?;
            self.pending = None;
            self.proofs.clear();
        } else if self.pending.is_none() && self.verification.checkpoint(proof.frame) {
            let state = proof.state.clone().ok_or("missing_checkpoint_proof")?;
            self.pending = Some(RecoveryPoint::capture(game, self.room_id(), state)?);
        }
        Ok(())
    }

    // Keep unacknowledged receipts replayable until the next checkpoint is confirmed.
    pub fn acknowledge(&mut self, confirmed: u64) {
        if let Some(next) = self.pending.take_if(|p| p.base_frame <= confirmed) {
            self.base = next;
            self.proofs.retain(|p| p.frame > self.base.base_frame);
        }
    }

    pub fn send(&self, stream: &mut TcpStream, game: &Game, done: bool) -> Result<()> {
        let through = game.host.last_frame();
        write_message(
            stream,
            &Response::Checkpoint {
                point: Box::new(self.base.clone()),
                through,
                verification: self.verification,
            },
        )?;
        for (sealed, proof) in game
            .host
            .frames_after(self.base.base_frame)?
            .zip(&self.proofs)
        {
            write_message(
                stream,
                &Response::Frame {
                    sealed: sealed.clone(),
                    proof: proof.clone(),
                },
            )?;
        }
        let state = game.host.fingerprint(&game.world, &game.simulation)?;
        write_message(stream, &Response::Current { state, done })?;
        Ok(())
    }
}

pub struct Sync {
    pub local: LocalReplica,
    pub done: bool,
    pub base: u64,
    pub verified: Vec<Proof>,
    pub room_id: u64,
}

pub fn synchronize(
    stream: &mut TcpStream,
    opening: &Game,
    peer: PeerId,
    room: Option<u64>,
    confirmed: u64,
    sent: Option<&(u64, Vec<Input>)>,
) -> Result<Sync> {
    let Response::Checkpoint {
        point,
        through,
        verification,
    } = response(stream)?
    else {
        return Err(Reject::new("missing_checkpoint", vec![]).into());
    };
    let base = point.base_frame;
    let room_id = point.room_id;
    if room.is_some_and(|id| id != room_id)
        || base > through
        || through < confirmed
        || through - base > HISTORY as u64
    {
        return Err(Reject::new("invalid_recovery_range", vec![]).into());
    }
    // Drain the entire response before requesting another sync on divergence.
    let mut restored = point.restore(opening, peer, verification);
    let mut verified = Vec::new();
    for expected in (base..through).map(|n| n + 1) {
        let (sealed, proof) = receive_frame(stream, expected)?;
        restored = restored.and_then(|mut local| {
            if expected > confirmed {
                let batch = sent
                    .filter(|(frame, _)| *frame == expected)
                    .map_or(&[][..], |(_, batch)| batch.as_slice());
                local.verify_inputs(&sealed, &proof, batch)?;
            }
            local.apply(sealed, &proof)?;
            if expected > confirmed {
                verified.push(proof);
            }
            Ok(local)
        });
    }
    let Response::Current { state, done } = response(stream)? else {
        return Err(Reject::new("missing_current", vec![]).into());
    };
    let local = restored?;
    check_state(
        local.replica.generation(),
        through,
        peer,
        &state,
        &local.fingerprint()?,
    )?;
    Ok(Sync {
        local,
        done,
        base,
        verified,
        room_id,
    })
}
