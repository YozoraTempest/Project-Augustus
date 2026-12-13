// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Result,
    identity::{Identity, Reject, validate_peers},
    proof::{Proof, check_state},
    transport::{Game, LocalReplica, Verification, view},
};
use augustus_core::lockstep::{Checkpoint, PeerId, SeatRoster, StateFingerprint};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Arc};

pub const HISTORY: usize = 256;

#[derive(Clone, Serialize, Deserialize)]
pub struct RecoveryPoint {
    identity: Identity,
    pub(crate) room_id: u64,
    generation: u64,
    pub(crate) base_frame: u64,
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

    pub(crate) fn restore(
        self,
        opening: &crate::replica::Opening,
        peer: PeerId,
        verification: Verification,
    ) -> Result<LocalReplica> {
        opening.identity.check(&self.identity)?;
        if self.generation != opening.generation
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
    encoded: Option<Arc<str>>,
    proofs: VecDeque<(Proof, usize)>,
    bytes: usize,
    pub verification: Verification,
}
impl Journal {
    pub fn new(game: &Game, room: u64, verification: Verification) -> Result<Self> {
        Ok(Self {
            base: RecoveryPoint::capture(game, room, game.identity.opening.clone())?,
            encoded: None,
            proofs: VecDeque::new(),
            bytes: 0,
            verification,
        })
    }
    fn rotate(&mut self, game: &Game, state: StateFingerprint) -> Result<()> {
        self.base = RecoveryPoint::capture(game, self.base.room_id, state)?;
        self.encoded = None;
        Ok(())
    }
    pub fn append(&mut self, game: &Game, proof: &Proof) -> Result<()> {
        let size = serde_json::to_vec(proof)?.len();
        self.bytes += size;
        if self.verification.checkpoint(proof.frame)
            || proof.frame.is_multiple_of(30)
            || self.bytes > 64 << 20
        {
            self.rotate(
                game,
                match &proof.state {
                    Some(s) => s.clone(),
                    None => game.host.fingerprint(&game.world, &game.simulation)?,
                },
            )?;
        }
        self.proofs.push_back((proof.clone(), size));
        while self.proofs.len() > HISTORY || self.bytes > 64 << 20 {
            self.bytes -= self.proofs.pop_front().unwrap().1;
        }
        Ok(())
    }
    pub fn proof(&self, n: u64) -> Option<&Proof> {
        self.proofs.iter().find(|(p, _)| p.frame == n).map(|v| &v.0)
    }
    pub fn send(
        &mut self,
        game: &Game,
        link: &crate::transport::Link,
        context: crate::wire::Context,
        confirmed: u64,
        full: bool,
    ) -> Result<u64> {
        use crate::wire::Message;
        let through = game.host.last_frame();
        let state = if through == self.base.base_frame {
            self.base.base_state.clone()
        } else {
            game.host.fingerprint(&game.world, &game.simulation)?
        };
        if full
            || through.saturating_sub(confirmed) > HISTORY as u64
            || game.host.frames_after(self.base.base_frame).is_err()
            || (self.base.base_frame..through).any(|n| self.proof(n + 1).is_none())
        {
            self.rotate(game, state.clone())?;
        }
        if self.encoded.is_none() {
            self.encoded = Some(serde_json::to_string(&self.base)?.into())
        }
        link.checkpoint(
            context,
            self.encoded.clone().unwrap(),
            self.base.base_frame,
            through,
        )?;
        for sealed in game.host.frames_after(self.base.base_frame)? {
            link.send(
                context,
                Message::Frame {
                    sealed: sealed.clone(),
                    proof: self.proof(sealed.number).ok_or("missing_proof")?.clone(),
                },
            )?;
        }
        link.send(
            context,
            Message::Current {
                through,
                state,
                done: self.proof(through).is_some_and(|p| p.done),
            },
        )?;
        Ok(self.base.base_frame)
    }
}
