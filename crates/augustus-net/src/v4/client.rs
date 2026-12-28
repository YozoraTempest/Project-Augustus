// SPDX-License-Identifier: GPL-3.0-only

//! Read-only replica. The opening bookmark never contains a server save.
//! Only expose the shadow to the UI after the first baseline commits.
use super::{
    V4Link,
    codec::{self, MAX_BASELINE, MAX_FRAME, WireDictionary},
    invalid,
    wire::*,
};
use crate::{
    identity::Reject,
    lobby::{Action, ChatLine},
};
use augustus_core::{
    Command, GameDate, MonthlyBudget, World, WorldChangeLog,
    lockstep::{PeerId, Proposal, StateFingerprint, content_fingerprint},
    sync::*,
};
use std::{
    collections::BTreeMap,
    io::{self, Result},
};

pub struct QueryReply {
    pub request_id: u64,
    pub world_revision: u64,
    pub payload: Vec<u8>,
}
#[derive(Default)]
pub struct Poll {
    pub dirty: WorldChangeLog,
    pub events: Vec<SyncEvent>,
    pub receipts: Vec<CommandReceipt>,
    pub query_replies: Vec<QueryReply>,
    pub chat: Vec<ChatLine>,
    pub rejected: Vec<Reject>,
    pub room_changed: bool,
    pub disconnected: bool,
    pub baselines: usize,
    pub deltas: usize,
}
struct Assembly {
    tick: u64,
    clock: ClockState,
    total: usize,
    data: Vec<u8>,
}
/// 仅包含由本地开局生成的只读数据。断线后不能复用旧席位、影子世界或未确认命令。
pub struct ClientOpening {
    world: World,
    dict: WireDictionary,
    content: StateFingerprint,
}

impl ClientOpening {
    fn new(world: World) -> Result<Self> {
        let dict = WireDictionary::new(&world)?;
        let content = content_fingerprint(&world).map_err(io::Error::other)?;
        Ok(Self {
            world,
            dict,
            content,
        })
    }

    pub fn connect(
        self,
        link: V4Link,
        manifest: RulesManifest,
        local: &crate::lobby::RoomRules,
    ) -> crate::Result<ShadowClient> {
        manifest.rules.check(local)?;
        let mut client = ShadowClient::from_opening(self, link);
        client.negotiated_revision = Some(manifest.scenario_rev);
        client.link.send(Message::RulesReady(manifest))?;
        Ok(client)
    }
}

pub struct ShadowClient {
    opening: ClientOpening,
    pub negotiated_revision: Option<u64>,
    shadow: Option<World>,
    link: V4Link,
    assembly: Option<Assembly>,
    pub peer: Option<PeerId>,
    pub state: Option<RoomState>,
    pub token: Option<Token>,
    pub last_event_seq: u64,
    generation: u64,
    sequence: u64,
    pub server_tick: u64,
    pub date: Option<GameDate>,
    pub clock: ClockState,
    pub monthly_power: Option<[i64; 3]>,
    pub authoritative_budget: Option<MonthlyBudget>,
    pub pending_option_masks: BTreeMap<u64, u32>,
    pub target: Option<SeatSyncTarget>,
}
impl ShadowClient {
    /// Negotiate on the same unaffiliated link that will carry Hello or Resume.
    pub fn request_rules(link: &V4Link, access: RulesAccess) -> Result<()> {
        link.send(Message::RulesRequest {
            versions: Versions::default(),
            access,
        })
    }
    pub fn poll_rules(link: &V4Link) -> crate::Result<Option<RulesManifest>> {
        match link.poll()? {
            None => Ok(None),
            Some(Frame::Control(m)) => match *m {
                Message::RulesManifest(manifest) => {
                    manifest.rules.validate()?;
                    Ok(Some(manifest))
                }
                Message::Reject(error) => Err(error.into()),
                _ => Err(invalid().into()),
            },
            _ => Err(invalid().into()),
        }
    }
    pub fn fetch_rules(
        link: &V4Link,
        access: RulesAccess,
        mut drive: impl FnMut() -> crate::Result<()>,
    ) -> crate::Result<RulesManifest> {
        use std::time::{Duration, Instant};
        Self::request_rules(link, access)?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            drive()?;
            if let Some(manifest) = Self::poll_rules(link)? {
                return Ok(manifest);
            }
            if Instant::now() >= deadline {
                return Err("rules_timeout".into());
            }
            std::thread::park_timeout(Duration::from_millis(2));
        }
    }
    pub fn with_rules(
        opening: World,
        link: V4Link,
        manifest: RulesManifest,
        local: &crate::lobby::RoomRules,
    ) -> crate::Result<Self> {
        ClientOpening::new(opening)?.connect(link, manifest, local)
    }

    pub fn into_opening(self) -> ClientOpening {
        self.opening
    }

    pub fn new(opening: World, link: V4Link) -> Result<Self> {
        Ok(Self::from_opening(ClientOpening::new(opening)?, link))
    }

    fn from_opening(opening: ClientOpening, link: V4Link) -> Self {
        Self {
            opening,
            negotiated_revision: None,
            shadow: None,
            link,
            assembly: None,
            peer: None,
            state: None,
            token: None,
            last_event_seq: 0,
            generation: 0,
            sequence: 0,
            server_tick: 0,
            date: None,
            clock: ClockState::default(),
            monthly_power: None,
            authoritative_budget: None,
            pending_option_masks: BTreeMap::new(),
            target: None,
        }
    }
    pub fn shadow(&self) -> Option<&World> {
        self.shadow.as_ref()
    }
    pub fn progress(&self) -> Option<(usize, usize)> {
        self.assembly.as_ref().map(|a| (a.data.len(), a.total))
    }
    pub fn hello(&self, h: Hello) -> Result<()> {
        self.link.send(Message::Hello(h))
    }
    pub fn resume(&mut self, token: Token, last_event_seq: u64) -> Result<()> {
        self.monthly_power = None;
        self.last_event_seq = last_event_seq;
        self.link.send(Message::Resume {
            versions: Versions::default(),
            token,
            last_event_seq,
            content: self.opening.content.clone(),
        })
    }
    /// Replace the immutable bookmark when the lobby changes scenario.
    pub fn loaded(&mut self, opening: World) -> Result<()> {
        if self.generation != 0 {
            return Err(invalid());
        }
        let scenario = &self.state.as_ref().ok_or_else(invalid)?.lobby.scenario;
        let content = content_fingerprint(&opening).map_err(io::Error::other)?;
        if !scenario.content.diff_domains(&content).is_empty() {
            return Err(io::Error::other("content_mismatch"));
        }
        self.opening = ClientOpening {
            dict: WireDictionary::new(&opening)?,
            world: opening,
            content: content.clone(),
        };
        self.action(Action::Loaded {
            scenario_rev: scenario.scenario_rev,
            content,
        })
    }
    pub fn action(&self, action: Action) -> Result<()> {
        self.link.send(Message::LobbyAction {
            rev: self.state.as_ref().ok_or_else(invalid)?.lobby.rev,
            action,
        })
    }
    pub fn send_command(&mut self, command: Command) -> Result<u64> {
        let peer = self.peer.ok_or_else(invalid)?;
        let seat = self
            .state
            .as_ref()
            .and_then(|s| s.lobby.members.get(&peer))
            .filter(|m| {
                m.country.as_deref() == Some(command.actor_country())
                    && m.status != crate::lobby::Status::Ai
            })
            .and_then(|m| m.seat)
            .ok_or_else(invalid)?;
        if self.shadow.is_none() {
            return Err(invalid());
        }
        let sequence = self.sequence.checked_add(1).ok_or_else(invalid)?;
        self.link.send(Message::SubmitCommand(Proposal {
            generation: self.generation,
            seat,
            sequence,
            command,
        }))?;
        self.sequence = sequence;
        Ok(sequence)
    }
    pub fn send_control(&self, c: Control) -> Result<()> {
        self.link.send(Message::Control(c))
    }
    pub fn send_chat(&self, text: String) -> Result<()> {
        self.action(Action::Chat(text))
    }
    pub fn send_query(&self, request_id: u64, payload: Vec<u8>) -> Result<()> {
        self.link.send(Message::QueryRequest(QueryRequestPayload {
            request_id,
            payload,
        }))
    }
    pub fn finish(self) {
        self.link.finish()
    }
    fn applied(
        &mut self,
        tick: u64,
        clock: ClockState,
        d: AuthoritativeDelta,
        base: bool,
        out: &mut Poll,
    ) -> Result<()> {
        self.server_tick = tick;
        self.clock = clock;
        self.date = Some(d.date);
        self.monthly_power = d.updated_monthly_power(self.monthly_power, base);
        self.target = Some(d.target);
        if base || d.budget.is_some() {
            self.authoritative_budget = d.budget;
        }
        if base || d.lists.pending_events.is_some() {
            self.pending_option_masks = d
                .lists
                .pending_events
                .unwrap_or_default()
                .into_iter()
                .map(|p| (p.event.instance_id, p.legal_option_mask))
                .collect();
        }
        for e in d.events {
            if e.seq > self.last_event_seq {
                self.last_event_seq = e.seq;
                out.events.push(e);
            }
        }
        self.link.send(if base {
            Message::SyncAck(tick)
        } else {
            Message::DeltaAck(tick)
        })
    }
    pub fn poll(&mut self) -> Result<Poll> {
        let mut out = Poll::default();
        for _ in 0..128 {
            let frame = match self.link.poll() {
                Ok(Some(f)) => f,
                Ok(None) => break,
                Err(_) => {
                    out.disconnected = true;
                    break;
                }
            };
            match frame {
                Frame::Control(m) => match *m {
                    Message::Welcome { peer, token } | Message::Resumed { peer, token } => {
                        self.peer = Some(peer);
                        self.token = Some(token);
                    }
                    Message::Launch {
                        generation,
                        sequence,
                    } => {
                        self.generation = generation;
                        self.sequence = sequence;
                    }
                    Message::LobbyState(s) => {
                        if self
                            .peer
                            .and_then(|id| s.lobby.members.get(&id))
                            .is_none_or(|m| {
                                m.role != crate::lobby::Role::Human
                                    || !matches!(
                                        m.status,
                                        crate::lobby::Status::Connected
                                            | crate::lobby::Status::Syncing
                                    )
                            })
                        {
                            self.monthly_power = None;
                        }
                        self.state = Some(*s);
                        out.room_changed = true;
                    }
                    Message::Reject(r) => out.rejected.push(r),
                    Message::CommandReceipt(r) => out.receipts.push(r),
                    Message::ChatLine(line) => out.chat.push(line),
                    Message::Done => {
                        out.disconnected = true;
                        break;
                    }
                    _ => return Err(invalid()),
                },
                Frame::QueryBlob {
                    request_id,
                    world_revision,
                    data,
                } => out.query_replies.push(QueryReply {
                    request_id,
                    world_revision,
                    payload: codec::expand(&data, MAX_FRAME)?,
                }),
                Frame::BaselineChunk(part) => match part {
                    BaselineChunk::Begin {
                        server_tick,
                        clock,
                        total,
                    } if self.assembly.is_none() && total <= MAX_BASELINE => {
                        self.assembly = Some(Assembly {
                            tick: server_tick,
                            clock,
                            total,
                            data: vec![],
                        })
                    }
                    BaselineChunk::Chunk(data) => {
                        let a = self.assembly.as_mut().ok_or_else(invalid)?;
                        if a.data.len() + data.len() > a.total {
                            return Err(invalid());
                        }
                        a.data.extend(data);
                    }
                    BaselineChunk::End => {
                        let a = self.assembly.take().ok_or_else(invalid)?;
                        if a.data.len() != a.total {
                            return Err(invalid());
                        }
                        let b = codec::decode_baseline(&self.opening.dict, &a.data)?;
                        let shadow = self
                            .shadow
                            .get_or_insert_with(|| self.opening.world.clone());
                        shadow
                            .apply_authoritative_baseline(&self.opening.world, &b)
                            .map_err(|_| invalid())?;
                        self.applied(a.tick, a.clock, b.initial, true, &mut out)?;
                        out.baselines += 1;
                    }
                    _ => return Err(invalid()),
                },
                Frame::StateDelta {
                    server_tick,
                    clock,
                    data,
                } => {
                    if server_tick <= self.server_tick || self.assembly.is_some() {
                        return Err(invalid());
                    }
                    let d = codec::decode_delta(&self.opening.dict, &data)?;
                    if self.target.as_ref() != Some(&d.target) {
                        return Err(invalid());
                    }
                    self.shadow
                        .as_mut()
                        .ok_or_else(invalid)?
                        .apply_authoritative_patch(&self.opening.world, &d)
                        .map_err(|_| invalid())?;
                    self.applied(server_tick, clock, d, false, &mut out)?;
                    out.deltas += 1;
                }
            }
        }
        if out.disconnected {
            self.monthly_power = None;
        }
        if let Some(w) = &mut self.shadow {
            out.dirty = w.take_change_log();
        }
        Ok(out)
    }
}
