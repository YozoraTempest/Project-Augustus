// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    Result,
    authority::Authority,
    identity::Reject,
    lobby::{Action, HOST, Lobby, Role, Status},
    pacing::Pacing,
    proof::Proof,
    transport::{Game, Incoming, Link, Verification},
    wire::{Context, Launch, Message, Mode, Packet, TCP_PROTOCOL_VERSION, Token},
};
use augustus_core::{
    Command, Simulation, World,
    lockstep::{Control, PeerId},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    net::TcpListener,
    time::{Duration, Instant},
};
const LOADING: Duration = Duration::from_secs(60);
struct Client {
    link: Link,
    context: Context,
    ack: u64,
    sent: u64,
    verified: u64,
    progress: Instant,
    sync: Option<u64>,
    turn: Option<u64>,
    behind: bool,
    unlock_after: Option<u64>,
    attempts: u8,
    closed: bool,
}
impl Client {
    fn send(&mut self, kind: Message) {
        if self.link.send(self.context, kind).is_err() {
            self.closed = true;
        }
    }
}
pub enum Decision {
    Wait,
    Ai,
    Continue,
    Kick,
    Return,
}
pub struct Room {
    pub id: u64,
    pub wake: crate::transport::Wake,
    pub lobby: Lobby,
    pub mode: Mode,
    pub authority: Option<Authority>,
    pub started: bool,
    pub done: bool,
    pub waiting: BTreeSet<PeerId>,
    pub events: VecDeque<String>,
    password: Option<String>,
    tokens: BTreeMap<PeerId, Token>,
    clients: BTreeMap<PeerId, Client>,
    pending: VecDeque<(Instant, Link)>,
    epoch: u64,
    generation: u64,
    launching: Option<Instant>,
    force_pause: bool,
    frozen: BTreeSet<PeerId>,
    diverged: BTreeSet<PeerId>,
    pacing: Pacing,
    cursor: usize,
    #[cfg(debug_assertions)]
    injection: Option<(u64, String)>,
    #[cfg(debug_assertions)]
    injected: Option<(PeerId, Proof)>,
}
fn nonce() -> Result<u64> {
    Ok(getrandom::u64().map_err(|e| e.to_string())?)
}
impl Room {
    pub fn new(lobby: Lobby, mode: Mode, password: Option<String>) -> Result<Self> {
        Ok(Self {
            id: nonce()?,
            wake: std::sync::Arc::new(|| {}),
            lobby,
            mode,
            password,
            authority: None,
            started: false,
            done: false,
            waiting: BTreeSet::new(),
            events: VecDeque::new(),
            tokens: BTreeMap::new(),
            clients: BTreeMap::new(),
            pending: VecDeque::new(),
            epoch: 0,
            generation: 0,
            launching: None,
            force_pause: false,
            frozen: BTreeSet::new(),
            diverged: BTreeSet::new(),
            pacing: Pacing::default(),
            cursor: 0,
            #[cfg(debug_assertions)]
            injection: None,
            #[cfg(debug_assertions)]
            injected: None,
        })
    }
    #[cfg(debug_assertions)]
    pub fn inject_proof(&mut self, frame: u64, domain: String) {
        self.injection = Some((frame, domain));
    }

    pub fn checkpoint_progress(&self) -> (usize, usize) {
        self.clients
            .values()
            .map(|c| c.link.checkpoint_progress())
            .fold((0, 0), |(n, total), (a, b)| (n + a, total + b))
    }
    pub fn frame(&self) -> u64 {
        self.authority
            .as_ref()
            .map_or(0, |a| a.game.host.last_frame())
    }
    pub fn finished(&self) -> bool {
        self.done
            && self.waiting.is_empty()
            && self
                .clients
                .values()
                .all(|c| c.sync.is_none() && c.ack == self.frame())
    }
    pub fn finish(self) {
        for (_, mut c) in self.clients {
            c.send(Message::Done);
            c.link.finish();
        }
    }
    fn states(&mut self) {
        for c in self.clients.values_mut() {
            c.send(Message::LobbyState(self.lobby.state.clone()))
        }
    }
    fn authenticate(&mut self, packet: Packet) -> Result<PeerId> {
        let s = packet.context;
        match packet.kind {
            Message::Reject(_) => Err("upgrade_to_v3".into()),
            Message::Hello(h) if self.authority.is_none() && s.generation == 0 => {
                if h.versions != Default::default() {
                    return Err("upgrade_to_v3".into());
                }
                if !h.capabilities.contains(&self.mode) {
                    return Err("unsupported_capability".into());
                }
                if self.password != h.password {
                    return Err("invalid_password".into());
                }
                Ok(self.lobby.join(h.nickname, h.role)?)
            }
            Message::Resume {
                transport,
                peer,
                token,
                confirmed,
                content,
            } if self.started
                && transport == TCP_PROTOCOL_VERSION
                && s.room_id == self.id
                && s.generation == self.generation
                && self.tokens.get(&peer) == Some(&token)
                && !self.clients.contains_key(&peer)
                && confirmed <= self.frame()
                && content == self.lobby.state.scenario.content =>
            {
                Ok(peer)
            }
            _ => Err("invalid_session".into()),
        }
    }
    fn accept(&mut self, listener: &TcpListener) -> Result<()> {
        for _ in 0..8 {
            if self.pending.len() >= 32 {
                break;
            }
            match listener.accept() {
                Ok((s, _)) => self.pending.push_back((
                    Instant::now(),
                    Link::with_wake(s, true, || {}, self.wake.clone())?,
                )),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e.into()),
            }
        }
        for _ in 0..self.pending.len() {
            let (time, link) = self.pending.pop_front().unwrap();
            let packet = match link.poll() {
                Ok(Some(Incoming::Packet(p))) => p,
                Ok(None) if time.elapsed() < Duration::from_secs(10) => {
                    self.pending.push_back((time, link));
                    continue;
                }
                _ => continue,
            };
            let ack = match packet.kind {
                Message::Resume { confirmed, .. } => confirmed,
                _ => 0,
            };
            let peer = match self.authenticate(*packet) {
                Ok(id) => id,
                Err(e) => {
                    let _ = link.send(
                        Context {
                            room_id: 0,
                            connection: 0,
                            generation: 0,
                        },
                        Message::Reject(Reject::new(&e.to_string(), vec![])),
                    );
                    link.finish();
                    continue;
                }
            };
            let mut token = [0; 32];
            getrandom::fill(&mut token).map_err(|e| e.to_string())?;
            self.tokens.insert(peer, token);
            self.epoch += 1;
            let context = Context {
                room_id: self.id,
                connection: self.epoch,
                generation: if self.started { self.generation } else { 0 },
            };
            let mut c = Client {
                link,
                context,
                ack,
                sent: ack,
                verified: 0,
                progress: Instant::now(),
                sync: None,
                turn: None,
                behind: false,
                unlock_after: None,
                attempts: 0,
                closed: false,
            };
            if self.started {
                c.send(Message::Resumed(token));
            } else {
                c.send(Message::Welcome {
                    peer,
                    resume_token: token,
                    mode: self.mode,
                    state: self.lobby.state.clone(),
                });
            }
            self.clients.insert(peer, c);
            self.events
                .push_back(format!("peer={peer} connection={} ack={ack}", self.epoch));
            if self.started {
                self.sync(peer, ack, false)?;
            }
            self.states();
        }
        Ok(())
    }
    fn sync(&mut self, id: PeerId, confirmed: u64, full: bool) -> Result<()> {
        let through = self.frame();
        let c = self.clients.get_mut(&id).ok_or("missing_peer")?;
        let a = self.authority.as_mut().ok_or("not_launched")?;
        let base = match a.journal.send(&a.game, &c.link, c.context, confirmed, full) {
            Ok(base) => base,
            Err(e) if e.is::<std::io::Error>() => {
                c.closed = true;
                self.events
                    .push_back(format!("peer={id} recovery_failed {e}"));
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        c.sent = through;
        c.sync = Some(through);
        c.behind = false;
        c.progress = Instant::now();
        c.turn = None;
        self.lobby.state.members.get_mut(&id).unwrap().status = Status::Syncing;
        self.events.push_back(format!(
            "peer={id} recover confirmed={confirmed} base={base} through={through}"
        ));
        Ok(())
    }
    pub fn launch(
        &mut self,
        world: World,
        simulation: Simulation,
        verification: Verification,
    ) -> Result<()> {
        if self.authority.is_some() {
            return Err("already_launched".into());
        }
        let roster = self.lobby.roster()?;
        if self.generation == 0
            && self.lobby.state.scenario.source == crate::lobby::Source::CleanSaveV7
        {
            // Reopening a save never reuses its old room's proposal namespace.
            self.generation = self.id >> 1;
        }
        self.generation = self.generation.checked_add(1).ok_or("generation_limit")?;
        let game = Game::new(
            world,
            simulation,
            self.generation,
            roster,
            self.lobby.state.scenario.ai,
        )?;
        if game.simulation.clock().date() != self.lobby.state.scenario.date
            || game.identity.content != self.lobby.state.scenario.content
            || !game.simulation.clock().is_paused()
        {
            return Err("scenario_mismatch".into());
        }
        for c in self.clients.values_mut() {
            c.context.generation = self.generation;
            c.send(Message::Launch(Box::new(Launch {
                rev: self.lobby.state.rev,
                identity: game.identity.clone(),
                verification,
                base: 0,
                base_state: game.identity.opening.clone(),
            })));
        }
        self.authority = Some(Authority::new(game, self.id, verification)?);
        self.launching = Some(Instant::now());
        for id in self.clients.keys().copied().collect::<Vec<_>>() {
            self.sync(id, 0, false)?;
        }
        Ok(())
    }
    fn abort(&mut self, failed: Vec<PeerId>) {
        self.launching = None;
        self.authority = None;
        for c in self.clients.values_mut() {
            c.send(Message::AbortLaunch(failed.clone()));
            c.context.generation = 0;
            c.sync = None;
            c.progress = Instant::now();
        }
        for m in self.lobby.state.members.values_mut() {
            m.status = Status::Connected;
            m.ready = false
        }
        self.lobby.state.rev += 1;
        self.events
            .push_back(format!("abort_launch failed={failed:?}"));
        self.states()
    }
    fn lost(&mut self, id: PeerId) {
        let Some(c) = self.clients.remove(&id) else {
            return;
        };
        self.events.push_back(format!(
            "lost peer={id} frame={} ack={} lag={} idle_ms={}",
            self.frame(),
            c.ack,
            self.frame() - c.ack,
            c.progress.elapsed().as_millis()
        ));
        if self.launching.is_some() {
            self.abort(vec![id]);
        }
        if !self.started {
            self.lobby.leave(id);
            self.tokens.remove(&id);
        } else {
            let m = self.lobby.state.members.get_mut(&id).unwrap();
            m.status = Status::Lost;
            self.frozen.remove(&id);
            if m.role == Role::Human && !self.done {
                self.waiting.insert(id);
                self.force_pause = self.mode == Mode::Realtime;
            }
        }
        self.states();
    }
    pub fn decide(&mut self, actor: PeerId, id: PeerId, decision: Decision) -> Result<()> {
        let a = self.authority.as_mut().ok_or("not_started")?;
        a.host_only(actor)?;
        if id == HOST {
            return Err("cannot_kick_host".into());
        }
        let member = self
            .lobby
            .state
            .members
            .get_mut(&id)
            .ok_or("unknown_peer")?;
        if !self.waiting.contains(&id) && !matches!(decision, Decision::Kick | Decision::Return) {
            return Err("not_lost".into());
        }
        match decision {
            Decision::Wait => return Ok(()),
            Decision::Continue => member.status = Status::Locked,
            Decision::Ai => {
                if !a.game.identity.ai {
                    return Err("ai_disabled".into());
                }
                a.transfer(actor, member.seat.ok_or("no_seat")?, None)?;
                member.status = Status::Ai;
            }
            Decision::Return => {
                if !self.clients.get(&id).is_some_and(|c| c.sync.is_none()) {
                    return Err("not_synced".into());
                }
                let seat = member.seat.ok_or("no_seat")?;
                if a.game.host.seat_for_peer(id).is_none() {
                    a.transfer(actor, seat, Some(id))?;
                    member.status = Status::Locked;
                } else {
                    member.status = Status::Connected;
                }
            }
            Decision::Kick => {
                if let Some(seat) = member.seat {
                    a.transfer(actor, seat, None)?;
                }
                self.clients.remove(&id);
                self.tokens.remove(&id);
                self.lobby.leave(id);
                self.frozen.remove(&id);
            }
        }
        self.waiting.remove(&id);
        self.states();
        Ok(())
    }
    pub fn control(&mut self, id: PeerId, control: Control) -> Result<()> {
        if !self.started
            || self
                .lobby
                .state
                .members
                .get(&id)
                .is_none_or(|m| m.status != Status::Connected)
            || control == Control::Pause(false)
                && (!self.waiting.is_empty() || !self.frozen.is_empty())
        {
            return Err("control_denied".into());
        }
        self.authority.as_mut().unwrap().control(id, control)
    }
    pub fn action(&mut self, id: PeerId, rev: u64, action: Action) -> Result<()> {
        if self.launching.is_some() {
            return Err("launch_locked".into());
        }
        let kick = if let Action::Kick(target) = action {
            Some(target)
        } else {
            None
        };
        match self.lobby.apply(
            id,
            rev,
            action,
            if self.started { self.generation } else { 0 },
        ) {
            Ok(Some(line)) => {
                for c in self.clients.values_mut() {
                    c.send(Message::ChatLine(line.clone()))
                }
            }
            Ok(None) => {
                if let Some(target) = kick {
                    self.clients.remove(&target);
                    self.tokens.remove(&target);
                }
                self.states()
            }
            Err(e) if e.code == "stale_revision" && id != HOST => self
                .clients
                .get_mut(&id)
                .unwrap()
                .send(Message::LobbyState(self.lobby.state.clone())),
            Err(e) => return Err(e.into()),
        }
        Ok(())
    }
    fn handle(&mut self, id: PeerId, p: Packet) -> Result<()> {
        let last = self.frame();
        let c = self.clients.get_mut(&id).unwrap();
        if p.context != c.context {
            return Err("stale_context".into());
        }
        match p.kind {
            Message::Lobby { rev, action } => return self.action(id, rev, action),
            Message::LaunchAck if self.launching.is_some() && c.sync == Some(0) => {
                c.sync = None;
                self.lobby.state.members.get_mut(&id).unwrap().status = Status::Connected;
                return Ok(());
            }
            _ if !self.started => return Err("wrong_phase".into()),
            Message::SyncAck(t) if c.sync == Some(t) => {
                c.sync = None;
                c.ack = t;
                c.verified = t;
                c.progress = Instant::now();
                if last > t && last - t <= 30 {
                    let a = self.authority.as_ref().unwrap();
                    // After one verified tail, a short remaining gap fits the
                    // normal ACK window. Re-enter streaming in packet order.
                    c.sent = last;
                    if c.attempts == 0 {
                        c.sync = Some(last);
                        c.send(Message::Tail { through: last });
                    }
                    for sealed in a.game.host.frames_after(t)? {
                        c.send(Message::Frame {
                            sealed: sealed.clone(),
                            proof: a
                                .journal
                                .proof(sealed.number)
                                .ok_or("missing_proof")?
                                .clone(),
                        });
                    }
                    if c.attempts == 0 {
                        c.attempts = 1;
                        c.send(Message::Current {
                            through: last,
                            state: a.game.host.fingerprint(&a.game.world, &a.game.simulation)?,
                            done: self.done,
                        });
                        return Ok(());
                    }
                } else if last > t {
                    c.attempts += 1;
                    if c.attempts >= 2 {
                        if self.lobby.state.members[&id].role == Role::Observer {
                            c.closed = true;
                            return Ok(());
                        }
                        self.force_pause = true;
                    }
                    return self.sync(id, t, self.clients[&id].attempts >= 2);
                }
                c.attempts = 0;
                self.frozen.remove(&id);
                let a = self.authority.as_ref().unwrap();
                let member = self.lobby.state.members.get_mut(&id).unwrap();
                member.status =
                    if member.role == Role::Human && a.game.host.seat_for_peer(id).is_none() {
                        Status::Ai
                    } else {
                        self.waiting.remove(&id);
                        Status::Connected
                    };
                self.events
                    .push_back(format!("synced peer={id} seat={:?} ack={t}", member.seat));
                self.states();
            }
            Message::Ack {
                through,
                last_verified,
            } if through >= c.ack
                && through <= c.sent
                && last_verified >= c.verified
                && last_verified <= through =>
            {
                if c.sync.is_none() && through > c.ack {
                    c.ack = through;
                    c.verified = last_verified;
                    c.progress = Instant::now();
                    if c.unlock_after.is_some_and(|n| through >= n) {
                        c.unlock_after = None;
                        self.lobby.state.members.get_mut(&id).unwrap().status = Status::Connected;
                        self.states();
                    } else if c.behind {
                        self.sync(id, through, true)?;
                    }
                }
            }
            _ if c.sync.is_some() => return Err("sync_pending".into()),
            Message::Recover { confirmed } if confirmed <= c.sent => {
                self.sync(id, confirmed, false)?
            }
            Message::OosReport { frame, actual } if frame <= c.sent => {
                let expected = self
                    .authority
                    .as_ref()
                    .unwrap()
                    .journal
                    .proof(frame)
                    .ok_or("expired_proof")?;
                #[cfg(debug_assertions)]
                let expected = self
                    .injected
                    .as_ref()
                    .filter(|(target, sent)| *target == id && sent.frame == frame)
                    .map_or(expected, |(_, sent)| sent);
                let divergence = expected
                    .check(&actual, self.generation, id)
                    .err()
                    .ok_or("matching_proof")?;
                self.events.push_back(divergence.to_string());
                for client in self.clients.values_mut() {
                    client.send(Message::OosNotice(divergence.clone()))
                }
                if !self.diverged.insert(id) {
                    self.tokens.remove(&id);
                    self.clients.get_mut(&id).unwrap().closed = true;
                    return Ok(());
                }
                self.force_pause = true;
                self.frozen.insert(id);
                self.sync(id, self.clients[&id].ack, true)?;
            }
            Message::Kick(target) => self.decide(id, target, Decision::Kick)?,
            Message::Control(control) if self.mode == Mode::Realtime => {
                self.control(id, control)?
            }
            Message::Batch { turn, inputs }
                if self.mode == Mode::Plan
                    && c.turn == Some(turn)
                    && self.lobby.state.members[&id].status == Status::Connected =>
            {
                c.turn = None;
                self.authority.as_mut().unwrap().batch(id, inputs)?;
            }
            Message::Proposal(input)
                if self.mode == Mode::Realtime
                    && self.lobby.state.members[&id].status == Status::Connected =>
            {
                self.authority.as_mut().unwrap().propose(id, vec![input])?
            }
            _ => return Err("forbidden".into()),
        }
        Ok(())
    }
    /// Drain a fair, bounded round on the simulation thread. The listener
    /// must be nonblocking. Call tick even when more input is available.
    pub fn poll(&mut self, listener: &TcpListener) -> Result<()> {
        self.accept(listener)?;
        self.poll_peers()
    }

    /// Also used to drain in-flight acknowledgements after closing the listener.
    pub fn poll_peers(&mut self) -> Result<()> {
        let ids = self.clients.keys().copied().collect::<Vec<_>>();
        if !ids.is_empty() {
            let mut idle = 0;
            for index in 0..64 {
                if index == 63 {
                    (self.wake)()
                }
                self.cursor = (self.cursor + 1) % ids.len();
                let id = ids[self.cursor];
                let Some(c) = self.clients.get(&id) else {
                    continue;
                };
                if c.closed {
                    self.lost(id);
                    continue;
                }
                match c.link.poll() {
                    Ok(None) => {
                        idle += 1;
                        if idle >= ids.len() {
                            break;
                        }
                    }
                    Ok(Some(Incoming::Packet(p))) => {
                        idle = 0;
                        if let Err(error) = self.handle(id, *p) {
                            let reason = error
                                .downcast::<Reject>()
                                .map(|r| *r)
                                .unwrap_or_else(|e| Reject::new(&e.to_string(), vec![]));
                            self.events
                                .push_back(format!("peer={id} rejected {reason}"));
                            if let Some(c) = self.clients.get_mut(&id) {
                                c.send(Message::Reject(reason));
                            }
                        }
                    }
                    _ => self.lost(id),
                }
            }
        }
        if let Some(start) = self.launching {
            let missing = self
                .clients
                .iter()
                .filter_map(|(&id, c)| c.sync.map(|_| id))
                .collect::<Vec<_>>();
            if self.clients.values().any(|c| c.closed) {
                return Ok(());
            }
            if missing.is_empty() {
                self.launching = None;
                self.started = true;
                self.states();
                for c in self.clients.values_mut() {
                    c.progress = Instant::now();
                    c.send(Message::Start);
                }
            } else if start.elapsed() >= LOADING {
                self.abort(missing);
            }
        }
        let mut lost = vec![];
        for (&id, c) in &self.clients {
            let member = &self.lobby.state.members[&id];
            let limit = if c.sync.is_some() || !member.loaded || c.behind {
                LOADING
            } else if c.sent - c.ack >= 31 || c.turn.is_some() || self.done && c.sent != c.ack {
                Duration::from_secs(10)
            } else {
                continue;
            };
            if c.progress.elapsed() >= limit {
                lost.push(id)
            }
        }
        for id in lost {
            self.lost(id)
        }
        Ok(())
    }
    fn lag(&self) -> u64 {
        self.clients
            .iter()
            .filter(|(id, c)| self.lobby.state.members[id].role == Role::Human && c.sync.is_none())
            .map(|(_, c)| self.frame() - c.ack)
            .max()
            .unwrap_or(0)
    }
    pub fn plan_ready(&mut self, turn: u64, offline: bool) -> bool {
        if self.mode != Mode::Plan
            || !self.started
            || self.done
            || self.force_pause
            || !self.frozen.is_empty()
            || !offline && !self.waiting.is_empty()
            || self.pacing.blocked(self.lag())
        {
            return false;
        }
        let last = self.frame();
        let mut ready = true;
        for (&id, c) in &mut self.clients {
            if self.lobby.state.members[&id].role == Role::Observer {
                continue;
            }
            if self.lobby.state.members[&id].status == Status::Ai {
                continue;
            }
            if c.sync.is_some() || c.ack != last {
                ready = false;
                continue;
            }
            if self.authority.as_ref().unwrap().batches.contains_key(&id) {
                continue;
            }
            if c.turn.is_none() {
                c.turn = Some(turn);
                c.progress = Instant::now();
                c.send(Message::PlanTurn(turn));
            }
            ready = false;
        }
        ready
    }
    pub fn plan(
        &mut self,
        commands: Vec<Command>,
        controls: Vec<Control>,
        advance: bool,
        done: bool,
    ) -> Result<Proof> {
        for control in controls {
            // The plan barrier explicitly admits the configured offline turns.
            self.authority
                .as_mut()
                .ok_or("not_started")?
                .control(HOST, control)?;
        }
        self.authority.as_mut().unwrap().plan_local(commands)?;
        self.commit(advance, done, false)
    }
    /// Commit at most one frame. final_day marks the next advancing frame,
    /// and is ignored for pause, input-only and ownership changes.
    pub fn tick(&mut self, final_day: bool) -> Result<Option<Proof>> {
        if !self.started || self.done {
            return Ok(None);
        }
        let lag = self.lag();
        let blocked = self.pacing.blocked(lag);
        if self.force_pause && lag < 32 {
            self.force_pause = false;
            let a = self.authority.as_mut().unwrap();
            a.control(HOST, Control::Pause(true))?;
            if !a.controls.is_empty() || !a.batches.is_empty() {
                return self.commit(false, false, false).map(Some);
            }
        }
        if blocked || !self.frozen.is_empty() {
            return Ok(None);
        }
        let a = self.authority.as_mut().unwrap();
        if a.batches.is_empty() && !a.transfers.is_empty() {
            return self.commit(false, false, true).map(Some);
        }
        if self.mode == Mode::Plan {
            return Ok(None);
        }
        let advance = self.pacing.due(&mut a.game.simulation) && a.controls.is_empty();
        if !advance && a.controls.is_empty() && a.batches.is_empty() {
            return Ok(None);
        }
        self.commit(advance, advance && final_day, false).map(Some)
    }
    fn commit(&mut self, advance: bool, done: bool, assign: bool) -> Result<Proof> {
        let a = self.authority.as_mut().unwrap();
        let commit = a.commit(advance, done, assign)?;
        let frame = commit.frame;
        self.done = done;
        for (id, items) in commit.rejected {
            for item in &items {
                self.events.push_back(format!(
                    "peer={id} rejected={} sequence={:?}",
                    item.code, item.sequence
                ));
            }
            if let Some(c) = self.clients.get_mut(&id) {
                c.send(Message::Rejected(items));
            }
        }
        for (&id, c) in &mut self.clients {
            if c.sync.is_some() || c.behind {
                continue;
            }
            if self.lobby.state.members[&id].role == Role::Observer && frame.number - c.ack > 32 {
                c.behind = true;
                self.events.push_back(format!(
                    "observer_lag peer={id} frame={} ack={}",
                    frame.number, c.ack
                ));
                continue;
            }
            if c.sent == c.ack {
                c.progress = Instant::now()
            }
            c.sent = frame.number;
            let proof = commit.proof.clone();
            // Change only the first streaming peer's copy. Replay uses the original journal.
            #[cfg(debug_assertions)]
            let proof =
                if let Some((_, domain)) = self.injection.take_if(|(n, _)| *n == frame.number) {
                    let mut sent = proof;
                    *sent
                        .state
                        .as_mut()
                        .and_then(|s| s.domains.get_mut(&domain))
                        .ok_or("unknown_or_unsampled_domain")? ^= 1;
                    self.injected = Some((id, sent.clone()));
                    sent
                } else {
                    proof
                };
            c.send(Message::Frame {
                sealed: frame.clone(),
                proof,
            });
        }
        for control in frame.controls {
            if let Control::Assign { peer: Some(id), .. } = control
                && let Some(c) = self.clients.get_mut(&id)
            {
                c.unlock_after = Some(frame.number);
            }
        }
        Ok(commit.proof)
    }
}
