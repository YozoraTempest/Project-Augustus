// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, VecDeque},
    fmt,
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    time::Duration,
};

use augustus_core::{
    Command, CommandOutcome, EventSink, GameDate, Simulation, World,
    lockstep::{
        Checkpoint, FrameOutcome, Host, PROTOCOL_VERSION, PeerId, Proposal, RANDOM_VERSION,
        RULES_VERSION, Replica, SealedFrame, SeatId, SeatRoster, StateFingerprint,
        content_fingerprint,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{GUEST_PEER, Game, HOST_PEER, PlannedFrame, Result};

const TIMEOUT: Duration = Duration::from_secs(120);
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const TCP_PROTOCOL_VERSION: u32 = 2;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Identity {
    protocol: u32,
    #[serde(default)]
    transport: u32,
    rules: u32,
    rng: u32,
    content: StateFingerprint,
    opening: StateFingerprint,
    seats: SeatRoster,
    ai: bool,
}

impl Identity {
    pub(super) fn new(
        world: &World,
        simulation: &Simulation,
        host: &Host,
        seats: SeatRoster,
        ai: bool,
    ) -> Result<Self> {
        Ok(Self {
            protocol: PROTOCOL_VERSION,
            transport: TCP_PROTOCOL_VERSION,
            rules: RULES_VERSION,
            rng: RANDOM_VERSION,
            content: content_fingerprint(world)?,
            opening: host.fingerprint(world, simulation)?,
            seats,
            ai,
        })
    }

    fn differs(&self, other: &Self) -> Option<&'static str> {
        if self.protocol != other.protocol || self.transport != other.transport {
            Some("协议版本")
        } else if self.rules != other.rules {
            Some("规则版本")
        } else if self.rng != other.rng {
            Some("随机流版本")
        } else if self.content != other.content {
            Some("有效模拟内容（包括导航）")
        } else if self.seats != other.seats {
            Some("席位表")
        } else if self.ai != other.ai {
            Some("AI 开关")
        } else if self.opening != other.opening {
            Some("起始状态")
        } else {
            None
        }
    }
}

#[derive(Serialize, Deserialize)]
enum Request {
    Hello {
        identity: Identity,
        confirmed: u64,
        spectator: bool,
    },
    Step {
        confirmed: u64,
        inputs: Vec<Input>,
    },
    Recover {
        confirmed: u64,
        frame: u64,
    },
    Done {
        confirmed: u64,
    },
}

#[derive(Clone, Serialize, Deserialize)]
enum Input {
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

fn inputs(
    seats: &SeatRoster,
    generation: u64,
    sequence: impl Fn(SeatId) -> Option<u64>,
    commands: impl IntoIterator<Item = Command>,
) -> Vec<Input> {
    let mut water = BTreeMap::new();
    commands
        .into_iter()
        .map(|command| {
            let actor = command.actor_country();
            let Some((&seat, _)) = seats.iter().find(|(_, seat)| seat.country == actor) else {
                return Input::Unseated(actor.to_owned());
            };
            let sequence = water
                .entry(seat)
                .or_insert_with(|| sequence(seat).unwrap_or(0));
            *sequence += 1;
            Input::Proposal(Proposal {
                generation,
                seat,
                sequence: *sequence,
                command,
            })
        })
        .collect()
}

fn view(seats: &SeatRoster, peer: PeerId) -> Option<&str> {
    seats
        .values()
        .find(|seat| seat.peer == Some(peer))
        .map(|seat| seat.country.as_str())
}

#[derive(Clone, Serialize, Deserialize)]
struct Rejection {
    input: usize,
    seat: Option<SeatId>,
    sequence: Option<u64>,
    error: String,
}

#[derive(Serialize, Deserialize)]
enum Response {
    Rejected(String),
    Checkpoint {
        identity: Identity,
        checkpoint: Box<Checkpoint>,
        checkpoint_state: StateFingerprint,
        through: u64,
    },
    Frame {
        sealed: SealedFrame,
        proof: Proof,
    },
    Current {
        state: StateFingerprint,
        done: bool,
    },
}

#[derive(Clone, Serialize, Deserialize)]
struct Proof {
    frame: u64,
    date: GameDate,
    days: u32,
    state: Option<StateFingerprint>,
    receipts: Vec<Value>,
    events: Vec<Value>,
    rejected: Vec<Rejection>,
    done: bool,
}

impl Proof {
    fn from_execution(
        outcome: FrameOutcome,
        events: &EventSink,
        date: GameDate,
        state: Option<StateFingerprint>,
        rejected: Vec<Rejection>,
        done: bool,
    ) -> Result<Self> {
        let receipts = outcome
            .receipts
            .into_iter()
            .map(|receipt| {
                let result = match receipt.result {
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

    fn check(&self, actual: &Self) -> Result<()> {
        let domain = if self.frame != actual.frame {
            "帧号"
        } else if self.date != actual.date || self.days != actual.days {
            "时间"
        } else if self.receipts != actual.receipts {
            "命令回执"
        } else if self.events != actual.events {
            "有序事件"
        } else if let (Some(expected), Some(actual)) = (&self.state, &actual.state) {
            return check_state(self.frame, expected, actual);
        } else if self.state != actual.state {
            "权威状态"
        } else {
            return Ok(());
        };
        Err(Divergence {
            frame: self.frame,
            domain: domain.to_owned(),
        }
        .into())
    }

    fn print(&self, side: &str) -> Result<()> {
        println!("{side}-frame {}", serde_json::to_string(self)?);
        Ok(())
    }
}

#[derive(Debug)]
struct Divergence {
    frame: u64,
    domain: String,
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "第 {} 帧失步：{}", self.frame, self.domain)
    }
}

impl std::error::Error for Divergence {}

struct RecoveryPoint {
    checkpoint: Checkpoint,
    state: StateFingerprint,
}

impl RecoveryPoint {
    fn frame(&self) -> u64 {
        self.checkpoint.last_frame()
    }
}

struct Session {
    game: Game,
    plan: std::vec::IntoIter<PlannedFrame>,
    log: VecDeque<(SealedFrame, Proof)>,
    recovery: RecoveryPoint,
    pending_checkpoint: Option<RecoveryPoint>,
    checkpoint_every: usize,
    verify_every_frame: bool,
}

impl Session {
    fn step(&mut self, guest: Vec<Input>, spectator: bool) -> Result<(SealedFrame, Proof)> {
        let planned = self.plan.next().ok_or("主机的封帧计划已结束")?;
        let Game {
            host,
            world,
            simulation,
            ..
        } = &mut self.game;
        for input in inputs(
            host.seats(),
            host.generation(),
            |seat| host.sequence(seat),
            planned.commands,
        ) {
            match input {
                Input::Proposal(proposal) => {
                    host.submit(HOST_PEER, proposal)?;
                }
                Input::Unseated(actor) => return Err(format!("{actor} 没有命令席位").into()),
            }
        }
        let mut rejected = Vec::new();
        for (input, command) in guest.into_iter().enumerate() {
            let (seat, sequence) = command.number();
            let error = if spectator {
                Some("旁观者没有命令席位".to_owned())
            } else {
                match command {
                    Input::Proposal(proposal) => host
                        .submit(GUEST_PEER, proposal)
                        .err()
                        .map(|error| error.to_string()),
                    Input::Unseated(actor) => Some(format!("{actor} 没有命令席位")),
                }
            };
            if let Some(error) = error {
                rejected.push(Rejection {
                    input,
                    seat,
                    sequence,
                    error,
                });
            }
        }
        let mut events = EventSink::for_commit();
        let (frame, outcome) = host.seal(
            world,
            simulation,
            planned.controls,
            planned.advance,
            &mut events,
        )?;
        let date = simulation.clock().date();
        let done = self.plan.len() == 0;
        let new_checkpoint =
            self.pending_checkpoint.is_none() && self.log.len() + 1 >= self.checkpoint_every;
        let state = (self.verify_every_frame
            || new_checkpoint
            || done
            || (outcome.days != 0 && date.day() == 1))
            .then(|| host.fingerprint(world, simulation))
            .transpose()?;
        let proof = Proof::from_execution(outcome, &events, date, state, rejected, done)?;
        if new_checkpoint {
            self.pending_checkpoint = Some(RecoveryPoint {
                checkpoint: host.checkpoint(world, simulation)?,
                state: proof.state.clone().expect("每个检查点都核对状态"),
            });
        }
        self.log.push_back((frame.clone(), proof.clone()));
        proof.print("host")?;
        Ok((frame, proof))
    }

    fn acknowledge(&mut self, confirmed: u64) {
        // 客户端先确认检查点所在帧，主机才能清掉该帧仍可能在途的回执。
        if self
            .pending_checkpoint
            .as_ref()
            .is_some_and(|point| point.frame() <= confirmed)
        {
            self.recovery = self.pending_checkpoint.take().unwrap();
            while self
                .log
                .front()
                .is_some_and(|(frame, _)| frame.number <= self.recovery.frame())
            {
                self.log.pop_front();
            }
        }
    }

    fn send_sync(&self, stream: &mut TcpStream) -> Result<()> {
        let through = self.game.host.last_frame();
        write_message(
            stream,
            &Response::Checkpoint {
                identity: self.game.identity.clone(),
                checkpoint: Box::new(self.recovery.checkpoint.clone()),
                checkpoint_state: self.recovery.state.clone(),
                through,
            },
        )?;
        for (sealed, proof) in &self.log {
            write_message(
                stream,
                &Response::Frame {
                    sealed: sealed.clone(),
                    proof: proof.clone(),
                },
            )?;
        }
        let state = self
            .game
            .host
            .fingerprint(&self.game.world, &self.game.simulation)?;
        write_message(
            stream,
            &Response::Current {
                state,
                done: self.plan.len() == 0,
            },
        )?;
        Ok(())
    }

    fn serve(&mut self, stream: &mut TcpStream, advance_offline: &mut bool) -> Result<bool> {
        let Request::Hello {
            identity,
            confirmed,
            spectator,
        } = read_message(stream)?
        else {
            return Err(invalid("首先发送开局握手").into());
        };
        let through = self.game.host.last_frame();
        if let Some(domain) = self.game.identity.differs(&identity) {
            return reject(stream, format!("握手不一致：{domain}"));
        }
        if confirmed > through {
            return reject(stream, format!("已确认帧 {confirmed} 超过主机帧 {through}"));
        }
        self.acknowledge(confirmed);
        self.send_sync(stream)?;
        *advance_offline = confirmed == through;
        loop {
            let last_frame = self.game.host.last_frame();
            match read_message(stream)? {
                Request::Step { confirmed, inputs }
                    if confirmed == last_frame && self.plan.len() != 0 =>
                {
                    self.acknowledge(confirmed);
                    *advance_offline = true;
                    let (sealed, proof) = self.step(inputs, spectator)?;
                    write_message(stream, &Response::Frame { sealed, proof })?;
                }
                Request::Recover { confirmed, frame }
                    if confirmed <= last_frame && frame <= last_frame =>
                {
                    *advance_offline = false;
                    self.send_sync(stream)?;
                }
                Request::Done { confirmed } if confirmed == last_frame && self.plan.len() == 0 => {
                    println!("host-done {confirmed}");
                    return Ok(true);
                }
                _ => return reject(stream, format!("第 {last_frame} 帧收到不适用的请求")),
            }
        }
    }
}

pub(super) fn host(
    mut game: Game,
    address: SocketAddr,
    plan: std::vec::IntoIter<PlannedFrame>,
    offline_frames: usize,
    checkpoint_every: usize,
    verify_every_frame: bool,
) -> Result<()> {
    if plan.len() == 0 {
        return Err("主机的封帧计划至少需要一帧".into());
    }
    game.world
        .track_player_visibility(view(game.host.seats(), HOST_PEER));
    let checkpoint = game.host.checkpoint(&game.world, &game.simulation)?;
    let checkpoint_state = game.identity.opening.clone();
    let listener = TcpListener::bind(address)?;
    println!("host-ready {}", listener.local_addr()?);
    io::stdout().flush()?;
    let mut session = Session {
        game,
        plan,
        log: VecDeque::new(),
        recovery: RecoveryPoint {
            checkpoint,
            state: checkpoint_state,
        },
        pending_checkpoint: None,
        checkpoint_every,
        verify_every_frame,
    };
    loop {
        let (mut stream, _) = listener.accept()?;
        configure(&stream)?;
        let mut advance_offline = false;
        match session.serve(&mut stream, &mut advance_offline) {
            Ok(true) => return Ok(()),
            Ok(false) => (),
            Err(error) if disconnected(error.as_ref()) => {
                eprintln!("连接断开；主机当前第 {} 帧", session.game.host.last_frame());
                if advance_offline {
                    for _ in 0..offline_frames.min(session.plan.len()) {
                        session.step(Vec::new(), false)?;
                    }
                }
            }
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::InvalidData) =>
            {
                eprintln!(
                    "第 {} 帧连接协议无效：{error}",
                    session.game.host.last_frame()
                );
            }
            Err(error) => return Err(error),
        }
    }
}

struct LocalReplica {
    world: World,
    simulation: Simulation,
    replica: Replica,
}

impl LocalReplica {
    fn fingerprint(&self) -> Result<StateFingerprint> {
        Ok(self.replica.fingerprint(&self.world, &self.simulation)?)
    }

    fn apply(&mut self, sealed: SealedFrame, proof: &Proof) -> Result<()> {
        self.replica.insert(sealed)?;
        let mut events = EventSink::for_commit();
        let outcome = self
            .replica
            .apply_next(&mut self.world, &mut self.simulation, &mut events)?
            .ok_or_else(|| format!("缺少第 {} 帧", self.replica.last_frame() + 1))?;
        let state = proof
            .state
            .as_ref()
            .map(|_| self.fingerprint())
            .transpose()?;
        let actual = Proof::from_execution(
            outcome,
            &events,
            self.simulation.clock().date(),
            state,
            Vec::new(),
            proof.done,
        )?;
        proof.check(&actual)
    }
}

struct Joining {
    opening: Game,
    commands: BTreeMap<u64, Vec<Command>>,
    spectator: bool,
    confirmed: u64,
    sent: Option<(u64, Vec<Input>)>,
    disconnect_after: Option<u64>,
}

impl Joining {
    fn verify_inputs(&self, sealed: &SealedFrame, proof: &Proof, seats: &SeatRoster) -> Result<()> {
        if proof.frame <= self.confirmed
            || !self
                .commands
                .get(&proof.frame)
                .is_some_and(|commands| !commands.is_empty())
        {
            return Ok(());
        }
        let Some((_, sent)) = self
            .sent
            .as_ref()
            .filter(|(frame, _)| *frame == proof.frame)
        else {
            return Err(format!("第 {} 帧已经封好，来不及提交此帧的席位命令", proof.frame).into());
        };
        let mut accepted = sealed.commands.iter().filter(|proposal| {
            seats
                .get(&proposal.seat)
                .is_some_and(|seat| seat.peer == Some(GUEST_PEER))
        });
        let mut rejected = proof.rejected.iter().peekable();
        let accounted = sent.iter().enumerate().all(|(index, input)| {
            if let Some(rejection) = rejected.next_if(|rejection| rejection.input == index) {
                return input.number() == (rejection.seat, rejection.sequence);
            }
            matches!(input, Input::Proposal(proposal) if accepted.next() == Some(proposal))
        });
        if !accounted || accepted.next().is_some() || rejected.next().is_some() {
            return Err(Divergence {
                frame: proof.frame,
                domain: "席位命令回执".into(),
            }
            .into());
        }
        Ok(())
    }

    fn record(&mut self, proof: &Proof) -> Result<()> {
        if proof.frame > self.confirmed {
            self.commands.remove(&proof.frame);
            self.confirmed = proof.frame;
            proof.print("join")?;
        }
        Ok(())
    }

    fn play(&mut self, stream: &mut TcpStream) -> Result<bool> {
        write_message(
            stream,
            &Request::Hello {
                identity: self.opening.identity.clone(),
                confirmed: self.confirmed,
                spectator: self.spectator,
            },
        )?;
        let mut recovering = false;
        loop {
            let result = match self.synchronize(stream) {
                Ok((local, done)) => {
                    recovering = false;
                    self.drive(stream, local, done)
                }
                Err(error) => Err(error),
            };
            let Err(error) = result else {
                return result;
            };
            let Some(divergence) = error.downcast_ref::<Divergence>() else {
                return Err(error);
            };
            if recovering {
                return Err(format!(
                    "{divergence}；从第 {} 帧确认点恢复后再次失步，停止加入",
                    self.confirmed
                )
                .into());
            }
            eprintln!(
                "{divergence}；冻结在已确认的第 {} 帧，从检查点重新回放",
                self.confirmed
            );
            write_message(
                stream,
                &Request::Recover {
                    confirmed: self.confirmed,
                    frame: divergence.frame,
                },
            )?;
            recovering = true;
        }
    }

    fn synchronize(&mut self, stream: &mut TcpStream) -> Result<(LocalReplica, bool)> {
        let Response::Checkpoint {
            identity,
            checkpoint,
            checkpoint_state,
            through,
        } = response(stream)?
        else {
            return Err(invalid("缺少主机检查点").into());
        };
        if let Some(domain) = self.opening.identity.differs(&identity) {
            return Err(format!("握手不一致：{domain}").into());
        }
        let base = checkpoint.last_frame();
        if base > through || through < self.confirmed {
            return Err(invalid("检查点与回放范围不一致").into());
        }
        if self
            .commands
            .range(..=base)
            .any(|(_, commands)| !commands.is_empty())
        {
            return Err(format!("检查点已到第 {base} 帧，未确认的席位命令已超出日志窗口").into());
        }
        let generation = checkpoint.generation();
        if generation != self.opening.host.generation() {
            return Err(invalid("检查点会话世代与开局不一致").into());
        }
        let (mut world, simulation, replica) = checkpoint.restore(&self.opening.world, 1)?;
        world.track_player_visibility(
            (!self.spectator)
                .then(|| view(replica.seats(), GUEST_PEER))
                .flatten(),
        );
        let mut local = LocalReplica {
            world,
            simulation,
            replica,
        };
        let mut consistent = check_state(base, &checkpoint_state, &local.fingerprint()?);
        let mut verified = Vec::new();
        for expected in (base..through).map(|frame| frame + 1) {
            let (sealed, proof) = receive_frame(stream, expected)?;
            // 消耗完整个回放回复后才请求恢复，避免把旧回复读成新的检查点。
            if consistent.is_ok() {
                consistent = self
                    .verify_inputs(&sealed, &proof, local.replica.seats())
                    .and_then(|()| local.apply(sealed, &proof));
                if consistent.is_ok() && proof.frame > self.confirmed {
                    verified.push(proof);
                }
            }
        }
        let Response::Current { state, done } = response(stream)? else {
            return Err(invalid("缺少主机当前状态").into());
        };
        consistent?;
        check_state(through, &state, &local.fingerprint()?)?;
        for proof in &verified {
            self.record(proof)?;
        }
        self.confirmed = through;
        println!(
            "join-sync {}",
            json!({"checkpoint": base, "replayed": through - base, "through": through})
        );
        Ok((local, done))
    }

    fn drive(
        &mut self,
        stream: &mut TcpStream,
        mut local: LocalReplica,
        mut done: bool,
    ) -> Result<bool> {
        loop {
            if done {
                if self.commands.values().any(|commands| !commands.is_empty()) {
                    return Err("主机已结束会话，仍有命令排在终局之后".into());
                }
                write_message(
                    stream,
                    &Request::Done {
                        confirmed: self.confirmed,
                    },
                )?;
                println!("join-done {}", self.confirmed);
                return Ok(true);
            }
            if self.disconnect_after == Some(self.confirmed) {
                self.disconnect_after = None;
                stream.shutdown(Shutdown::Both)?;
                return Ok(false);
            }
            let frame = self.confirmed + 1;
            let inputs = inputs(
                local.replica.seats(),
                self.opening.host.generation(),
                |seat| local.replica.sequence(seat),
                self.commands.get(&frame).into_iter().flatten().cloned(),
            );
            self.sent = Some((frame, inputs.clone()));
            write_message(
                stream,
                &Request::Step {
                    confirmed: self.confirmed,
                    inputs,
                },
            )?;
            let (sealed, proof) = receive_frame(stream, frame)?;
            self.verify_inputs(&sealed, &proof, local.replica.seats())?;
            local.apply(sealed, &proof)?;
            self.record(&proof)?;
            done = proof.done;
        }
    }
}

pub(super) fn join(
    opening: Game,
    address: SocketAddr,
    spectator: bool,
    commands: BTreeMap<u64, Vec<Command>>,
    disconnect_after: Option<u64>,
) -> Result<()> {
    let mut joining = Joining {
        opening,
        commands,
        spectator,
        confirmed: 0,
        sent: None,
        disconnect_after,
    };
    let mut retried = None;
    loop {
        let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
        configure(&stream)?;
        match joining.play(&mut stream) {
            Ok(true) => return Ok(()),
            Ok(false) => (),
            Err(error) if retried != Some(joining.confirmed) && disconnected(error.as_ref()) => {
                retried = Some(joining.confirmed);
                eprintln!("连接断开；从已确认的第 {} 帧重连", joining.confirmed);
            }
            Err(error) => return Err(error),
        }
    }
}

fn response(stream: &mut TcpStream) -> Result<Response> {
    let response = read_message(stream)?;
    match response {
        Response::Rejected(reason) => Err(reason.into()),
        other => Ok(other),
    }
}

fn receive_frame(stream: &mut TcpStream, expected: u64) -> Result<(SealedFrame, Proof)> {
    match response(stream)? {
        Response::Frame { sealed, proof }
            if proof.frame == expected && sealed.number == expected =>
        {
            Ok((sealed, proof))
        }
        _ => Err(invalid(format!("缺少连续的第 {expected} 帧")).into()),
    }
}

fn configure(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))
}

fn reject(stream: &mut TcpStream, reason: String) -> Result<bool> {
    write_message(stream, &Response::Rejected(reason))?;
    Ok(false)
}

fn disconnected(error: &(dyn std::error::Error + 'static)) -> bool {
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

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn check_state(frame: u64, expected: &StateFingerprint, actual: &StateFingerprint) -> Result<()> {
    if let Some(domain) = expected
        .domains
        .keys()
        .chain(actual.domains.keys())
        .find(|domain| expected.domains.get(*domain) != actual.domains.get(*domain))
    {
        return Err(Divergence {
            frame,
            domain: domain.clone(),
        }
        .into());
    }
    Ok(())
}

fn read_message<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<T> {
    let mut header = [0; 4];
    reader.read_exact(&mut header)?;
    let length = u32::from_be_bytes(header) as usize;
    if !(1..=MAX_MESSAGE).contains(&length) {
        return Err(invalid(format!("消息长度 {length} 超出协议范围")));
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))
}

fn write_message(writer: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(message).map_err(|error| invalid(error.to_string()))?;
    if bytes.len() > MAX_MESSAGE {
        return Err(invalid(format!("消息长度 {} 超出协议范围", bytes.len())));
    }
    writer.write_all(&(bytes.len() as u32).to_be_bytes())?;
    writer.write_all(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use augustus_core::{
        CombatRules, Country, Idea, IdeaEffect, IdeaGroup, IdeaRules, ManpowerRules, MilitaryRules,
        ModifierKey, MonarchPowerKind, Money, NationalIdeaRules, TechnologyLevel, TechnologyRules,
        lockstep::Seat,
    };

    #[test]
    fn length_prefix_keeps_consecutive_messages_separate() {
        let mut bytes = Vec::new();
        write_message(&mut bytes, &"first").unwrap();
        write_message(&mut bytes, &"second").unwrap();
        let mut reader = bytes.as_slice();
        assert_eq!(read_message::<String>(&mut reader).unwrap(), "first");
        assert_eq!(read_message::<String>(&mut reader).unwrap(), "second");
        assert!(reader.is_empty());
        let result = read_message::<String>(&mut u32::MAX.to_be_bytes().as_slice());
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn divergence_names_frame_and_domain_without_retrying_as_disconnect() {
        let expected = StateFingerprint {
            domains: BTreeMap::from([("armies".into(), 1), ("calendar".into(), 2)]),
        };
        let actual = StateFingerprint {
            domains: BTreeMap::from([("armies".into(), 3), ("calendar".into(), 2)]),
        };
        let error = check_state(7, &expected, &actual).unwrap_err();
        assert_eq!(error.to_string(), "第 7 帧失步：armies");
        assert!(!disconnected(error.as_ref()));
    }

    #[test]
    fn admission_rejects_different_religious_rules() {
        let game = test_game();
        let seats = game.identity.seats.clone();
        let ordinary = Identity::new(
            &game.world,
            &game.simulation,
            &game.host,
            seats.clone(),
            false,
        )
        .unwrap();
        let other = game
            .world
            .clone()
            .with_religion_rules(augustus_core::ReligionRules {
                base_missionaries: 2,
                ..Default::default()
            });
        let modified = Identity::new(&other, &game.simulation, &game.host, seats, false).unwrap();
        assert_eq!(
            ordinary.differs(&modified),
            Some("有效模拟内容（包括导航）")
        );
    }

    #[test]
    fn culture_groups_affect_content_admission() {
        let game = test_game();
        let other = game
            .world
            .clone()
            .with_culture_groups(BTreeMap::from([("culture".into(), "group".into())]));
        let modified = Identity::new(
            &other,
            &game.simulation,
            &game.host,
            game.identity.seats.clone(),
            false,
        )
        .unwrap();
        assert_eq!(
            game.identity.differs(&modified),
            Some("有效模拟内容（包括导航）")
        );
    }

    fn test_game() -> Game {
        test_game_with_ideas(None)
    }

    fn test_game_with_ideas(ideas: Option<IdeaRules>) -> Game {
        let mut country = Country::new("BBB");
        if ideas.is_some() {
            country.adm_tech = Some(0);
            country.monarch_power.dip = 100;
        }
        let mut world = World::new(
            [country],
            BTreeMap::new(),
            [],
            [],
            MilitaryRules {
                infantry_cost: Money::ONE,
                cavalry_cost: Money::ONE,
                infantry_days: 1,
                cavalry_days: 1,
                infantry_speed: Money::ONE,
                cavalry_speed: Money::ONE,
                artillery_cost: Money::from(30),
                artillery_days: 120,
                artillery_speed: Money::ONE,
                recruitment_full_refund_progress: Money::ONE,
                land_maintenance_factor: Money::ZERO,
                monthly_reinforce: Money::ZERO,
                extra_land_reinforce_cost: Money::ZERO,
                supply_base: 6,
                base_land_forcelimit: Money::ONE,
                development_land_forcelimit: Money::ONE,
                land_forcelimit_extra_cost_factor: Money::ZERO,
                goods_land_forcelimit: BTreeMap::new(),
                tax_recruitment_time: Money::ZERO,
                starting_army_size: Money::ZERO,
                starting_army_size_at_war: Money::ZERO,
                manpower: ManpowerRules {
                    base_capacity: 1,
                    per_development: 1,
                    recovery_months: 1,
                    minimum_monthly: 1,
                    infantry_cost: 1,
                    cavalry_cost: 1,
                },
                combat: CombatRules::baseline(),
            },
            [],
        )
        .unwrap();
        if let Some(ideas) = ideas {
            world = world
                .with_idea_rules(ideas)
                .with_technology_rules(TechnologyRules {
                    levels: [
                        vec![TechnologyLevel {
                            year: 1444,
                            idea_slots: 1,
                            modifiers: BTreeMap::new(),
                            expects_institution: BTreeMap::new(),
                        }],
                        Vec::new(),
                        Vec::new(),
                    ],
                    ..TechnologyRules::default()
                });
        }
        let simulation = Simulation::new(GameDate::new(1444, 11, 11).unwrap());
        let seats = SeatRoster::from([(
            7,
            Seat {
                country: "BBB".into(),
                peer: Some(GUEST_PEER),
            },
        )]);
        let host = Host::new(&mut world, 1, seats.clone(), false, 0).unwrap();
        let identity = Identity::new(&world, &simulation, &host, seats, false).unwrap();
        Game {
            world,
            simulation,
            host,
            identity,
        }
    }

    fn test_session(frames: usize) -> Session {
        test_session_with_game(frames, test_game())
    }

    fn test_session_with_game(frames: usize, game: Game) -> Session {
        let checkpoint = game.host.checkpoint(&game.world, &game.simulation).unwrap();
        let state = game.identity.opening.clone();
        Session {
            game,
            plan: std::iter::repeat_with(PlannedFrame::default)
                .take(frames)
                .collect::<Vec<_>>()
                .into_iter(),
            log: VecDeque::new(),
            recovery: RecoveryPoint { checkpoint, state },
            pending_checkpoint: None,
            checkpoint_every: 1,
            verify_every_frame: true,
        }
    }

    fn loan() -> Command {
        Command::TakeLoan {
            country: "BBB".into(),
        }
    }

    #[test]
    fn handshake_rejects_old_protocol_and_rules_versions() {
        let identity = test_game().identity;
        let old_protocol = Identity {
            protocol: 1,
            ..identity.clone()
        };
        let old_rules = Identity {
            rules: 1,
            ..identity.clone()
        };
        assert_eq!(identity.differs(&old_protocol), Some("协议版本"));
        assert_eq!(identity.differs(&old_rules), Some("规则版本"));
        assert_eq!(identity.differs(&identity), None);
    }

    fn handshake_ideas() -> IdeaRules {
        let idea = |id: &str, key, permille| Idea {
            id: id.into(),
            icon: "stock.dds".into(),
            effects: vec![IdeaEffect {
                key,
                script_key: "stock_label".into(),
                permille,
            }],
        };
        let tax = ModifierKey::GlobalTaxModifier;
        let morale = ModifierKey::LandMoraleModifier;
        IdeaRules {
            cost: 40,
            groups: BTreeMap::from([(
                "group".into(),
                IdeaGroup {
                    branch: MonarchPowerKind::Dip,
                    ideas: vec![idea("first", tax, 100), idea("second", morale, 50)],
                    bonus: idea("bonus", morale, 100),
                },
            )]),
            national: BTreeMap::from([(
                "BBB".into(),
                NationalIdeaRules {
                    id: "national".into(),
                    traditions: idea("start", tax, 100).effects,
                    ideas: vec![
                        idea("national_first", morale, 100),
                        idea("national_second", tax, 100),
                    ],
                    ambition: idea("ambition", morale, 100),
                },
            )]),
        }
    }

    #[test]
    fn idea_content_handshake_rejects_rule_changes_and_replays_with_cosmetic_changes() {
        let rules = handshake_ideas();
        let mutations: [fn(&mut IdeaRules); 10] = [
            |rules| rules.cost += 1,
            |rules| rules.groups.get_mut("group").unwrap().branch = MonarchPowerKind::Mil,
            |rules| rules.groups.get_mut("group").unwrap().ideas.swap(0, 1),
            |rules| {
                rules.groups.get_mut("group").unwrap().ideas[0].effects[0].key =
                    ModifierKey::ProductionEfficiency
            },
            |rules| rules.groups.get_mut("group").unwrap().bonus.effects[0].permille += 1,
            |rules| rules.national.get_mut("BBB").unwrap().id = "another_pack".into(),
            |rules| {
                rules.national.remove("BBB");
            },
            |rules| rules.national.get_mut("BBB").unwrap().ideas.swap(0, 1),
            |rules| rules.national.get_mut("BBB").unwrap().traditions[0].permille += 1,
            |rules| rules.national.get_mut("BBB").unwrap().ambition.effects[0].permille += 1,
        ];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let client_rules = rules.clone();
        let server = std::thread::spawn(move || {
            let mut session = test_session_with_game(1, test_game_with_ideas(Some(rules)));
            for _ in mutations {
                let (mut stream, _) = listener.accept().unwrap();
                configure(&stream).unwrap();
                assert!(!session.serve(&mut stream, &mut false).unwrap());
                assert_eq!(session.game.host.last_frame(), 0);
            }
            let (mut stream, _) = listener.accept().unwrap();
            configure(&stream).unwrap();
            assert!(session.serve(&mut stream, &mut false).unwrap());
            let country = session.game.world.country("BBB").unwrap();
            assert_eq!(country.idea_groups()[0].purchased, 2);
            assert_eq!(country.monarch_power.dip, 20);
        });
        for mutate in mutations {
            let mut rules = client_rules.clone();
            mutate(&mut rules);
            let error = join(
                test_game_with_ideas(Some(rules)),
                address,
                false,
                BTreeMap::new(),
                None,
            )
            .unwrap_err();
            assert_eq!(error.to_string(), "握手不一致：有效模拟内容（包括导航）");
        }

        let mut cosmetics = client_rules;
        let group = cosmetics.groups.get_mut("group").unwrap();
        group.ideas[0].icon = "mod.dds".into();
        group.ideas[0].effects[0].script_key = "mod_label".into();
        group.bonus.id = "mod_bonus_label".into();
        cosmetics.national.get_mut("BBB").unwrap().ambition.icon = "mod_ambition.dds".into();
        let mut commands = vec![Command::SelectIdeaGroup {
            country: "BBB".into(),
            group: "group".into(),
        }];
        commands.extend(["first", "second"].map(|idea| Command::BuyIdea {
            country: "BBB".into(),
            group: "group".into(),
            idea: idea.into(),
            quoted_cost: 40,
        }));
        join(
            test_game_with_ideas(Some(cosmetics)),
            address,
            false,
            BTreeMap::from([(1, commands)]),
            None,
        )
        .unwrap();
        server.join().unwrap();
    }

    #[test]
    fn spectator_cannot_send_an_otherwise_authorized_proposal() {
        let mut session = test_session(1);
        let (sealed, proof) = session
            .step(
                vec![Input::Proposal(Proposal {
                    generation: 1,
                    seat: 7,
                    sequence: 1,
                    command: loan(),
                })],
                true,
            )
            .unwrap();
        assert!(sealed.commands.is_empty());
        assert_eq!(session.game.host.sequence(7), Some(0));
        assert_eq!(proof.rejected[0].error, "旁观者没有命令席位");
    }

    #[test]
    fn lost_checkpoint_boundary_reply_and_divergence_recovery() {
        for persistent in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let mut session = test_session(2);
                let (mut first, _) = listener.accept().unwrap();
                configure(&first).unwrap();
                assert!(matches!(
                    read_message(&mut first).unwrap(),
                    Request::Hello { confirmed: 0, .. }
                ));
                session.send_sync(&mut first).unwrap();
                let Request::Step {
                    confirmed: 0,
                    inputs,
                } = read_message(&mut first).unwrap()
                else {
                    panic!("缺少第一帧命令");
                };
                let (_, proof) = session.step(inputs, false).unwrap();
                assert_eq!(proof.receipts[0]["result"]["ok"]["type"], "applied");
                first.shutdown(Shutdown::Both).unwrap();
                let (mut retry, _) = listener.accept().unwrap();
                configure(&retry).unwrap();
                assert!(matches!(
                    read_message(&mut retry).unwrap(),
                    Request::Hello { confirmed: 0, .. }
                ));
                session.acknowledge(0);
                assert_eq!(session.recovery.frame(), 0);
                session.send_sync(&mut retry).unwrap();
                let Request::Step {
                    confirmed: 1,
                    inputs,
                } = read_message(&mut retry).unwrap()
                else {
                    panic!("客户端没有确认重放的第一帧");
                };
                assert!(inputs.is_empty(), "第一帧命令不得重发");
                session.acknowledge(1);
                assert_eq!(session.recovery.frame(), 1);
                let (sealed, mut proof) = session.step(inputs, false).unwrap();
                *proof
                    .state
                    .as_mut()
                    .unwrap()
                    .domains
                    .get_mut("military")
                    .unwrap() ^= 1;
                write_message(
                    &mut retry,
                    &Response::Frame {
                        sealed,
                        proof: proof.clone(),
                    },
                )
                .unwrap();
                assert!(matches!(
                    read_message(&mut retry).unwrap(),
                    Request::Recover {
                        confirmed: 1,
                        frame: 2
                    }
                ));
                if persistent {
                    session.log.back_mut().unwrap().1 = proof;
                }
                session.send_sync(&mut retry).unwrap();
                let result = read_message::<Request>(&mut retry);
                if persistent {
                    assert!(disconnected(&result.err().unwrap()));
                } else {
                    assert!(matches!(result.unwrap(), Request::Done { confirmed: 2 }));
                }
                assert_eq!(session.game.host.sequence(7), Some(1));
                assert_eq!(
                    session
                        .game
                        .world
                        .country("BBB")
                        .unwrap()
                        .finances
                        .loans()
                        .len(),
                    1
                );
            });
            let result = join(
                test_game(),
                address,
                false,
                BTreeMap::from([(1, vec![loan()])]),
                None,
            );
            server.join().unwrap();
            if persistent {
                let error = result.unwrap_err().to_string();
                assert!(error.contains("第 2 帧失步：military"), "{error}");
                assert!(
                    error.contains("从第 1 帧确认点恢复后再次失步，停止加入"),
                    "{error}"
                );
            } else {
                result.unwrap();
            }
        }
    }
}
