// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    Result,
    identity::{Identity, validate_peers},
    lobby::Source,
    proof::{Proof, check_state},
    recovery::{HISTORY, RecoveryPoint},
    transport::{Game, Input, Link, LocalReplica, Verification, inputs},
    wire::{Context, Launch, Message},
};
use augustus_core::{
    Command, Simulation, World,
    lockstep::{PeerId, SealedFrame, StateFingerprint, content_fingerprint},
};
use std::collections::VecDeque;
pub(crate) struct Opening {
    pub world: World,
    pub identity: Identity,
    pub generation: u64,
}
pub struct Session {
    pub peer: PeerId,
    pub execution: Option<crate::transport::Execution>,
    pub context: Context,
    pub confirmed: u64,
    pub verified: u64,
    opening: Opening,
    verification: Verification,
    local: Option<LocalReplica>,
    loading: Option<(LocalReplica, u64)>,
    queue: VecDeque<Command>,
    sent: Vec<Input>,
    rejected: Vec<crate::transport::Rejection>,
    recovering: bool,
    planned: bool,
    pub recovered_receipts: Vec<serde_json::Value>,
    pub unresolved: usize,
}
impl Session {
    pub fn launch(
        peer: PeerId,
        context: Context,
        launch: Launch,
        mut world: World,
        simulation: Simulation,
        source: Source,
    ) -> Result<Self> {
        let identity = launch.identity;
        validate_peers(&identity.seats)?;
        if launch.base != 0 || launch.base_state != identity.opening || context.generation == 0 {
            return Err("invalid_opening".into());
        }
        match source {
            Source::History => {
                let game = Game::new(
                    world,
                    simulation,
                    context.generation,
                    identity.seats.clone(),
                    identity.ai,
                )?;
                identity.check(&game.identity)?;
                world = game.world;
            }
            Source::CleanSaveV7 => {
                let mut expected = identity.clone();
                expected.content = content_fingerprint(&world)?;
                expected.protocol = augustus_core::lockstep::PROTOCOL_VERSION;
                expected.rng = augustus_core::lockstep::RANDOM_VERSION;
                expected.rules = augustus_core::lockstep::RULES_VERSION;
                expected.transport = crate::wire::TCP_PROTOCOL_VERSION;
                expected.schema = augustus_core::SAVE_SCHEMA_VERSION;
                identity.check(&expected)?;
            }
        }
        Ok(Self {
            peer,
            context,
            execution: None,
            confirmed: 0,
            verified: 0,
            opening: Opening {
                world,
                identity,
                generation: context.generation,
            },
            verification: launch.verification,
            local: None,
            loading: None,
            queue: VecDeque::new(),
            sent: vec![],
            rejected: vec![],
            recovering: true,
            planned: false,
            recovered_receipts: vec![],
            unresolved: 0,
        })
    }
    /// Copy the committed view and consume only presentation changes.
    pub fn published_world(&mut self) -> Option<World> {
        if self.recovering {
            return None;
        }
        let world = &mut self.local.as_mut()?.world;
        let view = world.clone();
        world.take_change_log();
        world.take_control_changed();
        Some(view)
    }
    pub fn local(&self) -> Option<&LocalReplica> {
        self.local.as_ref().filter(|_| !self.recovering)
    }
    pub fn checkpoint(&mut self, base: u64, through: u64, json: &str) -> Result<()> {
        if through < self.confirmed || base > through || through - base > HISTORY as u64 {
            return Err("invalid_range".into());
        }
        let point: RecoveryPoint = serde_json::from_str(json)?;
        if point.room_id != self.context.room_id || point.base_frame != base {
            return Err("invalid_checkpoint".into());
        }
        self.recovering = true;
        self.loading = Some((
            point.restore(&self.opening, self.peer, self.verification)?,
            through,
        ));
        self.queue.clear();
        self.planned = false;
        self.unresolved = self.sent.len();
        self.recovered_receipts.clear();
        self.rejected.clear();
        Ok(())
    }
    pub fn tail(&mut self, through: u64) -> Result<()> {
        if self.recovering || through <= self.confirmed || through - self.confirmed > 32 {
            return Err("invalid_tail".into());
        }
        self.loading = Some((self.local.take().ok_or("inactive")?, through));
        self.recovering = true;
        Ok(())
    }
    pub fn current(&mut self, through: u64, state: &StateFingerprint) -> Result<()> {
        let (mut local, t) = self.loading.take().ok_or("missing_checkpoint")?;
        if t != through || local.replica.last_frame() != t {
            return Err("incomplete_replay".into());
        }
        check_state(
            self.context.generation,
            t,
            self.peer,
            state,
            &local.fingerprint()?,
        )?;
        local.publish();
        self.local = Some(local);
        self.sent.clear();
        self.confirmed = t;
        self.verified = t;
        self.recovering = false;
        Ok(())
    }
    pub fn rejected(&mut self, items: Vec<crate::transport::Rejection>) {
        self.rejected = items;
    }
    pub fn batch(&mut self, link: &Link, turn: u64, commands: Vec<Command>) -> Result<()> {
        let local = self.local().ok_or("inactive")?;
        if !self.sent.is_empty() {
            return Err("in_flight".into());
        }
        self.sent = inputs(
            local.replica.seats(),
            self.context.generation,
            |s| local.replica.sequence(s),
            commands,
        )?;
        self.planned = true;
        link.send(
            self.context,
            Message::Batch {
                turn,
                inputs: self.sent.clone(),
            },
        )?;
        Ok(())
    }
    pub fn propose(&mut self, link: &Link, command: Command) -> Result<()> {
        if self
            .local()
            .and_then(|l| l.replica.seat_for_peer(self.peer))
            .is_none()
        {
            return Err("unseated".into());
        }
        self.queue.push_back(command);
        self.dispatch(link)
    }
    fn dispatch(&mut self, link: &Link) -> Result<()> {
        if self.sent.is_empty()
            && let Some(command) = self.queue.pop_front()
        {
            let local = self.local().ok_or("inactive")?;
            self.sent = inputs(
                local.replica.seats(),
                self.context.generation,
                |s| local.replica.sequence(s),
                [command],
            )?;
            link.send(self.context, Message::Proposal(self.sent[0].clone()))?;
        }
        Ok(())
    }
    pub fn recover(&mut self, link: &Link, confirmed: u64) -> Result<()> {
        link.send(self.context, Message::Recover { confirmed })?;
        self.recovering = true;
        Ok(())
    }
    pub fn frame(
        &mut self,
        link: &Link,
        sealed: SealedFrame,
        mut proof: Proof,
        observe: impl FnOnce(&mut Proof),
    ) -> Result<Option<Proof>> {
        let generation = self.context.generation;
        if let Some((local, t)) = &mut self.loading {
            if sealed.number > *t || sealed.number != local.replica.last_frame() + 1 {
                return Err("invalid_replay".into());
            }
            let receipts = sealed
                .commands
                .iter()
                .zip(&proof.receipts)
                .filter(|(p, _)| {
                    Some(p.seat) == local.replica.seat_for_peer(self.peer)
                        && self
                            .sent
                            .iter()
                            .any(|i| matches!(i,Input::Proposal(sent) if sent==*p))
                })
                .map(|(_, r)| r.clone())
                .collect::<Vec<_>>();
            let mut actual = local.execute(sealed, &proof)?;
            observe(&mut actual);
            proof.check(&actual, generation, self.peer)?;
            self.unresolved = self.unresolved.saturating_sub(receipts.len());
            self.recovered_receipts.extend(receipts);
            return Ok(None);
        }
        if self.recovering || sealed.number <= self.confirmed {
            return Ok(None);
        }
        if sealed.number != self.confirmed + 1 {
            self.recover(link, self.confirmed)?;
            return Ok(None);
        }
        let local = self.local.as_mut().ok_or("no_replica")?;
        let mine = sealed
            .commands
            .iter()
            .any(|p| Some(p.seat) == local.replica.seat_for_peer(self.peer));
        if self.planned || mine || !self.rejected.is_empty() {
            self.planned = false;
            proof.rejected = std::mem::take(&mut self.rejected);
            local.verify_inputs(&sealed, &proof, &self.sent)?;
            self.sent.clear();
        }
        let (mut actual, execution) = local.execute_with_result(sealed, &proof)?;
        observe(&mut actual);
        if let Err(error) = proof.check(&actual, generation, self.peer) {
            self.recovering = true;
            link.send(
                self.context,
                Message::OosReport {
                    frame: actual.frame,
                    actual,
                },
            )?;
            return Err(error.into());
        }
        local.publish();
        self.execution = Some(execution);
        self.confirmed = proof.frame;
        if proof.state.is_some() {
            self.verified = self.confirmed
        }
        link.send(
            self.context,
            Message::Ack {
                through: self.confirmed,
                last_verified: self.verified,
            },
        )?;
        self.dispatch(link)?;
        Ok(Some(proof))
    }
}
