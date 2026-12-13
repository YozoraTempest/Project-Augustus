// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    identity::{Identity, Reject},
    lobby::{Action, ChatLine, LobbyState, Role},
    proof::{Divergence, Proof},
    transport::{Input, Rejection, Verification},
};
use augustus_core::{
    SAVE_SCHEMA_VERSION,
    lockstep::{
        Control, PROTOCOL_VERSION, PeerId, RANDOM_VERSION, RULES_VERSION, SealedFrame,
        StateFingerprint,
    },
};
use serde::{Deserialize, Serialize};
pub const TCP_PROTOCOL_VERSION: u32 = 3;
pub const MAX_MESSAGE: usize = 64 << 20;
pub const CHUNK: usize = 256 << 10;
pub const MAX_CHECKPOINT: usize = 256 << 20;
/// Connection-private bearer credential. Never include it in a roster or a trace.
pub type Token = [u8; 32];
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Plan,
    Realtime,
}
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
            transport: TCP_PROTOCOL_VERSION,
            protocol: PROTOCOL_VERSION,
            rules: RULES_VERSION,
            rng: RANDOM_VERSION,
            schema: SAVE_SCHEMA_VERSION,
        }
    }
}
#[derive(Serialize, Deserialize)]
pub struct Hello {
    #[serde(flatten)]
    pub versions: Versions,
    pub capabilities: Vec<Mode>,
    pub nickname: String,
    pub password: Option<String>,
    pub role: Role,
    pub content: StateFingerprint,
}
#[derive(Serialize, Deserialize)]
pub struct Launch {
    pub rev: u64,
    pub identity: Identity,
    pub verification: Verification,
    pub base: u64,
    pub base_state: StateFingerprint,
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub struct Context {
    pub room_id: u64,
    pub connection: u64,
    pub generation: u64,
}
#[derive(Serialize, Deserialize)]
pub struct Packet {
    #[serde(flatten)]
    pub context: Context,
    pub kind: Message,
}
#[derive(Serialize, Deserialize)]
pub enum Message {
    Hello(Hello),
    Resume {
        transport: u32,
        peer: PeerId,
        token: Token,
        confirmed: u64,
        content: StateFingerprint,
    },
    Welcome {
        peer: PeerId,
        resume_token: Token,
        mode: Mode,
        state: LobbyState,
    },
    Resumed(Token),
    Lobby {
        rev: u64,
        action: Action,
    },
    LobbyState(LobbyState),
    ChatLine(ChatLine),
    Launch(Box<Launch>),
    LaunchAck,
    AbortLaunch(Vec<PeerId>),
    Start,
    PlanTurn(u64),
    Batch {
        turn: u64,
        inputs: Vec<Input>,
    },
    Proposal(Input),
    Control(Control),
    Kick(PeerId),
    Rejected(Vec<Rejection>),
    Reject(Reject),
    Frame {
        sealed: SealedFrame,
        proof: Proof,
    },
    Ack {
        through: u64,
        last_verified: u64,
    },
    Recover {
        confirmed: u64,
    },
    Begin {
        total: usize,
        base: u64,
        through: u64,
    },
    Chunk {
        index: usize,
        data: String,
    },
    End,
    Tail {
        through: u64,
    },
    Current {
        through: u64,
        state: StateFingerprint,
        done: bool,
    },
    SyncAck(u64),
    OosReport {
        frame: u64,
        actual: Proof,
    },
    OosNotice(Divergence),
    Ping(u64),
    Pong(u64),
    Done,
}
