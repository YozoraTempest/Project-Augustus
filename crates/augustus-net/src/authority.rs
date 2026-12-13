// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    Result,
    identity::Reject,
    lobby::HOST,
    proof::Proof,
    recovery::Journal,
    transport::{Game, Input, MAX_INCOMING, Rejection, Verification, inputs},
};
use augustus_core::{
    Command,
    lockstep::{Control, FrameError, PeerId, SealedFrame, SeatId},
};
use std::collections::{BTreeMap, VecDeque};
pub struct Authority {
    pub game: Game,
    pub execution: Option<crate::transport::Execution>,
    pub journal: Journal,
    pub(crate) batches: BTreeMap<PeerId, Vec<Input>>,
    pub(crate) controls: Vec<Control>,
    pub(crate) transfers: VecDeque<(SeatId, Option<PeerId>)>,
}
pub struct Commit {
    pub frame: SealedFrame,
    pub proof: Proof,
    pub rejected: BTreeMap<PeerId, Vec<Rejection>>,
}
impl Authority {
    pub fn new(game: Game, room: u64, verification: Verification) -> Result<Self> {
        let journal = Journal::new(&game, room, verification)?;
        Ok(Self {
            game,
            journal,
            execution: None,
            batches: BTreeMap::new(),
            controls: vec![],
            transfers: VecDeque::new(),
        })
    }

    /// Number local commands after earlier proposals for this seat in the same tick.
    pub fn local(&mut self, commands: Vec<Command>) -> Result<()> {
        let host = &self.game.host;
        let seat = host.seat_for_peer(HOST).ok_or("unseated")?;
        let queued = self
            .batches
            .get(&HOST)
            .into_iter()
            .flatten()
            .filter(|input| matches!(input, Input::Proposal(p) if p.seat == seat))
            .count();
        let water = host
            .sequence(seat)
            .ok_or("unseated")?
            .checked_add(u64::try_from(queued)?)
            .ok_or(FrameError::CounterLimit)?;
        let batch = inputs(
            host.seats(),
            host.generation(),
            |s| {
                if s == seat {
                    Some(water)
                } else {
                    host.sequence(s)
                }
            },
            commands,
        )?;
        self.propose(HOST, batch)
    }

    pub(crate) fn propose(&mut self, peer: PeerId, batch: Vec<Input>) -> Result<()> {
        if self.game.host.seat_for_peer(peer).is_none() {
            return Err("unseated".into());
        }
        if batch.is_empty() {
            return Ok(());
        }
        // Bound accumulation across polls while sealing is blocked.
        let queued = self.batches.get(&peer).map_or(0, Vec::len);
        if batch.len() > MAX_INCOMING.saturating_sub(queued) {
            return Err("proposal_queue_full".into());
        }
        self.batches.entry(peer).or_default().extend(batch);
        Ok(())
    }

    pub(crate) fn plan_local(&mut self, commands: Vec<Command>) -> Result<()> {
        let host = &self.game.host;
        self.batch(
            HOST,
            inputs(
                host.seats(),
                host.generation(),
                |s| host.sequence(s),
                commands,
            )?,
        )
    }
    pub fn batch(&mut self, peer: PeerId, batch: Vec<Input>) -> Result<()> {
        if self.game.host.seat_for_peer(peer).is_none() || self.batches.contains_key(&peer) {
            return Err("invalid_batch".into());
        }
        self.batches.insert(peer, batch);
        Ok(())
    }
    pub fn host_only(&self, peer: PeerId) -> Result<()> {
        if peer != HOST {
            return Err(Reject::new("host_only", vec![]).into());
        }
        Ok(())
    }
    pub fn control(&mut self, peer: PeerId, c: Control) -> Result<()> {
        if self.game.host.seat_for_peer(peer).is_none() {
            return Err("observer_control".into());
        }
        match c {
            Control::Pause(true) => {}
            Control::Pause(false) | Control::Speed(1..=5) => self.host_only(peer)?,
            _ => return Err("invalid_control".into()),
        }
        if let Control::Pause(value) = c {
            self.controls.retain(|v| !matches!(v, Control::Pause(_)));
            if self.game.simulation.clock().is_paused() == value {
                return Ok(());
            }
        }
        self.controls.push(c);
        Ok(())
    }
    pub(crate) fn transfer(
        &mut self,
        peer: PeerId,
        seat: SeatId,
        to: Option<PeerId>,
    ) -> Result<()> {
        self.host_only(peer)?;

        if self
            .game
            .identity
            .seats
            .get(&seat)
            .is_none_or(|s| to.is_some() && s.peer != to)
        {
            return Err("invalid_transfer".into());
        }
        self.transfers.push_back((seat, to));
        Ok(())
    }
    pub(crate) fn commit(&mut self, advance: bool, done: bool, assign: bool) -> Result<Commit> {
        let mut rejected = BTreeMap::new();
        let controls = if assign {
            let (seat, peer) = self.transfers.pop_front().ok_or("missing_transfer")?;
            vec![Control::Assign { seat, peer }]
        } else {
            let mut batches = std::mem::take(&mut self.batches)
                .into_iter()
                .collect::<Vec<_>>();
            batches.sort_by_key(|(peer, _)| self.game.host.seat_for_peer(*peer));
            for (peer, batch) in batches {
                let failures = self.game.submit(peer, batch);
                if !failures.is_empty() {
                    rejected.insert(peer, failures);
                }
            }
            std::mem::take(&mut self.controls)
        };
        let (frame, proof, execution) =
            self.game
                .seal(controls, advance, vec![], done, self.journal.verification)?;
        self.execution = Some(execution);
        self.journal.append(&self.game, &proof)?;
        Ok(Commit {
            frame,
            proof,
            rejected,
        })
    }
}
