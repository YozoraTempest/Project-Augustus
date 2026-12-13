// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Result,
    identity::{Identity, Reject, validate_peers},
    proof::{Divergence, DivergenceKind, Proof},
    recovery::HISTORY,
};
use augustus_core::{
    Command, EventSink, Simulation, World,
    lockstep::{
        Control, FrameError, Host, PeerId, Proposal, Replica, SealedFrame, SeatId, SeatRoster,
        StateFingerprint,
    },
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, net::TcpStream, num::NonZeroUsize, time::Duration};

pub const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Serialize, Deserialize)]
pub enum Input {
    Proposal(Proposal),
    Unseated(String),
}

impl Input {
    fn number(&self) -> (Option<SeatId>, Option<u64>) {
        match self {
            Self::Proposal(proposal) => (Some(proposal.seat), Some(proposal.sequence)),
            Self::Unseated(_) => (None, None),
        }
    }
}

pub fn inputs(
    seats: &SeatRoster,
    generation: u64,
    sequence: impl Fn(SeatId) -> Option<u64>,
    commands: impl IntoIterator<Item = Command>,
) -> Result<Vec<Input>> {
    let mut water = BTreeMap::new();
    commands
        .into_iter()
        .map(|command| {
            let actor = command.actor_country();
            let Some((&seat, _)) = seats.iter().find(|(_, seat)| seat.country == actor) else {
                return Ok(Input::Unseated(actor.to_owned()));
            };
            let sequence = water
                .entry(seat)
                .or_insert_with(|| sequence(seat).unwrap_or(0));
            *sequence = sequence.checked_add(1).ok_or(FrameError::CounterLimit)?;
            Ok(Input::Proposal(Proposal {
                generation,
                seat,
                sequence: *sequence,
                command,
            }))
        })
        .collect()
}

pub fn view(seats: &SeatRoster, peer: PeerId) -> Option<&str> {
    seats
        .values()
        .find(|seat| seat.peer == Some(peer))
        .map(|seat| seat.country.as_str())
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Rejection {
    pub input: usize,
    pub seat: Option<SeatId>,
    pub sequence: Option<u64>,
    pub code: String,
}

pub fn configure(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))
}

pub fn disconnected(error: &(dyn std::error::Error + 'static)) -> bool {
    error.downcast_ref::<io::Error>().is_some_and(|e| {
        matches!(
            e.kind(),
            io::ErrorKind::BrokenPipe
                | io::ErrorKind::UnexpectedEof
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::TimedOut
                | io::ErrorKind::WouldBlock
        )
    })
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Verification {
    pub checkpoint_every: NonZeroUsize,
    pub verify_every_frame: bool,
}

impl Verification {
    pub fn checkpoint(self, frame: u64) -> bool {
        frame.is_multiple_of(self.checkpoint_every.get() as u64)
    }

    fn required(
        self,
        number: u64,
        pause: bool,
        done: bool,
        days: u32,
        simulation: &Simulation,
    ) -> bool {
        self.verify_every_frame
            || self.checkpoint(number)
            || number.is_multiple_of(30)
            || done
            || pause
            || (days != 0 && simulation.clock().date().day() == 1)
    }
}

fn check_assignments(seats: &SeatRoster, controls: &[Control]) -> Result<()> {
    if controls.iter().any(|c| matches!(c, Control::Assign { .. })) {
        let mut next = seats.clone();
        for &control in controls {
            if let Control::Assign { seat, peer } = control {
                next.get_mut(&seat)
                    .ok_or(FrameError::UnknownSeat(seat))?
                    .peer = peer;
                validate_peers(&next)?;
            }
        }
    }
    Ok(())
}

pub struct Game {
    pub world: World,
    pub simulation: Simulation,
    pub host: Host,
    pub identity: Identity,
}

impl Game {
    pub fn new(
        mut world: World,
        simulation: Simulation,
        generation: u64,
        seats: SeatRoster,
        ai: bool,
    ) -> Result<Self> {
        let host = Host::new(&mut world, generation, seats, ai, HISTORY)?;
        let identity = Identity::new(&world, &simulation, &host, ai)?;
        Ok(Self {
            world,
            simulation,
            host,
            identity,
        })
    }

    pub fn submit_local(&mut self, peer: PeerId, commands: Vec<Command>) -> Result<()> {
        for input in inputs(
            self.host.seats(),
            self.host.generation(),
            |seat| self.host.sequence(seat),
            commands,
        )? {
            match input {
                Input::Proposal(p) => {
                    self.host.submit(peer, p)?;
                }
                Input::Unseated(actor) => return Err(Reject::new("unseated", vec![actor]).into()),
            }
        }
        Ok(())
    }

    pub fn submit(&mut self, peer: PeerId, batch: Vec<Input>) -> Vec<Rejection> {
        let mut rejected = Vec::new();
        for (input, command) in batch.into_iter().enumerate() {
            let (seat, sequence) = command.number();
            let code = match command {
                Input::Unseated(_) => "unseated",
                Input::Proposal(p) => match self.host.submit(peer, p) {
                    Ok(_) => continue,
                    Err(FrameError::Peer(_)) => "wrong_peer",
                    Err(FrameError::UnknownSeat(_)) => "unknown_seat",
                    Err(FrameError::Actor(_)) => "wrong_actor",
                    Err(FrameError::Generation { .. }) => "wrong_generation",
                    Err(FrameError::DuplicateInput { .. }) => "duplicate_input",
                    Err(FrameError::InputGap { .. }) => "input_gap",
                    Err(FrameError::CounterLimit) => "counter_limit",
                    Err(_) => "invalid_proposal",
                },
            };
            rejected.push(Rejection {
                input,
                seat,
                sequence,
                code: code.into(),
            });
        }
        rejected
    }

    pub fn seal(
        &mut self,
        controls: Vec<Control>,
        advance: bool,
        rejected: Vec<Rejection>,
        done: bool,
        verification: Verification,
    ) -> Result<(SealedFrame, Proof)> {
        check_assignments(self.host.seats(), &controls)?;
        let mut events = EventSink::for_commit();
        let (frame, outcome) = self.host.seal(
            &mut self.world,
            &mut self.simulation,
            controls,
            advance,
            &mut events,
        )?;
        let state = verification
            .required(
                frame.number,
                frame.controls.contains(&Control::Pause(true)),
                done,
                outcome.days,
                &self.simulation,
            )
            .then(|| self.host.fingerprint(&self.world, &self.simulation))
            .transpose()?;
        let proof = Proof::from_execution(
            &outcome,
            &events,
            self.simulation.clock().date(),
            state,
            rejected,
            done,
        )?;
        Ok((frame, proof))
    }
}

pub struct LocalReplica {
    pub world: World,
    pub simulation: Simulation,
    pub replica: Replica,
    pub peer: PeerId,
    pub verification: Verification,
}

impl LocalReplica {
    pub fn fingerprint(&self) -> Result<StateFingerprint> {
        Ok(self.replica.fingerprint(&self.world, &self.simulation)?)
    }

    pub fn verify_inputs(&self, sealed: &SealedFrame, proof: &Proof, sent: &[Input]) -> Result<()> {
        let mut accepted = sealed
            .commands
            .iter()
            .filter(|p| Some(p.seat) == self.replica.seat_for_peer(self.peer));
        let mut rejected = proof.rejected.iter().peekable();
        let accounted = sent.iter().enumerate().all(|(index, input)| {
            if let Some(rejection) = rejected.next_if(|rejection| rejection.input == index) {
                return input.number() == (rejection.seat, rejection.sequence);
            }
            matches!(input, Input::Proposal(proposal) if accepted.next() == Some(proposal))
        });
        if !accounted || accepted.next().is_some() || rejected.next().is_some() {
            return Err(Divergence {
                generation: self.replica.generation(),
                peer: self.peer,
                frame: proof.frame,
                kind: DivergenceKind::Receipts,
                domains: vec![],
            }
            .into());
        }
        Ok(())
    }

    pub fn apply(&mut self, sealed: SealedFrame, proof: &Proof) -> Result<()> {
        check_assignments(self.replica.seats(), &sealed.controls)?;
        let number = sealed.number;
        let pause = sealed.controls.contains(&Control::Pause(true));
        self.replica.insert(sealed)?;
        let mut events = EventSink::for_commit();
        let outcome = self
            .replica
            .apply_next(&mut self.world, &mut self.simulation, &mut events)?
            .ok_or(FrameError::FrameGap {
                expected: self.replica.last_frame().saturating_add(1),
                actual: number,
            })?;
        let state = (proof.state.is_some()
            || self.verification.required(
                number,
                pause,
                proof.done,
                outcome.days,
                &self.simulation,
            ))
        .then(|| self.fingerprint())
        .transpose()?;
        let actual = Proof::from_execution(
            &outcome,
            &events,
            self.simulation.clock().date(),
            state,
            Vec::new(),
            proof.done,
        )?;
        proof.check(&actual, self.replica.generation(), self.peer)?;
        self.world
            .track_player_visibility(view(self.replica.seats(), self.peer));
        Ok(())
    }
}
