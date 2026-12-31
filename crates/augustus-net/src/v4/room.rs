// SPDX-License-Identifier: GPL-3.0-only

//! Session owner shared by a listen host and a dedicated server. The embedding
//! driver accepts sockets and loads requested bookmarks from trusted local data.
use super::{
    V4Link,
    coalesce::ClientSyncQueue,
    codec::{self, WireDictionary},
    wire::*,
};
use crate::{
    Result,
    identity::Reject,
    lobby::{Action, HOST, HostKind, Lobby, Role, Scenario, Source, Status},
};
use augustus_core::{
    CasusBelli, Command, EventSink, GameDate, MultiSeatFog, SAVE_SCHEMA_VERSION, SaveEnvelope,
    SeatViewKind, Simulation, World,
    lockstep::{Control as CoreControl, Host, PeerId, content_fingerprint},
    query::{LedgerPolicy, QueryError, QueryRequest, QueryResponse},
    sync::*,
};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

pub type QueryHandler =
    Box<dyn FnMut(&World, &SeatSyncTarget, bool, GameDate, &[u8]) -> Vec<u8> + Send>;
#[derive(Default)]
pub struct RoomOptions {
    pub password: Option<String>,
    pub admin_password: Option<String>,
    pub on_query: Option<QueryHandler>,
}
pub enum LocalUpdate {
    Baseline(Box<AuthoritativeBaseline>),
    Delta(Box<AuthoritativeDelta>),
    Message(Box<Message>),
    /// Resolve the requested bookmark/save on the server before installing it.
    ScenarioRequest(Box<Scenario>),
}
struct Stream {
    target: SeatSyncTarget,
    snapshot: SeatSnapshot,
}
fn view(t: &SeatSyncTarget) -> SeatViewKind {
    match t {
        SeatSyncTarget::Country(s) => SeatViewKind::Country(s.clone()),
        SeatSyncTarget::Observer { .. } => SeatViewKind::Observer,
    }
}
#[derive(Default)]
struct Peer {
    link: Option<V4Link>,
    token: Option<Token>,
    stream: Option<Stream>,
    queue: ClientSyncQueue,
    /// 预审拒绝只消耗网络序号；重连沿用该差值，封帧水位保持连续。
    preflight_denials: u64,
    failed: bool,
}
struct Pending {
    link: V4Link,
    since: Instant,
    requested: Option<u64>,
    ready: bool,
}
pub struct AuthorityRoom {
    pub lobby: Lobby,
    admitted_dlcs: Vec<String>,
    world: World,
    simulation: Simulation,
    dict: WireDictionary,
    host: Option<Host>,
    fog: MultiSeatFog,
    options: RoomOptions,
    peers: BTreeMap<PeerId, Peer>,
    pending: Vec<Pending>,
    local: VecDeque<LocalUpdate>,
}
fn prepare(
    opening: &World,
    s: &Scenario,
    save: Option<SaveEnvelope>,
) -> Result<(World, Simulation, WireDictionary)> {
    let rules = s.rules()?;
    if !rules
        .dlcs
        .iter()
        .all(|id| opening.script_catalog().enabled_dlcs.contains(id))
    {
        return Err("missing_rules".into());
    }
    if !s
        .content
        .diff_domains(&content_fingerprint(opening)?)
        .is_empty()
    {
        return Err("content_mismatch".into());
    }
    let dict = WireDictionary::new(opening)?;
    match (s.source, save) {
        (Source::History, None) => Ok((opening.clone(), Simulation::new(s.date), dict)),
        (Source::CleanSave, Some(e))
            if !e.debug_tainted
                && e.schema_version == SAVE_SCHEMA_VERSION
                && e.module_id == "eu4"
                && e.opening_date == s.date =>
        {
            let r = e.game.restore_with_observer(opening)?;
            if r.world.yesman_enabled() || r.simulation.clock().date() < e.opening_date {
                return Err("incompatible_save".into());
            }
            Ok((r.world, r.simulation, dict))
        }
        _ => Err("invalid_source".into()),
    }
}
fn validate_countries(s: &mut Scenario, opening: &World, world: &World) -> Result<()> {
    if s.content_hint.is_empty() {
        return Ok(());
    }
    // A country may have disappeared or formed since the bookmark. Preserve
    // explicitly restricted seat lists, but rebuild a full lobby from the save.
    if s.source == Source::CleanSave
        && opening
            .country_tags()
            .filter(|tag| opening.is_playable_country(tag))
            .eq(s.countries.iter())
    {
        s.countries = world
            .country_tags()
            .filter(|tag| world.is_playable_country(tag))
            .cloned()
            .collect();
    }
    let mut seen = std::collections::BTreeSet::new();
    if s.countries
        .iter()
        .any(|tag| !world.is_playable_country(tag) || !seen.insert(tag))
    {
        return Err("invalid_country".into());
    }
    Ok(())
}

impl AuthorityRoom {
    pub fn new(
        mut lobby: Lobby,
        opening: &World,
        save: Option<SaveEnvelope>,
        options: RoomOptions,
    ) -> Result<Self> {
        let (world, simulation, dict) = prepare(opening, &lobby.state.scenario, save)?;
        validate_countries(&mut lobby.state.scenario, opening, &world)?;
        let mut peers = BTreeMap::new();
        if lobby.host_kind == HostKind::Listen {
            peers.insert(HOST, Peer::default());
        }
        Ok(Self {
            admitted_dlcs: lobby.state.scenario.rules()?.dlcs,
            lobby,
            world,
            simulation,
            dict,
            host: None,
            fog: MultiSeatFog::default(),
            options,
            peers,
            pending: vec![],
            local: VecDeque::new(),
        })
    }
    pub fn world(&self) -> &World {
        &self.world
    }
    fn query(&self, id: PeerId, req: &QueryRequest) -> Option<QueryResponse> {
        let t = &self.peers.get(&id)?.stream.as_ref()?.target;
        let private_orders = matches!(
            req,
            QueryRequest::Succession { .. }
                | QueryRequest::TributaryInbox
                | QueryRequest::ScriptedActions { .. }
                | QueryRequest::RivalPicker { .. }
                | QueryRequest::Rivalry { .. }
                | QueryRequest::MercenaryOffers { .. }
                | QueryRequest::SubjectUpgrades
                | QueryRequest::PeaceSheet { .. }
                | QueryRequest::PeaceQuote { .. }
        );
        let order_query = private_orders
            || matches!(
                req,
                QueryRequest::DiplomacyTarget { .. } | QueryRequest::MacroDiplomacy { .. }
            );
        let mandate = matches!(req, QueryRequest::MandateDeclaration { .. });
        let commerce = matches!(req, QueryRequest::Commerce(_));
        let private = private_orders
            || mandate
            || req.is_revolution()
            || req.is_administration()
            || commerce
            || matches!(
                req,
                QueryRequest::OwnGreatPower
                    | QueryRequest::FaithResources
                    | QueryRequest::GovernmentMechanics
            )
            || (matches!(t, SeatSyncTarget::Country(_))
                && matches!(
                    req,
                    QueryRequest::LedgerPage { .. } | QueryRequest::TradeOverview
                ))
            || (matches!(t, SeatSyncTarget::Country(_))
                && matches!(req, QueryRequest::Celestial | QueryRequest::Advisors));
        // 保留视野不表示仍控制该国。旁观聚焦也不能借用该国其他玩家的资格。
        let controls = if order_query || private {
            let host = self.host.as_ref()?;
            host.seat_for_peer(id)
                .and_then(|seat| host.seats().get(&seat))
                .is_some_and(|s| matches!(t, SeatSyncTarget::Country(tag) if *tag==s.country))
        } else {
            false
        };
        if private && !controls {
            return Some(QueryResponse::Error(QueryError::NoCountry));
        }
        let vis = &self.fog.seats().get(&view(t))?.states;
        let policy = if self.lobby.limited_ledger {
            LedgerPolicy::Limited
        } else {
            LedgerPolicy::Standard
        };
        let date = self.simulation.clock().date();
        if order_query
            || mandate
            || req.is_revolution()
            || req.is_great_powers()
            || req.is_administration()
            || commerce
            || matches!(
                req,
                QueryRequest::Celestial
                    | QueryRequest::Advisors
                    | QueryRequest::Parliament
                    | QueryRequest::ParliamentSeatQuote { .. }
            )
        {
            // 与命令执行保持一致。房间禁用 AI 时，脚本中的所有国家都视为非 AI。
            let humans = self.lobby.state.scenario.ai.then(|| self.humans());
            let tags = humans
                .as_ref()
                .map(|seats| seats.iter().map(String::as_str).collect::<Vec<_>>());
            return Some(self.world.execute_query_with_humans(
                t,
                vis,
                policy,
                date,
                if order_query && !controls {
                    Some(&[])
                } else {
                    tags.as_deref()
                },
                req,
            ));
        }
        Some(self.world.execute_query(t, vis, policy, date, req))
    }
    pub fn query_local(&self, req: &QueryRequest) -> Option<QueryResponse> {
        self.query(HOST, req)
    }
    pub fn simulation(&self) -> &Simulation {
        &self.simulation
    }
    pub fn tick(&self) -> u64 {
        self.host.as_ref().map_or(0, Host::last_frame)
    }
    /// Change the running dedicated server clock from the embedding process.
    pub fn set_clock(&mut self, paused: bool, speed: u8) -> Result<()> {
        if !self.started() {
            return Err("not_started".into());
        }
        if self.lobby.host_kind != HostKind::Dedicated {
            return Err("forbidden".into());
        }
        if !(1..=5).contains(&speed) {
            return Err("invalid_speed".into());
        }
        self.commit(
            vec![CoreControl::Speed(speed.into()), CoreControl::Pause(paused)],
            false,
        )
    }
    pub fn started(&self) -> bool {
        self.host.is_some()
    }
    pub fn pop_local(&mut self) -> Option<LocalUpdate> {
        self.local.pop_front()
    }
    pub fn attach(&mut self, link: V4Link) {
        self.pending.push(Pending {
            link,
            since: Instant::now(),
            requested: None,
            ready: false,
        });
    }
    pub fn install_scenario(
        &mut self,
        mut s: Scenario,
        opening: &World,
        save: Option<SaveEnvelope>,
    ) -> Result<()> {
        if self.started() {
            return Err("already_started".into());
        }
        let prepared = prepare(opening, &s, save)?;
        validate_countries(&mut s, opening, &prepared.0)?;
        self.lobby.replace_scenario(s)?;
        (self.world, self.simulation, self.dict) = prepared;
        self.states();
        Ok(())
    }
    fn send(&mut self, id: PeerId, m: Message) {
        if id == HOST {
            self.local.push_back(LocalUpdate::Message(Box::new(m)));
        } else if let Some(p) = self.peers.get_mut(&id)
            && let Some(link) = &p.link
        {
            p.failed |= link.send(m).is_err();
        }
    }
    pub fn reject_scenario(&mut self, code: &str) {
        if let Some(id) = self.lobby.operator {
            self.send(id, Message::Reject(Reject::new(code, vec![])));
        }
    }
    /// The listen host and remote members observe the same admission policy.
    pub fn state(&self) -> RoomState {
        RoomState {
            lobby: self.lobby.state.clone(),
            admitted_dlcs: self.admitted_dlcs.clone(),
            host_kind: self.lobby.host_kind,
            operator: self.lobby.operator,
            limited_ledger: self.lobby.limited_ledger,
        }
    }
    fn states(&mut self) {
        let state = self.state();
        for id in self.peers.keys().copied().collect::<Vec<_>>() {
            self.send(id, Message::LobbyState(Box::new(state.clone())))
        }
    }
    fn changed(&mut self) {
        self.lobby.elect_operator();
        self.lobby.state.rev += 1;
        self.states();
    }
    fn negotiate(&self, pending: &mut Pending, message: Message) -> Result<Option<Message>> {
        let scenario = &self.lobby.state.scenario;
        match message {
            Message::RulesRequest { versions, access } if pending.requested.is_none() => {
                if versions != Versions::default() {
                    return Err("version_mismatch".into());
                }
                match access {
                    RulesAccess::Join { password, role } if !self.started() => {
                        if self.options.password != password {
                            return Err("invalid_password".into());
                        }
                        self.lobby.space(0, role)?;
                    }
                    RulesAccess::Resume(token) if self.started() => {
                        if !self
                            .peers
                            .values()
                            .any(|p| p.link.is_none() && p.token == Some(token))
                        {
                            return Err("invalid_token".into());
                        }
                    }
                    _ => return Err("invalid_handshake".into()),
                }
                pending.link.send(Message::RulesManifest(RulesManifest {
                    scenario_rev: scenario.scenario_rev,
                    rules: scenario.rules()?,
                }))?;
                pending.requested = Some(scenario.scenario_rev);
                pending.since = Instant::now();
                Ok(None)
            }
            Message::RulesReady(manifest) if !pending.ready => {
                if pending.requested != Some(manifest.scenario_rev)
                    || manifest.scenario_rev != scenario.scenario_rev
                {
                    return Err("stale_scenario".into());
                }
                scenario.rules()?.check(&manifest.rules)?;
                pending.ready = true;
                Ok(None)
            }
            m @ (Message::Hello(_) | Message::Resume { .. }) => {
                if let Some(rev) = pending.requested {
                    if rev != scenario.scenario_rev {
                        return Err("stale_scenario".into());
                    }
                    if !pending.ready {
                        return Err("rules_required".into());
                    }
                } else if !scenario.content_hint.is_empty() {
                    let versions = match &m {
                        Message::Hello(h) => &h.versions,
                        Message::Resume { versions, .. } => versions,
                        _ => unreachable!(),
                    };
                    if *versions != Versions::default() {
                        return Err("version_mismatch".into());
                    }
                    return Err("rules_required".into());
                }
                Ok(Some(m))
            }
            _ => Err("invalid_handshake".into()),
        }
    }
    fn handshake(&mut self, m: Message, link: &mut Option<V4Link>) -> Result<()> {
        let mut token = [0; 32];
        getrandom::fill(&mut token).map_err(|e| e.to_string())?;
        let content = &self.lobby.state.scenario.content;
        let (id, resume) = match m {
            Message::Hello(h) if !self.started() => {
                if h.versions != Versions::default() {
                    return Err("version_mismatch".into());
                }
                if self.options.password != h.password {
                    return Err("invalid_password".into());
                }
                if !content.diff_domains(&h.content).is_empty() {
                    return Err("content_mismatch".into());
                }
                let id = self.lobby.join(h.nickname, h.role)?;
                if self.lobby.host_kind == HostKind::Dedicated
                    && h.role == Role::Human
                    && h.admin_password.is_some()
                    && h.admin_password == self.options.admin_password
                {
                    self.lobby.operator = Some(id)
                }
                (id, None)
            }
            Message::Resume {
                versions,
                token,
                last_event_seq,
                content: client,
            } if self.started() => {
                if versions != Versions::default() {
                    return Err("version_mismatch".into());
                }
                if !content.diff_domains(&client).is_empty() {
                    return Err("content_mismatch".into());
                }
                let (&id, _) = self
                    .peers
                    .iter()
                    .find(|(_, p)| {
                        p.link.is_none()
                            && p.token == Some(token)
                            && last_event_seq <= p.queue.last_event_seq
                    })
                    .ok_or("invalid_token")?;
                (id, Some(last_event_seq))
            }
            _ => return Err("invalid_handshake".into()),
        };
        // The transfer itself commits a tick. Keep it off the new socket
        // until Launch and the replacement baseline establish its cursor.
        if resume.is_some() {
            self.assign(id, true)?;
        }
        let p = self.peers.entry(id).or_default();
        p.link = link.take();
        p.token = Some(token);
        p.failed = false;
        self.send(
            id,
            if resume.is_some() {
                Message::Resumed { peer: id, token }
            } else {
                Message::Welcome { peer: id, token }
            },
        );
        if resume.is_some() {
            self.launch(id, resume)?;
        }
        self.changed();
        Ok(())
    }
    pub fn start(&mut self) -> Result<()> {
        if self.started() {
            return Err("already_started".into());
        }
        let generation = getrandom::u64().map_err(|e| e.to_string())?.max(1);
        self.host = Some(Host::new(
            &mut self.world,
            generation,
            self.lobby.roster()?,
            self.lobby.state.scenario.ai,
            0,
        )?);
        let scenario = &self.lobby.state.scenario;
        if scenario.source == Source::History && scenario.ai {
            let humans = self.humans();
            let tags = humans.iter().map(String::as_str).collect::<Vec<_>>();
            self.world.initialize_ai_rivals(&tags, scenario.date);
        }
        self.world.take_change_log();
        for id in self.peers.keys().copied().collect::<Vec<_>>() {
            self.launch(id, None)?;
        }
        self.changed();
        Ok(())
    }
    fn launch(&mut self, id: PeerId, resume: Option<u64>) -> Result<()> {
        let host = self.host.as_ref().ok_or("not_started")?;
        let m = &self.lobby.state.members[&id];
        let sequence =
            m.seat.and_then(|s| host.sequence(s)).unwrap_or(0) + self.peers[&id].preflight_denials;
        let target = m
            .country
            .clone()
            .map(SeatSyncTarget::Country)
            .or_else(|| {
                self.peers
                    .get(&id)?
                    .stream
                    .as_ref()
                    .map(|s| s.target.clone())
            })
            .unwrap_or(SeatSyncTarget::Observer { focus: None });
        self.send(
            id,
            Message::Launch {
                generation: host.generation(),
                sequence,
            },
        );
        self.baseline(id, target, resume)
    }
    fn clock(&self) -> ClockState {
        let c = self.simulation.clock();
        ClockState {
            paused: c.is_paused(),
            speed: c.speed().level() as u8,
        }
    }
    fn humans(&self) -> Vec<String> {
        self.host
            .iter()
            .flat_map(|h| h.seats().values())
            .filter(|s| s.peer.is_some())
            .map(|s| s.country.clone())
            .collect()
    }
    fn baseline(&mut self, id: PeerId, target: SeatSyncTarget, resume: Option<u64>) -> Result<()> {
        let key = view(&target);
        self.fog.add_seat(&mut self.world, key.clone());
        let humans = self.humans();
        let (mut b, snapshot) = self.world.extract_seat_baseline_with_policy(
            target.clone(),
            &self.fog.seats()[&key].states,
            SeatFrame {
                date: self.simulation.clock().date(),
                humans: &humans.iter().map(String::as_str).collect::<Vec<_>>(),
                events: &[],
            },
            self.lobby.limited_ledger,
        );
        let tick = self.tick();
        let c = self.clock();
        let p = self.peers.get_mut(&id).ok_or("unknown_peer")?;
        p.queue.begin_baseline(tick, resume, &mut b.initial);
        snapshot.retain_visible_events(&self.world, &mut b.initial.events);
        p.stream = Some(Stream { target, snapshot });
        if id == HOST {
            self.local.push_back(LocalUpdate::Baseline(Box::new(b)))
        } else if let Some(link) = &p.link {
            let data = codec::encode_baseline(&self.dict, &b)?;
            p.failed |= link.baseline(tick, c, data).is_err();
            self.lobby.state.members.get_mut(&id).unwrap().status = Status::Syncing;
        }
        Ok(())
    }
    /// Accrue real elapsed time and advance at most one day. No ACK participates
    /// in the calendar decision, including while a baseline is in transit.
    pub fn advance(&mut self, elapsed: Duration) -> Result<bool> {
        if !self.started() {
            return Ok(false);
        }
        self.simulation.accrue_time(elapsed);
        if !Host::day_due(&self.simulation) {
            return Ok(false);
        }
        self.commit(vec![], true)?;
        Ok(true)
    }
    fn commit(&mut self, controls: Vec<CoreControl>, advance: bool) -> Result<()> {
        let mut sink = EventSink::for_commit();
        let host = self.host.as_mut().ok_or("not_started")?;
        let (_, out) = host.seal(
            &mut self.world,
            &mut self.simulation,
            controls,
            advance,
            &mut sink,
        )?;
        // Receipts bypass state coalescing entirely. TCP orders them even if the
        // next state frame is replaced by a baseline.
        for r in out.receipts {
            let peer = self.host.as_ref().unwrap().seats()[&r.seat]
                .peer
                .ok_or("unseated")?;
            let (moved, result) = match r.result {
                Ok((v, m)) => (m, CommandResult::Applied(v)),
                Err(e) => (
                    false,
                    CommandResult::Rejected {
                        code: e.error_code().to_owned(),
                        detail: e.to_string(),
                    },
                ),
            };
            self.send(
                peer,
                Message::CommandReceipt(CommandReceipt {
                    seat: r.seat,
                    sequence: r.sequence + self.peers[&peer].preflight_denials,
                    moved,
                    result,
                }),
            );
        }
        let mut rebuilt = std::collections::BTreeMap::new();
        for augustus_core::WorldEvent::IdentityChanged(edge) in self.world.take_identity_events() {
            let (old, new) = (edge.old_instance.tag, edge.new_instance.tag);
            // World migration has already moved exploration memory. Retire the old
            // fog cursor before projection tries to refresh its old memory key.
            self.fog
                .remove_seat(&mut self.world, &SeatViewKind::Country(old.clone()));
            if self
                .lobby
                .state
                .members
                .values()
                .any(|m| m.country.as_ref() == Some(&old))
            {
                let choices = &mut self.lobby.state.scenario.countries;
                if let Some(position) = choices.iter().position(|t| t == &old) {
                    if choices.contains(&new) {
                        choices.remove(position);
                    } else {
                        choices[position].clone_from(&new);
                    }
                }
            }
            for (&id, member) in &mut self.lobby.state.members {
                if member.country.as_ref() == Some(&old) {
                    member.country = Some(new.clone());
                    rebuilt.insert(id, SeatSyncTarget::Country(new.clone()));
                } else if let Some(stream) = self.peers.get(&id).and_then(|p| p.stream.as_ref())
                    && matches!(rebuilt.get(&id).unwrap_or(&stream.target),SeatSyncTarget::Observer{focus:Some(t)} if t==&old)
                {
                    rebuilt.insert(
                        id,
                        SeatSyncTarget::Observer {
                            focus: Some(new.clone()),
                        },
                    );
                }
            }
        }
        let log = self.world.take_change_log();
        let sight = self.fog.sync(&mut self.world, &log);
        if !rebuilt.is_empty() {
            self.changed();
            for (&id, target) in &rebuilt {
                if self
                    .peers
                    .get(&id)
                    .is_some_and(|p| id == HOST || p.link.is_some())
                {
                    self.baseline(id, target.clone(), None)?;
                }
            }
        }
        let humans = self.humans();
        let humans: Vec<_> = humans.iter().map(String::as_str).collect();
        let events: Vec<_> = sink.drain().collect();
        let tick = self.tick();
        let clock = self.clock();
        let mut sync = vec![];
        let mut shared = (self.peers.len() > 1).then(codec::PublicTickDelta::default);
        // Projection is read-only except for each independent seat cursor.
        // Overlap it across seats, then encode in peer order for shared records.
        let world = &self.world;
        let date = self.simulation.clock().date();
        let project = |s: &mut Stream| {
            world.extract_seat_delta(
                &mut s.snapshot,
                SeatFrame {
                    date,
                    humans: &humans,
                    events: &events,
                },
                &log,
                sight.get(&view(&s.target)),
            )
        };
        let mut streams: Vec<_> = self
            .peers
            .iter_mut()
            .filter(|(id, _)| !rebuilt.contains_key(*id))
            .filter_map(|(&id, p)| Some((id, p.stream.as_mut()?)))
            .collect();
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8);
        let deltas = std::thread::scope(|scope| {
            let batch = |group: &mut [(PeerId, &mut Stream)]| {
                group
                    .iter_mut()
                    .map(|(id, s)| (*id, project(s)))
                    .collect::<Vec<_>>()
            };
            let width = streams.len().div_ceil(workers).max(1);
            let mut groups = streams.chunks_mut(width);
            let first = groups.next().unwrap_or_default();
            let tasks: Vec<_> = groups.map(|g| scope.spawn(move || batch(g))).collect();
            let mut result = batch(first);
            for t in tasks {
                result.extend(t.join().unwrap());
            }
            result
        });
        for (id, mut d) in deltas {
            let p = self.peers.get_mut(&id).unwrap();
            if !d.visibility.is_empty() || !d.forgotten.is_empty() {
                p.queue
                    .restrict_events(&p.stream.as_ref().unwrap().snapshot, world);
            }
            p.queue.remember(&mut d.events);
            if id == HOST {
                self.local.push_back(LocalUpdate::Delta(Box::new(d)));
            } else if let Some(link) = &p.link {
                match p
                    .queue
                    .push(tick, clock, d, &self.dict, link, shared.as_mut())
                {
                    Ok(true) => sync.push((id, p.stream.as_ref().unwrap().target.clone())),
                    Ok(false) => {}
                    Err(_) => p.failed = true,
                }
            }
        }
        for (id, t) in sync {
            self.baseline(id, t, None)?;
        }
        Ok(())
    }
    fn assign(&mut self, id: PeerId, human: bool) -> Result<()> {
        if let Some(seat) = self
            .lobby
            .state
            .members
            .get(&id)
            .ok_or("unknown_peer")?
            .seat
        {
            self.commit(
                vec![CoreControl::Assign {
                    seat,
                    peer: human.then_some(id),
                }],
                false,
            )?;
        }
        Ok(())
    }
    fn disconnect(&mut self, id: PeerId, kick: bool) -> Result<()> {
        let Some(p) = self.peers.get_mut(&id) else {
            return Ok(());
        };
        if let Some(link) = p.link.take() {
            link.finish();
        }
        if self.started() {
            self.assign(id, false)?;
            if kick {
                self.peers.remove(&id);
            }
            self.lobby.state.members.get_mut(&id).unwrap().status =
                if kick { Status::Locked } else { Status::Lost };
        } else {
            self.peers.remove(&id);
            self.lobby.leave(id);
        }
        self.changed();
        Ok(())
    }
    pub fn finish(self) {
        for p in self.peers.into_values() {
            if let Some(link) = p.link {
                link.finish();
            }
        }
    }
}

impl AuthorityRoom {
    pub fn poll(&mut self) -> Result<()> {
        for mut pending in std::mem::take(&mut self.pending) {
            let timeout = if pending.requested.is_some() { 180 } else { 10 };
            let result = match pending.link.poll() {
                Ok(Some(Frame::Control(m))) => self.negotiate(&mut pending, *m),
                Ok(None) if pending.since.elapsed() < Duration::from_secs(timeout) => Ok(None),
                _ => continue,
            };
            let message = match result {
                Ok(None) => {
                    self.pending.push(pending);
                    continue;
                }
                Ok(Some(message)) => Ok(message),
                Err(error) => Err(error),
            };
            let mut link = Some(pending.link);
            if let Err(e) = message.and_then(|m| self.handshake(m, &mut link))
                && let Some(link) = link
            {
                let r = e
                    .downcast_ref::<Reject>()
                    .cloned()
                    .unwrap_or_else(|| Reject::new(&e.to_string(), vec![]));
                let _ = link.send(Message::Reject(r));
                link.finish();
            }
        }
        for id in self.peers.keys().copied().collect::<Vec<_>>() {
            for _ in 0..32 {
                let Some(p) = self.peers.get(&id) else { break };
                let Some(l) = &p.link else { break };
                if p.failed {
                    self.disconnect(id, false)?;
                    break;
                }
                match l.poll() {
                    Ok(None) => break,
                    Ok(Some(Frame::Control(m))) if !matches!(*m, Message::Done) => {
                        if let Err(e) = self.handle(id, *m) {
                            let r = e
                                .downcast_ref::<Reject>()
                                .cloned()
                                .unwrap_or_else(|| Reject::new(&e.to_string(), vec![]));
                            self.send(id, Message::Reject(r));
                        }
                    }
                    _ => {
                        self.disconnect(id, false)?;
                        break;
                    }
                }
            }
        }
        Ok(())
    }
    pub fn local(&mut self, m: Message) -> Result<()> {
        if self.lobby.host_kind != HostKind::Listen {
            return Err("no_local_seat".into());
        }
        self.handle(HOST, m)
    }
    fn handle(&mut self, id: PeerId, m: Message) -> Result<()> {
        let admin = self.lobby.operator == Some(id);
        let human = self.lobby.state.members[&id].role == Role::Human;
        match m {
            Message::LobbyAction { rev, action } => {
                if !matches!(action, Action::Chat(_))
                    && (self.started() || rev != self.lobby.state.rev)
                {
                    return Err("stale_revision".into());
                }
                match action {
                    Action::Kick(peer) => self.control(id, Control::Kick(peer))?,
                    Action::SetScenario(s) if admin => {
                        let current = &self.lobby.state.scenario;
                        if s.scenario_rev != current.scenario_rev {
                            return Err("stale_scenario".into());
                        }
                        if id != HOST {
                            let mut allowed = current.rules()?;
                            let requested = s.rules()?;
                            if !requested
                                .dlcs
                                .iter()
                                .all(|id| self.admitted_dlcs.contains(id))
                            {
                                return Err("rules_not_admitted".into());
                            }
                            allowed.dlcs = requested.dlcs.clone();
                            allowed.check(&requested)?;
                            if s.source == Source::CleanSave && s.bookmark.is_some() {
                                return Err("forbidden".into());
                            }
                        }
                        self.local.push_back(LocalUpdate::ScenarioRequest(s))
                    }
                    Action::SetScenario(_) => return Err("forbidden".into()),
                    a => {
                        let generation = self.host.as_ref().map_or(0, Host::generation);
                        if let Some(line) = self.lobby.apply(id, rev, a, generation)? {
                            for peer in self.peers.keys().copied().collect::<Vec<_>>() {
                                self.send(peer, Message::ChatLine(line.clone()))
                            }
                        } else {
                            self.states()
                        }
                    }
                }
            }
            Message::Control(c) => self.control(id, c)?,
            Message::SubmitCommand(mut p) if human => {
                let t = &self.peers[&id].stream.as_ref().ok_or("not_started")?.target;
                let SeatSyncTarget::Country(tag) = t else {
                    return Err("forbidden".into());
                };
                let vis = &self.fog.seats().get(&view(t)).ok_or("missing_view")?.states;
                let sequence = p.sequence;
                p.sequence = sequence
                    .checked_sub(self.peers[&id].preflight_denials)
                    .ok_or("forbidden")?;
                if !self.command_visible(tag, vis, &p.command) {
                    self.host
                        .as_ref()
                        .ok_or("not_started")?
                        .check_submission(id, &p)
                        .map_err(|_| "forbidden")?;
                    self.peers.get_mut(&id).unwrap().preflight_denials += 1;
                    self.send(
                        id,
                        Message::CommandReceipt(CommandReceipt {
                            seat: p.seat,
                            sequence,
                            moved: false,
                            result: CommandResult::Rejected {
                                code: "net.denied".into(),
                                detail: String::new(),
                            },
                        }),
                    );
                    return Ok(());
                }
                self.host.as_mut().ok_or("not_started")?.submit(id, p)?;
                self.commit(vec![], false)?;
            }
            Message::QueryRequest(q) => {
                let t = &self.peers[&id].stream.as_ref().ok_or("not_started")?.target;
                let parsed = serde_json::from_slice::<QueryRequest>(&q.payload);
                let bytes = if let Ok(req) = &parsed
                    && (matches!(req,QueryRequest::PeaceQuote{terms,..} if terms.rivalry.is_some())
                        || (req.is_revolution()
                            || matches!(
                                req,
                                QueryRequest::Rivalry { .. } | QueryRequest::MercenaryOffers { .. }
                            )
                            || req.is_great_powers()
                            || req.is_administration()
                            || matches!(req, QueryRequest::Commerce(_)))
                        || matches!(
                            req,
                            QueryRequest::Succession { .. }
                                | QueryRequest::FaithResources
                                | QueryRequest::GovernmentMechanics
                                | QueryRequest::DiplomacyTarget { .. }
                                | QueryRequest::MacroDiplomacy { .. }
                                | QueryRequest::TradeOverview
                                | QueryRequest::LedgerPage { .. }
                        )) {
                    serde_json::to_vec(&self.query(id, req).ok_or("missing_view")?)?
                } else if let Some(f) = self.options.on_query.as_mut() {
                    f(
                        &self.world,
                        t,
                        self.lobby.limited_ledger,
                        self.simulation.clock().date(),
                        &q.payload,
                    )
                } else {
                    let req = parsed?;
                    serde_json::to_vec(&self.query(id, &req).ok_or("missing_view")?)?
                };
                let data = codec::compress(&bytes, codec::MAX_FRAME)?;
                self.peers[&id]
                    .link
                    .as_ref()
                    .ok_or("not_connected")?
                    .send(Frame::QueryBlob {
                        request_id: q.request_id,
                        world_revision: self.tick(),
                        data,
                    })?;
            }
            Message::DeltaAck(tick) | Message::SyncAck(tick) => {
                let sync = matches!(m, Message::SyncAck(_));
                let p = self.peers.get_mut(&id).unwrap();
                if p.queue.ack(
                    tick,
                    sync,
                    &self.dict,
                    p.link.as_ref().ok_or("not_connected")?,
                )? && sync
                {
                    let member = self.lobby.state.members.get_mut(&id).unwrap();
                    if member.status == Status::Syncing {
                        member.status = Status::Connected;
                        self.changed();
                    }
                }
            }
            _ => return Err("forbidden".into()),
        }
        Ok(())
    }
    fn command_visible(&self, actor: &str, vis: &[u8], command: &Command) -> bool {
        let explored = |province: u32| vis.get(province as usize).is_some_and(|&v| v > 0);
        if !self
            .world
            .commerce_order_visible(actor, vis, self.simulation.clock().date(), command)
            || !command
                .rivalry_targets_visible(|tag| self.world.owned_land_provinces(tag).any(explored))
            || !command.administration_targets_visible(|province| {
                explored(province)
                    && self
                        .world
                        .province(province)
                        .is_some_and(|p| p.owner.as_deref() == Some(actor))
            })
        {
            return false;
        }
        match command {
            Command::DynasticAction {
                actor: a, target, ..
            }
            | Command::DiplomaticMission {
                actor: a, target, ..
            } => a == actor && self.world.owned_land_provinces(target).any(explored),
            Command::SetWarTaxes { country, .. } | Command::ChangeChurchAspect { country, .. } => {
                country == actor
            }
            Command::HireMercenary { country, expected } => {
                country == actor
                    && expected.employer == self.world.country_instance(actor)
                    && vis.get(expected.province as usize) == Some(&2)
                    && self
                        .world
                        .province(expected.province)
                        .is_some_and(|p| p.owner.as_deref() == Some(actor))
            }
            Command::AssignAdmiral {
                country,
                fleet: fleet_id,
                admiral,
            } => {
                country == actor
                    && self
                        .world
                        .fleets()
                        .get(fleet_id)
                        .is_some_and(|f| f.country == actor)
                    && admiral.is_none_or(|id| {
                        self.world
                            .generals()
                            .get(&id)
                            .is_some_and(|g| g.is_naval() && g.country == actor)
                    })
            }
            Command::DismissAdmiral { country, admiral } => {
                country == actor
                    && self
                        .world
                        .generals()
                        .get(admiral)
                        .is_some_and(|g| g.is_naval() && g.country == actor)
            }
            Command::RecruitAdmiral { country } => country == actor,
            Command::DeclareWarQuoted {
                defender,
                cb: CasusBelli::TakeMandate { .. },
                call_allies,
                ..
            }
            | Command::DeclareWarWithOptions {
                defender,
                cb: Some(CasusBelli::TakeMandate { .. }),
                call_allies,
                ..
            } => std::iter::once(defender)
                .chain(call_allies)
                .all(|tag| self.world.owned_land_provinces(tag).any(explored)),
            _ => true,
        }
    }
    fn control(&mut self, id: PeerId, c: Control) -> Result<()> {
        let admin = self.lobby.operator == Some(id);
        let human = self.lobby.state.members[&id].role == Role::Human;
        let seated = human
            && self
                .host
                .as_ref()
                .is_some_and(|h| h.seat_for_peer(id).is_some());
        match c {
            Control::Start if admin => self.start()?,
            Control::LimitedLedger(b) if admin && !self.started() => {
                self.lobby.limited_ledger = b;
                self.changed();
            }
            Control::Pause(b) if seated && (b || admin) => {
                self.commit(vec![CoreControl::Pause(b)], false)?
            }
            Control::Speed(n @ 1..=5) if seated && admin => {
                self.commit(vec![CoreControl::Speed(n)], false)?
            }
            Control::Kick(peer) if admin && peer != HOST && peer != id => {
                self.disconnect(peer, true)?
            }
            Control::TakeOver(peer) | Control::Return(peer)
                if admin
                    && peer != HOST
                    && self.started()
                    && self.peers.get(&peer).is_some_and(|p| p.link.is_some())
                    && self.lobby.state.members[&peer].role == Role::Human =>
            {
                let take = matches!(c, Control::TakeOver(_));
                self.assign(peer, !take)?;
                self.lobby.state.members.get_mut(&peer).unwrap().status =
                    if take { Status::Ai } else { Status::Connected };
                self.changed();
            }
            Control::ObserveCountry(focus)
                if !human
                    && self.started()
                    && focus
                        .as_ref()
                        .is_none_or(|s| self.world.country(s).is_some()) =>
            {
                self.baseline(id, SeatSyncTarget::Observer { focus }, None)?;
            }
            Control::Resync if self.started() => {
                let t = self.peers[&id]
                    .stream
                    .as_ref()
                    .ok_or("not_started")?
                    .target
                    .clone();
                self.baseline(id, t, None)?;
            }
            _ => return Err("forbidden".into()),
        }
        Ok(())
    }
}
