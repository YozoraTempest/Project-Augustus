// SPDX-License-Identifier: GPL-3.0-only

use super::{
    codec::{MAX_BASELINE, MAX_FRAME},
    invalid,
};
use crate::{
    identity::Reject,
    lobby::{Action, ChatLine, HostKind, LobbyState, Role, RoomRules},
};
use augustus_core::{
    CommandOutcome, MonarchPowerKind, SAVE_SCHEMA_VERSION,
    lockstep::{
        PROTOCOL_VERSION, PeerId, Proposal, RANDOM_VERSION, RULES_VERSION, SeatId, StateFingerprint,
    },
};
use serde::{Deserialize, Serialize};
use std::io::{Read, Result, Write};

pub const TCP_PROTOCOL_VERSION_V4: u32 = 4;
pub const CHUNK: usize = 256 << 10;
pub type Token = [u8; 32];
#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct Versions {
    transport: u32,
    protocol: u32,
    rules: u32,
    rng: u32,
    schema: u32,
}
impl Default for Versions {
    fn default() -> Self {
        Self {
            transport: TCP_PROTOCOL_VERSION_V4,
            protocol: PROTOCOL_VERSION,
            rules: RULES_VERSION,
            rng: RANDOM_VERSION,
            schema: SAVE_SCHEMA_VERSION,
        }
    }
}
#[derive(Serialize, Deserialize)]
pub struct Hello {
    pub versions: Versions,
    pub nickname: String,
    pub role: Role,
    pub password: Option<String>,
    pub admin_password: Option<String>,
    pub content: StateFingerprint,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct RoomState {
    pub lobby: LobbyState,
    pub admitted_dlcs: Vec<String>,
    pub host_kind: HostKind,
    pub operator: Option<PeerId>,
    pub limited_ledger: bool,
}
#[derive(Serialize, Deserialize)]
pub struct QueryRequestPayload {
    pub request_id: u64,
    pub payload: Vec<u8>,
}
// Core outcomes deliberately have no serialization dependency on the transport.
#[derive(Serialize, Deserialize)]
#[serde(remote = "CommandOutcome")]
enum Outcome {
    Applied,
    IdeaGroupSelected {
        group: String,
    },
    IdeaBought {
        group: String,
        idea: String,
        branch: MonarchPowerKind,
        paid: u32,
    },
    TechnologyAdvanced {
        branch: MonarchPowerKind,
        level: u32,
        paid: u32,
    },
    FleetSplit {
        new_fleet_id: u32,
    },
    ArmySplit {
        new_army_id: u32,
    },
    ArmyReorganized {
        army_id: u32,
        left_army_id: u32,
        changed: bool,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub enum CommandResult {
    Applied(#[serde(with = "Outcome")] CommandOutcome),
    Rejected { code: String, detail: String },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CommandReceipt {
    pub seat: SeatId,
    pub sequence: u64,
    pub moved: bool,
    pub result: CommandResult,
}
#[derive(Serialize, Deserialize)]
pub enum Control {
    Pause(bool),
    Speed(u32),
    ObserveCountry(Option<String>),
    TakeOver(PeerId),
    Return(PeerId),
    Kick(PeerId),
    Resync,
    Start,
    LimitedLedger(bool),
}
#[derive(Serialize, Deserialize)]
pub enum RulesAccess {
    Join {
        password: Option<String>,
        role: Role,
    },
    Resume(Token),
}
#[derive(Clone, Serialize, Deserialize)]
pub struct RulesManifest {
    pub scenario_rev: u64,
    pub rules: RoomRules,
}
#[derive(Serialize, Deserialize)]
pub enum Message {
    RulesRequest {
        versions: Versions,
        access: RulesAccess,
    },
    RulesManifest(RulesManifest),
    RulesReady(RulesManifest),
    Hello(Hello),
    Welcome {
        peer: PeerId,
        token: Token,
    },
    Reject(Reject),
    Resume {
        versions: Versions,
        token: Token,
        last_event_seq: u64,
        content: StateFingerprint,
    },
    Resumed {
        peer: PeerId,
        token: Token,
    },
    LobbyAction {
        rev: u64,
        action: Action,
    },
    LobbyState(Box<RoomState>),
    Launch {
        generation: u64,
        sequence: u64,
    },
    ChatLine(ChatLine),
    SubmitCommand(Proposal),
    CommandReceipt(CommandReceipt),
    Control(Control),
    Ping(u64),
    Pong(u64),
    DeltaAck(u64),
    SyncAck(u64),
    QueryRequest(QueryRequestPayload),
    Done,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct ClockState {
    pub paused: bool,
    pub speed: u8,
}
pub enum BaselineChunk {
    Begin {
        server_tick: u64,
        clock: ClockState,
        total: usize,
    },
    Chunk(Vec<u8>),
    End,
}
pub enum Frame {
    Control(Box<Message>),
    StateDelta {
        server_tick: u64,
        clock: ClockState,
        data: Vec<u8>,
    },
    BaselineChunk(BaselineChunk),
    QueryBlob {
        request_id: u64,
        world_revision: u64,
        data: Vec<u8>,
    },
}
#[repr(u8)]
pub enum FrameTag {
    Control = 0,
    StateDelta = 1,
    BaselineChunk = 2,
    QueryBlob = 3,
}
impl From<Message> for Frame {
    fn from(m: Message) -> Self {
        Self::Control(Box::new(m))
    }
}
fn clock_bytes(c: ClockState) -> [u8; 2] {
    [c.paused as u8, c.speed]
}
fn number<const N: usize>(r: &mut &[u8]) -> Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn clock(r: &mut &[u8]) -> Result<ClockState> {
    let [paused, speed] = number(r)?;
    if paused > 1 || !(1..=5).contains(&speed) {
        return Err(invalid());
    }
    Ok(ClockState {
        paused: paused == 1,
        speed,
    })
}
impl Frame {
    pub fn write(&self, mut out: impl Write) -> Result<()> {
        let mut h = vec![0; 5];
        let data: &[u8] = match self {
            Self::Control(m) => {
                serde_json::to_writer(&mut h, m)?;
                &[]
            }
            Self::StateDelta {
                server_tick,
                clock,
                data,
            } => {
                h[4] = FrameTag::StateDelta as u8;
                h.extend(server_tick.to_be_bytes());
                h.extend(clock_bytes(*clock));
                data
            }
            Self::BaselineChunk(part) => {
                h[4] = FrameTag::BaselineChunk as u8;
                match part {
                    BaselineChunk::Begin {
                        server_tick,
                        clock,
                        total,
                    } if *total <= MAX_BASELINE => {
                        h.push(0);
                        h.extend(server_tick.to_be_bytes());
                        h.extend(clock_bytes(*clock));
                        h.extend((*total as u32).to_be_bytes());
                        &[]
                    }
                    BaselineChunk::Chunk(b) if b.len() <= CHUNK => {
                        h.push(1);
                        b
                    }
                    BaselineChunk::End => {
                        h.push(2);
                        &[]
                    }
                    _ => return Err(invalid()),
                }
            }
            Self::QueryBlob {
                request_id,
                world_revision,
                data,
            } => {
                h[4] = FrameTag::QueryBlob as u8;
                h.extend(request_id.to_be_bytes());
                h.extend(world_revision.to_be_bytes());
                data
            }
        };
        let len = h.len() - 4 + data.len();
        if len > MAX_FRAME {
            return Err(invalid());
        }
        h[..4].copy_from_slice(&(len as u32).to_be_bytes());
        out.write_all(&h)?;
        out.write_all(data)
    }
    pub fn read(mut input: impl Read) -> Result<Self> {
        let mut h = [0; 4];
        input.read_exact(&mut h)?;
        let len = u32::from_be_bytes(h) as usize;
        if !(1..=MAX_FRAME).contains(&len) {
            return Err(invalid());
        }
        let mut bytes = vec![0; len];
        input.read_exact(&mut bytes)?;
        let mut r = &bytes[1..];
        Ok(match bytes[0] {
            0 => Self::Control(serde_json::from_slice(r)?),
            1 => Self::StateDelta {
                server_tick: u64::from_be_bytes(number(&mut r)?),
                clock: clock(&mut r)?,
                data: r.to_vec(),
            },
            2 => Self::BaselineChunk(match number(&mut r)? {
                [0] => {
                    let server_tick = u64::from_be_bytes(number(&mut r)?);
                    let clock = clock(&mut r)?;
                    let total = u32::from_be_bytes(number(&mut r)?) as usize;
                    if !r.is_empty() || total > MAX_BASELINE {
                        return Err(invalid());
                    }
                    BaselineChunk::Begin {
                        server_tick,
                        clock,
                        total,
                    }
                }
                [1] if !r.is_empty() && r.len() <= CHUNK => BaselineChunk::Chunk(r.to_vec()),
                [2] if r.is_empty() => BaselineChunk::End,
                _ => return Err(invalid()),
            }),
            3 => Self::QueryBlob {
                request_id: u64::from_be_bytes(number(&mut r)?),
                world_revision: u64::from_be_bytes(number(&mut r)?),
                data: r.to_vec(),
            },
            _ => return Err(invalid()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use augustus_core::{
        SAVE_SCHEMA_VERSION,
        lockstep::{PROTOCOL_VERSION, RANDOM_VERSION, RULES_VERSION},
    };

    #[test]
    fn default_versions_keep_tcp_and_reject_old_combinations() {
        let versions = Versions::default();
        assert_eq!(TCP_PROTOCOL_VERSION_V4, 4);
        assert_eq!(versions.transport, TCP_PROTOCOL_VERSION_V4);
        assert_eq!(versions.protocol, PROTOCOL_VERSION);
        assert_eq!(versions.rules, RULES_VERSION);
        assert_eq!(versions.rng, RANDOM_VERSION);
        assert_eq!(versions.schema, SAVE_SCHEMA_VERSION);
        let previous = Versions {
            transport: 4,
            protocol: 15,
            rules: 14,
            rng: 1,
            schema: 15,
        };
        for old in [
            Versions {
                protocol: previous.protocol,
                ..versions
            },
            Versions {
                rules: previous.rules,
                ..versions
            },
            Versions {
                schema: previous.schema,
                ..versions
            },
            Versions {
                transport: versions.transport - 1,
                ..versions
            },
            Versions {
                rng: versions.rng - 1,
                ..versions
            },
            previous,
        ] {
            assert!(
                versions
                    != serde_json::from_value::<Versions>(serde_json::to_value(old).unwrap())
                        .unwrap()
            );
        }
    }
}
