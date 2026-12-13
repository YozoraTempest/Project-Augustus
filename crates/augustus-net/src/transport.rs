// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Result,
    identity::{Identity, validate_peers},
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
use std::{collections::BTreeMap, num::NonZeroUsize};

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

/// Application-side results. Never serialized or replayed as notifications.
pub struct Execution {
    pub outcome: augustus_core::lockstep::FrameOutcome,
    pub events: EventSink,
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

    pub(crate) fn submit(&mut self, peer: PeerId, batch: Vec<Input>) -> Vec<Rejection> {
        let mut rejected = Vec::new();
        let mut ordered = batch.into_iter().enumerate().collect::<Vec<_>>();
        ordered.sort_by_key(|(_, cmd)| cmd.number());
        for (input, command) in ordered {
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
        rejected.sort_by_key(|r| r.input);
        rejected
    }

    pub(crate) fn seal(
        &mut self,
        controls: Vec<Control>,
        advance: bool,
        rejected: Vec<Rejection>,
        done: bool,
        verification: Verification,
    ) -> Result<(SealedFrame, Proof, Execution)> {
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
        Ok((frame, proof, Execution { outcome, events }))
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

    pub fn execute(&mut self, sealed: SealedFrame, proof: &Proof) -> Result<Proof> {
        self.execute_with_result(sealed, proof).map(|v| v.0)
    }
    pub(crate) fn execute_with_result(
        &mut self,
        sealed: SealedFrame,
        proof: &Proof,
    ) -> Result<(Proof, Execution)> {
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
        Ok((actual, Execution { outcome, events }))
    }
    pub fn publish(&mut self) {
        self.world
            .track_player_visibility(view(self.replica.seats(), self.peer));
    }
}

use crate::wire::{CHUNK, Context, MAX_CHECKPOINT, MAX_MESSAGE, Message, Packet};
use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
pub(crate) const MAX_INCOMING: usize = 128;
const BUDGET: usize = 16 << 20;
const SMALL: usize = 64 << 10;
const HEARTBEAT: Duration = Duration::from_secs(2);
const TIMEOUT: Duration = Duration::from_secs(10);
type Bytes = Arc<AtomicUsize>;
struct Permit(Bytes, usize);
impl Permit {
    fn reserve(counter: &Bytes, len: usize) -> io::Result<Self> {
        counter
            .fetch_update(Relaxed, Relaxed, |n| (n + len <= BUDGET).then_some(n + len))
            .map_err(|_| io::Error::other("queue_byte_limit"))?;
        Ok(Self(counter.clone(), len))
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Relaxed);
    }
}
pub enum Incoming {
    Packet(Box<Packet>),
    Checkpoint(Context, u64, u64, String),
}
enum Out {
    Data(Vec<u8>, Permit),
    Source(Context, Arc<str>, u64, u64),
    Close,
}
#[derive(Default)]
struct Pulse {
    sent: u64,
    received: u64,
    pong: Option<u64>,
    source: bool,
    progress: (usize, usize),
}
pub type Wake = Arc<dyn Fn() + Send + Sync>;
pub struct Link {
    stream: TcpStream,
    rx: Receiver<(Incoming, Option<Permit>)>,
    tx: SyncSender<Out>,
    bytes: Bytes,
    pulse: Arc<Mutex<Pulse>>,
    failed: Arc<AtomicBool>,
    writer: Option<thread::JoinHandle<()>>,
}
fn invalid() -> io::Error {
    io::Error::other("invalid_packet")
}
fn encode(packet: &Packet) -> io::Result<Vec<u8>> {
    let data = serde_json::to_vec(packet).map_err(|_| invalid())?;
    let limit = match packet.kind {
        Message::Chunk { .. } | Message::Frame { .. } | Message::OosReport { .. } => MAX_MESSAGE,
        _ => SMALL,
    };
    if data.len() > limit {
        return Err(invalid());
    }
    Ok(data)
}
fn write(stream: &mut TcpStream, data: &[u8]) -> io::Result<()> {
    stream.write_all(&(data.len() as u32).to_be_bytes())?;
    stream.write_all(data)
}
fn read(stream: &mut TcpStream, limit: usize) -> io::Result<(Packet, usize)> {
    let mut header = [0; 4];
    stream.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header) as usize;
    if !(1..=limit.min(MAX_MESSAGE)).contains(&len) {
        return Err(invalid());
    }
    let mut data = vec![0; len];
    stream.read_exact(&mut data)?;
    let packet = match serde_json::from_slice::<Packet>(&data) {
        Ok(p) => p,
        Err(_) if len <= SMALL => {
            let legacy: serde_json::Value = serde_json::from_slice(&data).map_err(|_| invalid())?;
            if legacy.get("Hello").is_none() && legacy.get("Rejected").is_none() {
                return Err(invalid());
            }
            Packet {
                context: Context {
                    room_id: 0,
                    connection: 0,
                    generation: 0,
                },
                kind: Message::Reject(crate::identity::Reject::new(
                    "unsupported_transport",
                    vec!["upgrade_to_v3".into()],
                )),
            }
        }
        Err(_) => return Err(invalid()),
    };
    match packet.kind {
        Message::Chunk { .. } if len <= CHUNK * 6 + SMALL => {}
        Message::Frame { .. } | Message::OosReport { .. } => {}
        _ if len > SMALL => return Err(invalid()),
        _ => {}
    }
    Ok((packet, len))
}
fn receive(
    mut stream: TcpStream,
    server: bool,
    tx: SyncSender<(Incoming, Option<Permit>)>,
    pulse: Arc<Mutex<Pulse>>,
    mut before_read: impl FnMut(),
    wake: &Wake,
) -> io::Result<()> {
    let bytes = Bytes::default();
    // A queued checkpoint owns the single transfer slot until polled.
    let checkpoint_slot = Bytes::default();
    let mut transfer = None;
    let mut first = true;
    loop {
        before_read();
        let (packet, len) = read(&mut stream, if first { SMALL } else { BUDGET })?;
        let c = packet.context;
        let item = match packet.kind {
            Message::Ping(n) => {
                pulse.lock().unwrap().pong = Some(n);
                continue;
            }
            Message::Pong(n) => {
                let mut p = pulse.lock().unwrap();
                if n > p.received && n <= p.sent {
                    p.received = n;
                }
                continue;
            }
            Message::Begin {
                total,
                base,
                through,
            } if !server && transfer.is_none() && total <= MAX_CHECKPOINT => {
                let slot = Permit::reserve(&checkpoint_slot, BUDGET)?;
                pulse.lock().unwrap().progress = (0, total);
                transfer = Some((c, base, through, total, 0, String::new(), slot));
                continue;
            }
            Message::Chunk { index, data } if !server => {
                let (ctx, _, _, total, next, buf, _) = transfer.as_mut().ok_or_else(invalid)?;
                if *ctx != c
                    || data.is_empty()
                    || data.len() > CHUNK
                    || index != *next
                    || buf.len() + data.len() > *total
                {
                    return Err(invalid());
                }
                buf.push_str(&data);
                pulse.lock().unwrap().progress = (buf.len(), *total);
                *next += 1;
                continue;
            }
            Message::End if !server => {
                let (ctx, b, t, total, _, buf, slot) = transfer.take().ok_or_else(invalid)?;
                if c != ctx || buf.len() != total {
                    return Err(invalid());
                }
                (Incoming::Checkpoint(c, b, t, buf), Some(slot))
            }
            _ if transfer.is_some() => return Err(invalid()),
            _ => (
                Incoming::Packet(Box::new(packet)),
                Some(Permit::reserve(&bytes, len)?),
            ),
        };
        first = false;
        tx.try_send(item)
            .map_err(|_| io::Error::other("inbound_full"))?;
        wake();
    }
}
fn transmit(
    mut stream: TcpStream,
    rx: Receiver<Out>,
    pulse: Arc<Mutex<Pulse>>,
    failed: Arc<AtomicBool>,
) -> io::Result<()> {
    let mut ping = Instant::now();
    let mut outstanding = std::collections::VecDeque::new();
    let mut source: Option<(Context, Arc<str>, usize, usize)> = None;
    let empty = Context {
        room_id: 0,
        generation: 0,
        connection: 0,
    };
    while !failed.load(Relaxed) {
        let (pong, nonce) = {
            let mut p = pulse.lock().unwrap();
            outstanding.retain(|(nonce, _)| *nonce > p.received);
            if outstanding
                .front()
                .is_some_and(|(_, at): &(u64, Instant)| at.elapsed() >= TIMEOUT)
            {
                return Err(io::Error::other("heartbeat_timeout"));
            }
            let nonce = if ping.elapsed() >= HEARTBEAT {
                ping = Instant::now();
                p.sent += 1;
                outstanding.push_back((p.sent, ping));
                Some(p.sent)
            } else {
                None
            };
            (p.pong.take(), nonce)
        };
        for kind in [pong.map(Message::Pong), nonce.map(Message::Ping)]
            .into_iter()
            .flatten()
        {
            write(
                &mut stream,
                &encode(&Packet {
                    context: empty,
                    kind,
                })?,
            )?
        }
        if let Some((context, data, start, index)) = source.take() {
            let kind = if start == data.len() {
                pulse.lock().unwrap().source = false;
                Message::End
            } else {
                let end = data.floor_char_boundary((start + CHUNK).min(data.len()));
                let chunk = data[start..end].to_owned();
                source = Some((context, data, end, index + 1));
                Message::Chunk { index, data: chunk }
            };
            write(&mut stream, &encode(&Packet { context, kind })?)?;
            if let Some((_, data, end, _)) = &source {
                pulse.lock().unwrap().progress = (*end, data.len());
            }
            continue;
        }
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(Out::Data(bytes, _permit)) => write(&mut stream, &bytes)?,
            Ok(Out::Source(context, data, base, through)) => {
                pulse.lock().unwrap().progress = (0, data.len());
                let kind = Message::Begin {
                    total: data.len(),
                    base,
                    through,
                };
                write(&mut stream, &encode(&Packet { context, kind })?)?;
                source = Some((context, data, 0, 0));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            _ => break,
        }
    }
    Ok(())
}
impl Link {
    /// The listener may be nonblocking on Windows. A connected stream always
    /// uses blocking reads with a deadline, including a partially read header.
    pub fn new(stream: TcpStream, server: bool) -> io::Result<Self> {
        Self::with_reader(stream, server, || {})
    }
    pub fn with_reader(
        stream: TcpStream,
        server: bool,
        before_read: impl FnMut() + Send + 'static,
    ) -> io::Result<Self> {
        Self::with_wake(stream, server, before_read, Arc::new(|| {}))
    }
    pub fn checkpoint_progress(&self) -> (usize, usize) {
        self.pulse.lock().unwrap().progress
    }
    pub fn with_wake(
        stream: TcpStream,
        server: bool,
        before_read: impl FnMut() + Send + 'static,
        wake: Wake,
    ) -> io::Result<Self> {
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let (incoming, rx) = mpsc::sync_channel(MAX_INCOMING);
        let (tx, outgoing) = mpsc::sync_channel(64);
        let pulse = Arc::new(Mutex::new(Pulse::default()));
        let failed = Arc::new(AtomicBool::new(false));
        let (reader, p, f) = (stream.try_clone()?, pulse.clone(), failed.clone());
        thread::spawn(move || {
            let _ = receive(reader, server, incoming, p, before_read, &wake);
            f.store(true, Relaxed);
            wake();
        });
        let (writer, p, f) = (stream.try_clone()?, pulse.clone(), failed.clone());
        let writer = thread::spawn(move || {
            let _ = transmit(writer, outgoing, p, f.clone());
            f.store(true, Relaxed);
        });
        Ok(Self {
            stream,
            rx,
            tx,
            bytes: Bytes::default(),
            pulse,
            failed,
            writer: Some(writer),
        })
    }
    pub fn poll(&self) -> io::Result<Option<Incoming>> {
        match self.rx.try_recv() {
            Ok((v, _)) => Ok(Some(v)),
            Err(TryRecvError::Empty) if !self.failed.load(Relaxed) => Ok(None),
            _ => Err(io::Error::other("lost")),
        }
    }
    fn enqueue(&self, out: Out) -> io::Result<()> {
        self.tx.try_send(out).map_err(|error| {
            self.failed.store(true, Relaxed);
            io::Error::other(match error {
                mpsc::TrySendError::Full(_) => "outbound_full",
                mpsc::TrySendError::Disconnected(_) => "lost",
            })
        })
    }
    pub fn send(&self, context: Context, kind: Message) -> io::Result<()> {
        let data = encode(&Packet { context, kind })?;
        let permit = Permit::reserve(&self.bytes, data.len())
            .inspect_err(|_| self.failed.store(true, Relaxed))?;
        self.enqueue(Out::Data(data, permit))
    }
    pub fn checkpoint(
        &self,
        context: Context,
        data: Arc<str>,
        base: u64,
        through: u64,
    ) -> io::Result<()> {
        let mut p = self.pulse.lock().unwrap();
        if p.source || data.len() > MAX_CHECKPOINT {
            return Err(io::Error::other("checkpoint_limit"));
        }
        p.source = true;
        self.enqueue(Out::Source(context, data, base, through))
    }
    pub fn finish(mut self) {
        let _ = self.tx.send(Out::Close);
        let _ = self.writer.take().unwrap().join();
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}
