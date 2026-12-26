// SPDX-License-Identifier: GPL-3.0-only
use crate::identity::Reject;
use augustus_core::{
    GameDate,
    lockstep::{PeerId, Seat, SeatId, SeatRoster, StateFingerprint},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};
pub const HOST: PeerId = 1;
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum HostKind {
    #[default]
    Listen,
    Dedicated,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Role {
    Human,
    Observer,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Source {
    History,
    CleanSave,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Scenario {
    pub source: Source,
    pub date: GameDate,
    pub bookmark: Option<String>,
    pub ai: bool,
    pub content_hint: String,
    pub scenario_rev: u64,
    pub content: StateFingerprint,
    pub countries: Vec<String>,
}
/// Portable identifiers only. Absolute mod descriptors remain local to the installer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomRules {
    pub dlcs: Vec<String>,
    pub mods: Vec<String>,
    pub scripts: bool,
}
impl Default for RoomRules {
    fn default() -> Self {
        Self {
            dlcs: vec![],
            mods: vec![],
            scripts: true,
        }
    }
}
impl RoomRules {
    pub fn validate(&self) -> Result<(), Reject> {
        if !self.scripts && !self.dlcs.is_empty() {
            return Err(reject("scripts_disabled"));
        }
        for ids in [&self.dlcs, &self.mods] {
            let mut seen = std::collections::BTreeSet::new();
            for id in ids {
                if id.contains([':', '\\'])
                    || id.chars().any(char::is_control)
                    || id.split('/').any(|part| matches!(part, "" | "." | ".."))
                    || !seen.insert(id)
                {
                    return Err(reject("invalid_rule_id"));
                }
            }
        }
        Ok(())
    }
    pub fn check(&self, local: &Self) -> Result<(), Reject> {
        if self.scripts != local.scripts {
            return Err(reject("scripts_mismatch"));
        }
        if self != local {
            return Err(reject("layer_order_mismatch"));
        }
        Ok(())
    }
}
/// Network save metadata lives alongside the unchanged core save envelope.
/// Keep integer-keyed game maps out of serde's flattened *deserializer*.
#[derive(Serialize)]
pub struct RoomSave {
    #[serde(flatten)]
    pub envelope: augustus_core::SaveEnvelope,
    #[serde(flatten)]
    pub selection: RoomSelection,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct RoomSelection {
    #[serde(default)]
    pub manual_opening_date: bool,
    #[serde(default)]
    pub opening_bookmark: String,
    #[serde(default)]
    pub active_mods: Vec<String>,
    pub room_rules: Option<RoomRules>,
}
impl RoomSelection {
    pub fn rules(&self) -> Result<RoomRules, Reject> {
        let rules = self.room_rules.clone().unwrap_or_else(|| RoomRules {
            mods: self.active_mods.clone(),
            ..Default::default()
        });
        rules.validate()?;
        if rules.mods != self.active_mods {
            return Err(reject("incompatible_save"));
        }
        Ok(rules)
    }
}

impl Scenario {
    /// Keep the existing scenario layout for callers constructing base rooms.
    /// An empty hint is the original scripts-on, no-layers scenario.
    pub fn rules(&self) -> Result<RoomRules, Reject> {
        if self.content_hint.is_empty() {
            return Ok(RoomRules::default());
        }
        let rules: RoomRules =
            serde_json::from_str(&self.content_hint).map_err(|_| reject("invalid_rules"))?;
        rules.validate()?;
        Ok(rules)
    }
    pub fn set_rules(&mut self, rules: &RoomRules) -> Result<(), Reject> {
        rules.validate()?;
        self.content_hint = serde_json::to_string(rules).map_err(|_| reject("invalid_rules"))?;
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Member {
    pub peer: PeerId,
    pub nick: String,
    pub role: Role,
    pub seat: Option<SeatId>,
    pub country: Option<String>,
    pub loaded: bool,
    pub ready: bool,
    pub status: Status,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Status {
    Connected,
    Lost,
    Syncing,
    Ai,
    Locked,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Capacity {
    pub humans: usize,
    pub observers: usize,
}
impl Default for Capacity {
    fn default() -> Self {
        Self {
            humans: 32,
            observers: 8,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct LobbyState {
    pub rev: u64,
    pub host: PeerId,
    pub room_name: String,
    pub scenario: Scenario,
    pub capacity: Capacity,
    pub members: BTreeMap<PeerId, Member>,
    pub chat_cursor: u64,
}
#[derive(Serialize, Deserialize)]
pub enum Action {
    Loaded {
        scenario_rev: u64,
        content: StateFingerprint,
    },
    SelectCountry(String),
    Observe,
    Ready(bool),
    SetScenario(Box<Scenario>),
    Kick(PeerId),
    Chat(String),
}
#[derive(Clone, Serialize, Deserialize)]
pub struct ChatLine {
    pub chat_id: u64,
    pub peer: PeerId,
    pub nick: String,
    pub text: String,
    pub generation: u64,
}
pub struct Lobby {
    pub host_kind: HostKind,
    pub limited_ledger: bool,
    pub operator: Option<PeerId>,
    pub state: LobbyState,
    pub history: VecDeque<ChatLine>,
    rate: BTreeMap<PeerId, VecDeque<Instant>>,
    next: PeerId,
}
fn reject(code: &str) -> Reject {
    Reject::new(code, vec![])
}
impl Lobby {
    pub fn new_dedicated(scenario: Scenario, capacity: Capacity, room_name: String) -> Self {
        Self {
            host_kind: HostKind::Dedicated,
            limited_ledger: false,
            operator: None,
            state: LobbyState {
                rev: 0,
                host: HOST,
                room_name,
                scenario,
                capacity,
                members: BTreeMap::new(),
                chat_cursor: 0,
            },
            history: VecDeque::new(),
            rate: BTreeMap::new(),
            next: HOST + 1,
        }
    }
    pub fn elect_operator(&mut self) {
        if self.host_kind == HostKind::Dedicated {
            let eligible = |m: &&Member| {
                m.role == Role::Human && matches!(m.status, Status::Connected | Status::Syncing)
            };
            self.operator = self
                .operator
                .and_then(|id| self.state.members.get(&id))
                .filter(eligible)
                .or_else(|| self.state.members.values().find(eligible))
                .map(|m| m.peer);
        }
    }
    pub fn new(
        scenario: Scenario,
        capacity: Capacity,
        nick: String,
        room_name: String,
    ) -> Result<Self, Reject> {
        let mut lobby = Self {
            host_kind: HostKind::Listen,
            limited_ledger: false,
            operator: Some(HOST),
            state: LobbyState {
                rev: 0,
                host: HOST,
                room_name,
                scenario,
                capacity,
                members: BTreeMap::new(),
                chat_cursor: 0,
            },
            history: VecDeque::new(),
            rate: BTreeMap::new(),
            next: HOST,
        };
        lobby.join(nick, Role::Human)?;
        lobby.state.members.get_mut(&HOST).unwrap().loaded = true;
        Ok(lobby)
    }
    pub(crate) fn space(&self, peer: PeerId, role: Role) -> Result<(), Reject> {
        let cap = self.state.capacity;
        let limit = if role == Role::Human {
            cap.humans
        } else {
            cap.observers
        };
        if self
            .state
            .members
            .values()
            .filter(|m| m.peer != peer && m.role == role)
            .count()
            >= limit
        {
            return Err(Reject::new("room_full", vec![limit.to_string()]));
        }
        Ok(())
    }
    pub fn join(&mut self, nick: String, role: Role) -> Result<PeerId, Reject> {
        let nick = nick.trim().to_owned();
        if !(1..=24).contains(&nick.chars().count())
            || nick.chars().any(char::is_control)
            || self.state.members.values().any(|m| m.nick == nick)
        {
            return Err(reject("invalid_nickname"));
        }
        let peer = self.next;
        self.space(peer, role)?;
        self.next = peer.checked_add(1).ok_or(reject("peer_limit"))?;
        self.state.members.insert(
            peer,
            Member {
                peer,
                nick,
                role,
                seat: None,
                country: None,
                loaded: false,
                ready: false,
                status: Status::Connected,
            },
        );
        self.state.rev += 1;
        self.elect_operator();
        Ok(peer)
    }
    pub fn leave(&mut self, peer: PeerId) {
        if self.state.members.remove(&peer).is_some() {
            self.rate.remove(&peer);
            self.elect_operator();
            self.state.rev += 1;
        }
    }
    pub fn apply(
        &mut self,
        peer: PeerId,
        rev: u64,
        action: Action,
        generation: u64,
    ) -> Result<Option<ChatLine>, Reject> {
        let s = &self.state;
        let member = s.members.get(&peer).ok_or(reject("unknown_peer"))?;
        if let Action::Chat(text) = action {
            let times = self.rate.entry(peer).or_default();
            times.retain(|t| t.elapsed() < Duration::from_secs(1));
            if text.len() > 512 || times.len() >= 5 {
                return Err(reject("chat_limit"));
            }
            times.push_back(Instant::now());
            let line = ChatLine {
                peer,
                nick: member.nick.clone(),
                text,
                generation,
                chat_id: s.chat_cursor + 1,
            };
            self.state.chat_cursor = line.chat_id;
            if self.history.len() == 100 {
                self.history.pop_front();
            }
            self.history.push_back(line.clone());
            return Ok(Some(line));
        }
        if generation != 0 || s.rev != rev {
            return Err(reject("stale_revision"));
        }
        let mut m = member.clone();
        match action {
            Action::Loaded {
                scenario_rev,
                content,
            } => {
                if scenario_rev != s.scenario.scenario_rev {
                    return Err(reject("stale_scenario"));
                }
                let fields = s.scenario.content.diff_domains(&content);
                if !fields.is_empty() {
                    return Err(Reject::new("content_mismatch", fields));
                }
                m.loaded = true;
                m.ready = false;
            }
            Action::SelectCountry(tag) if m.loaded => {
                self.space(peer, Role::Human)?;
                let seat = seat_for(&s.scenario, &tag).ok_or(reject("invalid_country"))?;
                if s.members
                    .values()
                    .any(|v| v.peer != peer && v.seat == Some(seat))
                {
                    return Err(reject("occupied"));
                }
                m.role = Role::Human;
                m.seat = Some(seat);
                m.country = Some(tag);
                m.ready = false;
            }
            Action::Observe if peer != HOST => {
                self.space(peer, Role::Observer)?;
                m.role = Role::Observer;
                m.seat = None;
                m.country = None;
                m.ready = false;
            }
            Action::Ready(value) if m.loaded && (m.role == Role::Observer || m.seat.is_some()) => {
                m.ready = value
            }
            Action::Kick(id) if Some(peer) == self.operator && id != HOST => {
                self.leave(id);
                return Ok(None);
            }
            Action::SetScenario(next) if Some(peer) == self.operator => {
                self.replace_scenario(*next)?;
                return Ok(None);
            }
            _ => return Err(reject("forbidden")),
        }
        self.state.members.insert(peer, m);
        self.elect_operator();
        self.state.rev += 1;
        Ok(None)
    }
    pub(crate) fn replace_scenario(&mut self, mut next: Scenario) -> Result<(), Reject> {
        let current = &self.state.scenario;
        if next.scenario_rev != current.scenario_rev {
            return Err(reject("stale_scenario"));
        }
        let rules = next.rules()?;
        let same_rules = current.rules()? == rules;
        if current.source == Source::CleanSave && !same_rules {
            return Err(reject("save_rules_locked"));
        }
        let same_opening = current.source == next.source
            && current.date == next.date
            && current.bookmark == next.bookmark;
        if same_opening
            && same_rules
            && next.content == current.content
            && next.source == Source::History
        {
            return Err(reject("unchanged_scenario"));
        }
        next.scenario_rev = current
            .scenario_rev
            .checked_add(1)
            .ok_or_else(|| reject("scenario_limit"))?;
        for member in self.state.members.values_mut() {
            member.loaded = member.peer == HOST;
            member.ready = false;
            // A bookmark change starts country selection anew. Rules edits at the
            // same opening retain only countries still playable in the new world.
            member.seat = member
                .country
                .as_ref()
                .filter(|_| same_opening)
                .and_then(|tag| seat_for(&next, tag));
            if member.seat.is_none() {
                member.country = None;
            }
        }
        self.state.scenario = next;
        self.state.rev += 1;
        Ok(())
    }
    pub fn roster(&self) -> Result<SeatRoster, Reject> {
        self.state.roster_for(self.host_kind)
    }
}
impl LobbyState {
    pub fn roster(&self) -> Result<SeatRoster, Reject> {
        self.roster_for(HostKind::Listen)
    }
    pub fn roster_for(&self, kind: HostKind) -> Result<SeatRoster, Reject> {
        if self.host != HOST
            || kind == HostKind::Listen
                && self
                    .members
                    .get(&HOST)
                    .is_none_or(|m| m.role != Role::Human)
        {
            return Err(reject("missing_host"));
        }
        let mut seats = SeatRoster::new();
        for (&id, m) in &self.members {
            if id != m.peer {
                return Err(reject("wrong_peer"));
            }
            if !m.loaded || (!m.ready && m.peer != HOST) {
                return Err(reject("not_ready"));
            }
            if m.role == Role::Human {
                let seat = m.seat.ok_or(reject("missing_seat"))?;
                if seats.contains_key(&seat)
                    || m.country.as_ref().and_then(|s| seat_for(&self.scenario, s)) != Some(seat)
                {
                    return Err(reject("invalid_seat"));
                }
                seats.insert(
                    seat,
                    Seat {
                        country: m.country.clone().ok_or(reject("missing_country"))?,
                        peer: Some(m.peer),
                    },
                );
            }
        }
        Ok(seats)
    }
}
fn seat_for(s: &Scenario, tag: &str) -> Option<SeatId> {
    s.countries
        .iter()
        .position(|t| t == tag)
        .and_then(|i| SeatId::try_from(i + 1).ok())
}
