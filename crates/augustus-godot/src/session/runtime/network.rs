// SPDX-License-Identifier: GPL-3.0-only
use super::super::network::{prepare, restore};
use super::super::query_cache::Reply;
use super::*;
use augustus_core::lockstep::content_fingerprint;
use augustus_core::{
    MonthlyBudget, SaveEnvelope,
    query::QueryRequest,
    sync::{AuthoritativeDelta, SeatSyncTarget},
};
use augustus_net::{
    Result as NetResult,
    lobby::{Action, Capacity, HOST, Lobby, Role, RoomRules, Scenario, Source, Status},
    relay::{ConnectEndpoint, RelayHost},
    v4::{
        AuthorityRoom, ShadowClient, V4Link,
        link::Wake,
        room::{LocalUpdate, RoomOptions},
        wire::{
            self, Control as Remote, Hello, Message, RoomState, RulesAccess,
            TCP_PROTOCOL_VERSION_V4, Versions,
        },
    },
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    net::TcpListener,
    path::PathBuf,
};

pub(in crate::session) enum Input {
    Action(Action),
    Rules {
        rev: u64,
        rules: RoomRules,
    },
    RetryRules,
    Scenario {
        save: bool,
        value: String,
        bookmark: String,
    },
    Launch,
    Limited(bool),
}
pub(in crate::session) struct Config {
    pub inputs: Receiver<(u64, Input)>,
    pub interactive: bool,
    pub name: String,
    pub game: PathBuf,
    pub profile: Option<PathBuf>,
    pub cache: PathBuf,
    pub endpoint: ConnectEndpoint,
    pub tls_ca: Option<std::path::PathBuf>,
    pub host: bool,
    pub nick: String,
    pub admin_password: String,
    pub password: Option<String>,
    pub country: String,
    pub seats: Vec<String>,
    pub spectator: bool,
    pub save: String,
    pub rules: RoomRules,
    pub bookmark: String,
    pub manual: bool,
}
#[derive(Default)]
pub(in crate::session) struct Notices {
    pub room: Option<Value>,
    pub relay: Option<Value>,
    pub preview: Option<OpeningWorld>,
    pub chat: Vec<Value>,
    pub events: Vec<Value>,
    pub progress: Option<(usize, usize)>,
    pub selection: Option<(bool, String)>,
}
impl Notices {
    pub(super) fn error(&mut self, code: &'static str) {
        self.events.push(
            json!({"code":code,"message":crate::error_text::room_error(code),"terminal":true}),
        )
    }
    fn rule_error(&mut self, reason: &str, terminal: bool) {
        let reason = reason.trim_start_matches("rules: ");
        let reason = match reason.split_whitespace().next() {
            Some("layer_order_mismatch") => {
                "DLC or mod order differs. Check the room rules and retry."
            }
            Some("scripts_disabled" | "scripts_mismatch") => {
                "Scripts are disabled or do not match the room."
            }
            Some("rules_not_admitted") => "The dedicated server has not enabled that DLC.",
            Some("save_rules_locked") => "Rules are locked to this save.",
            Some("incompatible_save") => {
                "This save requires different rules or a different version."
            }
            Some("content_mismatch") => {
                "Local content differs. Check the installed DLC and mods, then retry."
            }
            Some("invalid_scenario") => {
                "The server could not load this scenario. Check the server rules and save."
            }
            _ => reason,
        };
        self.events
            .push(json!({"code":"rules", "message": reason, "terminal":terminal}));
    }
    fn phase(&mut self, phase: &str) {
        self.events.push(json!({"phase":phase}))
    }
    fn notice(&mut self, code: &str) {
        self.events
            .push(json!({"code":code,"message":project(code,&[])}))
    }
}
pub(super) enum RuntimeDriver {
    Local(Box<Host>),
    NetHost(Box<Server>),
    NetClient(Box<Client>),
}
type WriteSave = Box<dyn FnOnce() -> Result<(), String> + Send>;
struct SaveWriter {
    sender: Sender<(i64, WriteSave)>,
    worker: JoinHandle<()>,
}
pub(super) struct Server {
    writer: Option<SaveWriter>,
    room: AuthorityRoom,
    listener: Option<TcpListener>,
    relay: Option<RelayHost>,
    relay_info: Option<(String, String)>,
    shadow: World,
    generation: u64,
    sequence: u64,
    seat: SeatRead,
}
impl Drop for Server {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            drop(writer.sender);
            let _ = writer.worker.join();
        }
    }
}
pub(super) struct Client {
    endpoint: ConnectEndpoint,
    remote: ShadowClient,
    scenario_rev: Option<u64>,
    awaiting_room: bool,
    blocked: Option<u64>,
    resume: Option<(wire::Token, u64)>,
    progress: (usize, usize),
}
#[derive(Default, Clone)]
pub(in crate::session) struct SeatRead {
    pub tick: u64,
    pub budget: Option<Arc<MonthlyBudget>>,
    pub monthly_power: Option<(String, GameDate, [i64; 3])>,
    pub masks: BTreeMap<u64, u32>,
}
pub(super) fn denied() -> CommandFailure {
    ("net.denied".into(), project("net.denied", &[]))
}

struct Order {
    id: i64,
    commands: VecDeque<Command>,
    march: bool,
    moved: Vec<i64>,
    accepted: bool,
    failure: Option<CommandFailure>,
}
#[derive(Default)]
pub(super) struct Pending {
    orders: VecDeque<Order>,
    flight: Option<u64>,
    ready: Vec<(i64, Receipt)>,
}
impl Pending {
    fn resolve(&mut self, result: CommandResult) {
        self.flight = None;
        let Some(order) = self.orders.front_mut() else {
            return;
        };
        let command = order.commands.pop_front();
        let receipt = if order.march {
            match result {
                Ok((_, moved)) => {
                    order.accepted = true;
                    if moved
                        && let Some(
                            Command::MoveArmy { army_id, .. }
                            | Command::AppendArmyWaypoint { army_id, .. },
                        ) = command
                    {
                        order.moved.push(army_id.into())
                    }
                }
                Err(e) => {
                    if order.failure.is_none() || e.0 == "movement.fort_zone" {
                        order.failure = Some(e)
                    }
                }
            }
            if !order.commands.is_empty() {
                return;
            }
            let result = if order.accepted {
                Ok((CommandOutcome::Applied, !order.moved.is_empty()))
            } else {
                Err(order.failure.take().unwrap_or_else(denied))
            };
            Receipt::ArmyMove(
                result,
                std::mem::take(&mut order.moved),
                order.failure.take(),
            )
        } else {
            Receipt::Command(result)
        };
        self.ready.push((order.id, receipt));
        self.orders.pop_front();
    }
    fn cancel(&mut self) {
        while !self.orders.is_empty() {
            self.resolve(Err(denied()))
        }
    }
    fn dispatch(&mut self, driver: &mut RuntimeDriver, player: Option<&str>) {
        while self.flight.is_none() {
            let Some(order) = self.orders.front() else {
                break;
            };
            if let Some(cmd) = order.commands.front()
                && Some(cmd.actor_country()) == player
                && let Ok(key) = driver.propose(cmd.clone())
            {
                self.flight = Some(key);
                break;
            }
            self.resolve(Err(denied()))
        }
    }

    fn receive(&mut self, r: wire::CommandReceipt) {
        if self.flight == Some(r.sequence) {
            self.resolve(match r.result {
                wire::CommandResult::Applied(v) => Ok((v, r.moved)),
                wire::CommandResult::Rejected { code, detail } => Err((code, detail)),
            })
        }
    }
}
pub(in crate::session) enum PlayAction {
    Chat(String),
    Control(Remote),
}
impl Runtime {
    pub(in crate::session) fn shutdown_room_and_join(&mut self) {
        if !self.shutdown_room() {
            super::super::join_job(&mut self.worker);
        }
    }
    pub(in crate::session) fn shutdown_room(&mut self) -> bool {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
            if !worker.is_finished() {
                return false;
            }
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        true
    }

    pub(in crate::session) fn play_action(&self, action: PlayAction) -> bool {
        self.send(
            false,
            Box::new(move |state| {
                let failed = state.driver.send(action).is_err();
                Box::new(move |batch| {
                    if failed {
                        batch.notices.notice("net.denied")
                    }
                })
            }),
        )
    }
    pub(in crate::session) fn query(&self, id: u64, req: QueryRequest) {
        self.send(
            false,
            Box::new(move |s| {
                let reply = match &s.driver {
                    RuntimeDriver::NetHost(h) => {
                        h.room.query_local(&req).map(|r| (id, h.room.tick(), r))
                    }
                    RuntimeDriver::NetClient(c) => {
                        if let Ok(bytes) = serde_json::to_vec(&req) {
                            let _ = c.remote.send_query(id, bytes);
                        }
                        None
                    }
                    _ => None,
                };
                Box::new(move |p| p.query_replies.extend(reply))
            }),
        );
    }
    pub(in crate::session) fn network_save(
        &self,
        id: i64,
        capture: impl FnOnce(&AuthorityRoom, GameDate) -> WriteSave + Send + 'static,
    ) -> bool {
        let published = self.published.clone();
        let stop = self.stop.clone();
        self.send(
            false,
            Box::new(move |state| {
                if let RuntimeDriver::NetHost(server) = &mut state.driver {
                    let write = capture(&server.room, state.world.start_date());
                    let writer = server.writer.get_or_insert_with(|| {
                        let (tx, rx) = mpsc::channel::<(i64, WriteSave)>();
                        let worker = thread::spawn(move || {
                            for (id, write) in rx {
                                if stop.load(Ordering::Acquire) {
                                    break;
                                }
                                let receipt = Receipt::Save(write());
                                if let Ok(mut batch) = published.lock() {
                                    batch.receipts.push((id, receipt))
                                }
                            }
                        });
                        SaveWriter { sender: tx, worker }
                    });
                    if writer.sender.send((id, write)).is_ok() {
                        return Box::new(|_| {});
                    }
                }
                Box::new(move |batch| {
                    batch
                        .receipts
                        .push((id, Receipt::Save(Err(project("net.denied", &[])))))
                })
            }),
        )
    }
    pub(in crate::session) fn orders(&self, id: i64, commands: Vec<Command>, march: bool) -> bool {
        self.send(
            false,
            Box::new(move |s| {
                s.pending.orders.push_back(Order {
                    id,
                    commands: commands.into(),
                    march,
                    moved: vec![],
                    accepted: false,
                    failure: None,
                });
                Box::new(|_| {})
            }),
        )
    }
    pub(in crate::session) fn room(config: Config, world: OpeningWorld) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let published = Arc::new(Mutex::new(Published::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let queued = Arc::new(AtomicBool::new(false));
        let wake: Wake = Arc::new({
            let sender = sender.clone();
            let queued = queued.clone();
            move || {
                if !queued.swap(true, Ordering::AcqRel) {
                    let _ = sender.send(Work {
                        at: Instant::now(),
                        exclude_duration: false,
                        job: Box::new(|_| Box::new(|_| {})),
                    });
                }
            }
        });
        let output = published.clone();
        let cancelled = stop.clone();
        let worker = thread::Builder::new()
            .name("augustus-room".into())
            .spawn(move || {
                let io = Worker {
                    receiver,
                    output: &output,
                    stop: &cancelled,
                    wake,
                    queued,
                };
                let result = io.run(config, world);
                if cancelled.swap(true, Ordering::AcqRel) {
                    return;
                }
                io.publish(|n| {
                    if let Err(e) = result {
                        eprintln!("Room ended: {e}");
                        let code = match e.to_string().split_whitespace().next().unwrap_or_default()
                        {
                            "invalid_nickname" => "net.nickname",
                            "room_full" => "net.full",
                            "save" | "incompatible_save" => "net.save",
                            "version_mismatch" => {
                                return n.rule_error(
                                    "Version mismatch. Update the game before joining.",
                                    true,
                                );
                            }
                            "rules:" => return n.rule_error(&e.to_string(), true),
                            "invalid_country" => "net.country",
                            "invalid_password" => "net.password",
                            "content_mismatch" | "launch_mismatch" => "net.content",
                            _ => "net.connection",
                        };
                        n.error(code)
                    } else {
                        n.error("net.ended")
                    }
                })
            })?;
        Ok(Self {
            sender,
            published,
            stop,
            worker: Some(worker),
        })
    }
}
struct Worker<'a> {
    receiver: Receiver<Work>,
    output: &'a Mutex<Published>,
    stop: &'a AtomicBool,
    wake: Wake,
    queued: Arc<AtomicBool>,
}
impl Worker<'_> {
    fn publish(&self, f: impl FnOnce(&mut Notices)) {
        if let Ok(mut p) = self.output.lock() {
            f(&mut p.notices)
        }
    }
    fn progress(&self, previous: &mut (usize, usize), next: (usize, usize)) {
        if *previous != next {
            *previous = next;
            self.publish(|n| n.progress = Some(next))
        }
    }

    fn room(&self, state: &RoomState, peer: u32, preview: Option<OpeningWorld>) {
        let lobby = &state.lobby;
        let domains: BTreeMap<_, _> = lobby
            .scenario
            .content
            .domains
            .iter()
            .map(|(k, v)| (k, format!("{v:016x}")))
            .collect();
        let summary = lobby
            .scenario
            .content
            .domains
            .values()
            .fold(0u64, |a, v| a.rotate_left(7) ^ v);
        let lost: Vec<_> = lobby
            .members
            .values()
            .filter(|m| m.status == Status::Lost)
            .collect();

        let value = json!({
            "rules": lobby.scenario.rules().ok(), "admitted_dlcs": state.admitted_dlcs,
            "operator": state.operator, "host_kind": state.host_kind,
            "limited_ledger": state.limited_ledger, "ai": lobby.scenario.ai, "lost": lost,
            "launchable": lobby.roster_for(state.host_kind).is_ok(),
            "host": lobby.host, "scenario_rev": lobby.scenario.scenario_rev,
            "bookmark": lobby.scenario.bookmark, "domains": domains,
            "checksum": format!("{summary:016x}")[..8].to_owned(),
            "version": format!("Augustus {} / TCP v{}",env!("CARGO_PKG_VERSION"),TCP_PROTOCOL_VERSION_V4),
            "rev": lobby.rev, "peer": peer, "members": lobby.members, "capacity": lobby.capacity,
            "name": lobby.room_name, "date": lobby.scenario.date.to_string(),
            "source": lobby.scenario.source, "countries": lobby.scenario.countries
        });
        self.publish(|n| {
            if preview.is_some()
                || n.room
                    .as_ref()
                    .is_some_and(|old| old["scenario_rev"] != lobby.scenario.scenario_rev)
            {
                n.preview = preview;
            }
            n.room = Some(value)
        })
    }
    fn chat(&self, last: &mut u64, line: &augustus_net::lobby::ChatLine) {
        if line.chat_id > *last {
            *last = line.chat_id;
            self.publish(|n| n.chat.push(json!(line)))
        }
    }
    fn wait(&self, delay: Duration) -> NetResult<Option<Work>> {
        let work = self.receiver.recv_timeout(delay).ok();
        self.queued.store(false, Ordering::Release);
        if self.stop.load(Ordering::Acquire) {
            return Err("closed".into());
        }
        Ok(work)
    }

    /// No lobby member exists until Hello. Release the pending connection while
    /// the player repairs the installation, then request the current rules again.
    fn await_rules_retry(
        &self,
        config: &Config,
        manifest: wire::RulesManifest,
        message: String,
    ) -> NetResult<()> {
        self.publish(|n| {
            n.events.push(json!({
                "code": "rules_retry", "message": message, "terminal": false,
                "scenario_rev": manifest.scenario_rev, "rules": manifest.rules,
            }))
        });
        while !self.stop.load(Ordering::Acquire) {
            match config.inputs.recv_timeout(Duration::from_millis(50)) {
                Ok((_, Input::RetryRules)) => return Ok(()),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                _ => {}
            }
        }
        Err("closed".into())
    }

    fn connect(
        &self,
        config: &Config,
        opening: &mut OpeningWorld,
        resume: Option<(wire::Token, u64)>,
    ) -> NetResult<ShadowClient> {
        let role = if config.spectator {
            Role::Observer
        } else {
            Role::Human
        };
        let (link, manifest, local) = loop {
            let stream = config.endpoint.connect(config.tls_ca.as_deref())?;
            let link = V4Link::with_wake(stream, false, self.wake.clone())?;
            let access = match resume {
                Some((token, _)) => RulesAccess::Resume(token),
                None => RulesAccess::Join {
                    password: config.password.clone(),
                    role,
                },
            };
            let manifest = ShadowClient::fetch_rules(&link, access, || {
                if self.stop.load(Ordering::Acquire) {
                    return Err("closed".into());
                }
                Ok(())
            })?;
            match prepare(config, &manifest.rules, opening.start_date()) {
                Ok(local) => break (link, manifest, local),
                Err(error) if config.interactive && resume.is_none() => {
                    drop(link);
                    self.await_rules_retry(config, manifest, error.to_string())?;
                }
                Err(error) => return Err(format!("rules: {error}").into()),
            }
        };
        let rules = manifest.rules.clone();
        let mut remote = ShadowClient::with_rules(local.state().clone(), link, manifest, &rules)?;
        if let Some((token, seq)) = resume {
            remote.resume(token, seq)?;
        } else {
            remote.hello(Hello {
                versions: Versions::default(),
                nickname: config.nick.clone(),
                role,
                password: config.password.clone(),
                admin_password: (!config.admin_password.is_empty())
                    .then(|| config.admin_password.clone()),
                content: content_fingerprint(local.state())?,
            })?;
        }
        *opening = local;
        Ok(remote)
    }
    fn run(&self, mut config: Config, mut world: OpeningWorld) -> NetResult<()> {
        let driver = if config.host {
            let save = if config.save.is_empty() {
                world = prepare(&config, &config.rules, world.start_date())
                    .map_err(|e| format!("rules: {e}"))?;
                let catalog = world.bookmark_catalog();
                let selected = if config.manual {
                    None
                } else if config.bookmark.is_empty() {
                    catalog.default_bookmark()
                } else {
                    catalog.resolve_date(&config.bookmark)
                };
                config.bookmark = selected
                    .filter(|b| b.date == world.start_date().to_string())
                    .map(|b| b.name.clone())
                    .unwrap_or_default();
                None
            } else {
                let (next, header, save) = restore(&config, &config.save)
                    .map_err(|e| format!("rules: incompatible_save: {e}"))?;
                world = next;
                config.rules = header.rules()?;
                config.bookmark = header.opening_bookmark;
                config.manual = header.manual_opening_date;
                Some(save)
            };
            let server = Server::new(&config, &world, save)?;
            if let Some((code, uri)) = server.relay_info() {
                let value = json!({"code": code, "uri": uri});
                self.publish(|n| n.relay = Some(value));
            }
            self.room(&server.state(), HOST, Some(world.clone()));
            println!(
                "host-ready {}",
                server.relay_info().map_or_else(
                    || endpoint_label(&config.endpoint),
                    |(code, _)| code.to_owned()
                )
            );
            RuntimeDriver::NetHost(Box::new(server))
        } else {
            let remote = self.connect(&config, &mut world, None)?;
            let client = Client {
                endpoint: config.endpoint.clone(),
                remote,
                resume: None,
                scenario_rev: None,
                awaiting_room: false,
                blocked: None,
                progress: Default::default(),
            };
            if let Some((code, uri)) = client.relay_info() {
                let value = json!({"code": code, "uri": uri});
                self.publish(|n| n.relay = Some(value));
            }
            RuntimeDriver::NetClient(Box::new(client))
        };
        let simulation = Simulation::new(world.start_date());
        let mut state = State {
            world,
            simulation,
            player: None,
            history: None,
            tainted: false,
            suspended: false,
            driver,
            pending: Pending::default(),
            failure: None,
            events: EventSink::for_commit(),
            debug_cursor: 0,
            manual_step: false,
        };

        let mut last = Instant::now();
        let mut playing = false;

        let mut chat = 0;
        loop {
            let work = self.wait(Duration::from_millis(
                if playing && config.host && !state.simulation.clock().is_paused() {
                    2
                } else {
                    20
                },
            ))?;
            if let Some(work) = work {
                let complete = (work.job)(&mut state);
                if let Ok(mut o) = self.output.lock() {
                    complete(&mut o);
                }
            }
            let now = Instant::now();
            let elapsed = now.duration_since(last);
            last = now;
            state
                .pending
                .dispatch(&mut state.driver, state.player.as_deref());
            let frame = match &mut state.driver {
                RuntimeDriver::NetHost(h) => self.poll_host(
                    h,
                    &mut config,
                    &mut state.world,
                    &mut state.pending,
                    elapsed,
                    &mut chat,
                )?,
                RuntimeDriver::NetClient(c) => self.poll_client(
                    c,
                    &config,
                    &mut state.world,
                    &mut state.pending,
                    playing,
                    &mut chat,
                )?,
                RuntimeDriver::Local(_) => unreachable!(),
            };
            let Some(NetworkFrame {
                world,
                seat,
                sim,
                player,
                reset,
                events,
                mut dirty,
            }) = frame
            else {
                continue;
            };
            let before = state.simulation.clock();
            let clock = sim.clock();
            let date_changed = before.date() != clock.date();
            let clock_changed = date_changed
                || before.speed() != clock.speed()
                || before.is_paused() != clock.is_paused();
            let player_changed = state.player != player;
            state.player = player.clone();
            state.simulation = sim.clone();
            if reset {
                dirty.domains = augustus_core::DirtyDomains::ALL;
            }
            let update = Update {
                reset,
                world: Some(world),
                simulation: sim,
                player,
                history: None,
                tainted: false,
                suspended: false,
                at: now,
                dirty,
                control_changed: false,
                player_changed,
                date_changed,
                clock_changed,
                manual_step: false,
                events: events.into_iter().map(|e| (e.date, e.kind)).collect(),
            };
            if let Ok(mut p) = self.output.lock() {
                if reset {
                    if !playing && !config.host {
                        p.notices.phase("CatchingUp");
                    }
                    p.notices.phase("Playing");
                }
                p.seat = Some(seat);
                p.commit(update);
                p.receipts.append(&mut state.pending.ready);
            }
            playing = true;
        }
    }
    fn poll_host(
        &self,
        h: &mut Server,
        config: &mut Config,
        opening: &mut OpeningWorld,
        pending: &mut Pending,
        elapsed: Duration,
        chat: &mut u64,
    ) -> NetResult<Option<NetworkFrame>> {
        let mut reset = false;
        let mut events = vec![];
        if let Some(listener) = &h.listener {
            while let Ok((stream, _)) = listener.accept() {
                if let Ok(link) = V4Link::with_wake(stream, true, self.wake.clone()) {
                    h.room.attach(link)
                }
            }
        }
        if let Some(relay) = &h.relay {
            while let Some(stream) = relay.try_accept()? {
                if let Ok(link) = V4Link::with_wake(stream, true, self.wake.clone()) {
                    h.room.attach(link)
                }
            }
        }
        h.room.poll()?;
        if !h.room.started() {
            while let Ok((rev, input)) = config.inputs.try_recv() {
                if rev != h.room.lobby.state.scenario.scenario_rev || h.room.started() {
                    self.publish(|n| n.notice("net.conflict"));
                    continue;
                }
                if let Err(e) = h.input(input, config, opening, self) {
                    eprintln!("Lobby action: {e}");
                    self.publish(|n| {
                        n.rule_error(&e.to_string(), false);
                        n.phase("Lobby")
                    });
                }
            }
            if !config.interactive
                && h.room
                    .lobby
                    .roster()
                    .is_ok_and(|r| r.len() == config.seats.len())
            {
                h.room.start()?;
            }
            if h.room.started() {
                self.publish(|n| {
                    n.phase("CatchingUp");
                    n.selection = Some((config.manual, config.bookmark.clone()))
                });
                if h.room.lobby.state.scenario.source == Source::History {
                    h.room.local(Message::Control(Remote::Speed(3)))?;
                }
                if !config.interactive {
                    h.room.local(Message::Control(Remote::Pause(false)))?;
                }
            }
        } else {
            h.room.advance(elapsed)?;
        }
        let mut changed = false;
        while let Some(u) = h.room.pop_local() {
            match u {
                LocalUpdate::Message(m) => match *m {
                    Message::Launch {
                        generation,
                        sequence,
                    } => {
                        h.generation = generation;
                        h.sequence = sequence;
                    }
                    Message::LobbyState(r) if r.lobby.rev == h.room.lobby.state.rev => {
                        self.room(&r, HOST, None)
                    }
                    Message::ChatLine(l) => self.chat(chat, &l),
                    Message::CommandReceipt(r) => pending.receive(r),
                    _ => {}
                },
                LocalUpdate::ScenarioRequest(r) => {
                    h.install(config, opening, *r, self)?;
                }
                LocalUpdate::Baseline(b) => {
                    h.shadow.apply_authoritative_baseline(opening.state(), &b)?;
                    reset = true;
                    changed = true;
                    events.extend(h.metadata(b.initial, true));
                }
                LocalUpdate::Delta(d) => {
                    h.shadow.apply_authoritative_patch(opening.state(), &d)?;
                    changed = true;
                    events.extend(h.metadata(*d, false));
                }
            }
        }
        if !changed {
            pending.flush(self);
            return Ok(None);
        }
        let dirty = h.shadow.take_change_log();
        h.seat.tick = h.room.tick();

        Ok(Some(NetworkFrame {
            world: h.shadow.clone(),
            seat: h.seat.clone(),
            sim: h.room.simulation().clone(),
            player: h.room.lobby.state.members[&HOST].country.clone(),
            reset,
            events,
            dirty,
        }))
    }
    fn poll_client(
        &self,
        c: &mut Client,
        config: &Config,
        opening: &mut OpeningWorld,
        pending: &mut Pending,
        playing: bool,
        chat: &mut u64,
    ) -> NetResult<Option<NetworkFrame>> {
        let poll = match c.remote.poll() {
            Ok(out) => out,
            Err(e) if playing => {
                eprintln!("Connection: {e}");
                pending.cancel();
                pending.flush(self);
                c.reconnect(self, config, opening)?;
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        if let Some(r) = poll.rejected.first() {
            if c.remote.peer.is_none() && r.code == "stale_scenario" && !playing {
                c.remote = self.connect(config, opening, None)?;
                return Ok(None);
            }
            if c.remote.peer.is_none() {
                return Err(r.code.clone().into());
            }
            if !config.interactive && !playing && r.code != "stale_revision" {
                return Err(r.code.clone().into());
            }
            if r.code != "stale_revision" || c.awaiting_room {
                if !playing {
                    self.publish(|n| n.phase("Lobby"));
                }

                self.publish(|n| match r.code.as_str() {
                    "layer_order_mismatch"
                    | "scripts_mismatch"
                    | "invalid_scenario"
                    | "rules_not_admitted"
                    | "save_rules_locked" => n.rule_error(&r.code, false),
                    _ => n.notice("net.conflict"),
                });
            }
        }
        for line in poll.chat {
            self.chat(chat, &line);
        }
        for r in poll.receipts {
            pending.receive(r);
        }
        pending.flush(self);
        if !poll.query_replies.is_empty() {
            let replies = poll
                .query_replies
                .into_iter()
                .map(|r| {
                    Ok((
                        r.request_id,
                        r.world_revision,
                        serde_json::from_slice(&r.payload)?,
                    ))
                })
                .collect::<serde_json::Result<Vec<Reply>>>()?;
            if let Ok(mut p) = self.output.lock() {
                p.query_replies.extend(replies);
            }
        }
        self.progress(&mut c.progress, c.remote.progress().unwrap_or_default());
        if poll.disconnected {
            if !playing {
                return Err("disconnected".into());
            }
            pending.cancel();
            pending.flush(self);
            c.reconnect(self, config, opening)?;
            return Ok(None);
        }
        if poll.room_changed || !poll.rejected.is_empty() {
            c.awaiting_room = false;
            c.lobby(config, opening, self)?;
        }
        if c.remote.shadow().is_none() && !playing {
            // Mutations consume a lobby revision. Wait for the next state
            // before sending another action based on that revision.
            while !c.awaiting_room
                && let Ok((rev, input)) = config.inputs.try_recv()
            {
                if c.remote
                    .state
                    .as_ref()
                    .is_none_or(|s| s.lobby.scenario.scenario_rev != rev)
                {
                    self.publish(|n| n.notice("net.conflict"));
                    continue;
                }
                if matches!(input, Input::RetryRules) {
                    c.blocked = None;
                    c.scenario_rev = Some(0);
                    c.lobby(config, opening, self)?;
                    continue;
                }
                c.awaiting_room = matches!(
                    input,
                    Input::Limited(_)
                        | Input::Action(
                            Action::SelectCountry(_)
                                | Action::Observe
                                | Action::Ready(_)
                                | Action::Kick(_)
                        )
                );
                c.input(input)?;
            }
        }
        if poll.baselines == 0 && poll.deltas == 0 {
            return Ok(None);
        }
        let reset = poll.baselines > 0;
        c.resume = None;
        let client = &c.remote;
        let mut sim = Simulation::new(client.date.ok_or("missing_date")?);
        sim.set_speed(GameSpeed::from_level(client.clock.speed.into()).ok_or("invalid_speed")?);
        sim.set_paused(client.clock.paused);
        let player = match &client.target {
            Some(SeatSyncTarget::Country(t)) => Some(t.clone()),
            Some(SeatSyncTarget::Observer { focus }) => focus.clone(),
            None => None,
        };
        let events = poll.events;
        let dirty = poll.dirty;
        let seat = SeatRead {
            tick: client.server_tick,
            budget: client.authoritative_budget.clone().map(Arc::new),
            monthly_power: client
                .monthly_power
                .and_then(|net| Some((player.clone()?, client.date?, net))),
            masks: client.pending_option_masks.clone(),
        };

        Ok(Some(NetworkFrame {
            world: client.shadow().ok_or("missing_shadow")?.clone(),
            seat,
            sim,
            player,
            reset,
            events,
            dirty,
        }))
    }
}
struct NetworkFrame {
    world: World,
    seat: SeatRead,
    // Only the clock is consumed by the session and presentation layer.
    sim: Simulation,
    player: Option<String>,
    reset: bool,
    events: Vec<augustus_core::SimulationEvent>,
    dirty: WorldChangeLog,
}
impl Pending {
    fn flush(&mut self, io: &Worker) {
        if !self.ready.is_empty()
            && let Ok(mut output) = io.output.lock()
        {
            output.receipts.append(&mut self.ready)
        }
    }
}
fn living(world: &OpeningWorld) -> Vec<String> {
    world
        .state()
        .country_tags()
        .filter(|t| world.state().is_playable_country(t))
        .cloned()
        .collect()
}

fn endpoint_label(endpoint: &ConnectEndpoint) -> String {
    let host_port = |host: &str, port: u16| {
        if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        }
    };
    match endpoint {
        ConnectEndpoint::Direct { host, port } => host_port(host, *port),
        ConnectEndpoint::Relay { host, port, .. } => format!("relay://{}", host_port(host, *port)),
    }
}

fn scenario(
    config: &Config,
    rules: &RoomRules,
    bookmark: &str,
    world: &OpeningWorld,
    save: Option<&SaveEnvelope>,
) -> NetResult<Scenario> {
    let mut scenario = Scenario {
        source: if save.is_some() {
            Source::CleanSave
        } else {
            Source::History
        },
        date: world.start_date(),
        bookmark: (!bookmark.is_empty()).then(|| bookmark.to_owned()),
        ai: true,
        content_hint: String::new(),
        scenario_rev: 1,
        content: content_fingerprint(world.state())?,
        countries: if config.interactive {
            living(world)
        } else {
            config.seats.clone()
        },
    };
    scenario.set_rules(rules)?;
    Ok(scenario)
}
impl Server {
    fn new(config: &Config, world: &OpeningWorld, save: Option<SaveEnvelope>) -> NetResult<Self> {
        if !config.interactive
            && (config.seats.first() != Some(&config.country)
                || config.seats.len() > Capacity::default().humans
                || config.seats.iter().enumerate().any(|(i, t)| {
                    config.seats[..i].contains(t)
                        || world.state().owned_land_provinces(t).next().is_none()
                }))
        {
            return Err("invalid_country".into());
        }

        let scenario = scenario(
            config,
            &config.rules,
            &config.bookmark,
            world,
            save.as_ref(),
        )?;
        let mut lobby = Lobby::new(
            scenario,
            Capacity::default(),
            config.nick.clone(),
            if config.name.is_empty() {
                "Augustus".into()
            } else {
                config.name.clone()
            },
        )?;
        if !config.interactive {
            lobby.apply(
                HOST,
                lobby.state.rev,
                Action::SelectCountry(config.country.clone()),
                0,
            )?;
        }

        let room = AuthorityRoom::new(
            lobby,
            world.state(),
            save,
            RoomOptions {
                password: config.password.clone(),
                ..Default::default()
            },
        )?;
        let (listener, relay, relay_info) = match &config.endpoint {
            ConnectEndpoint::Direct { host, port } => {
                let listener = TcpListener::bind((host.as_str(), *port))?;
                listener.set_nonblocking(true)?;
                (Some(listener), None, None)
            }
            ConnectEndpoint::Relay { .. } => {
                let relay = RelayHost::register(config.endpoint.clone(), config.tls_ca.as_deref())?;
                let info = (relay.code().to_owned(), relay.join_uri().to_owned());
                (None, Some(relay), Some(info))
            }
        };
        Ok(Self {
            room,
            listener,
            relay,
            relay_info,
            writer: None,
            shadow: world.state().clone(),
            sequence: 0,
            generation: 0,
            seat: SeatRead::default(),
        })
    }

    fn state(&self) -> RoomState {
        self.room.state()
    }
    fn relay_info(&self) -> Option<&(String, String)> {
        self.relay_info.as_ref()
    }
    fn input(
        &mut self,
        input: Input,
        config: &mut Config,
        world: &mut OpeningWorld,
        io: &Worker,
    ) -> NetResult<()> {
        let m = match input {
            Input::RetryRules => return Err("forbidden".into()),
            Input::Rules { rev, rules } => {
                let mut r = self.room.lobby.state.scenario.clone();
                if r.source == Source::CleanSave {
                    return Err("save_rules_locked".into());
                }
                if rev != r.scenario_rev {
                    return Err("stale_scenario".into());
                }
                r.set_rules(&rules)?;
                return self.install(config, world, r, io);
            }
            Input::Action(action) => Message::LobbyAction {
                rev: self.room.lobby.state.rev,
                action,
            },
            Input::Launch => Message::Control(Remote::Start),
            Input::Limited(b) => Message::Control(Remote::LimitedLedger(b)),
            Input::Scenario {
                save,
                value,
                bookmark,
            } => {
                let mut r = self.room.lobby.state.scenario.clone();
                if save {
                    r.source = Source::CleanSave;
                    r.bookmark = Some(value);
                } else {
                    r.source = Source::History;
                    r.date = serde_json::from_value(json!(value))?;
                    r.bookmark = Some(bookmark);
                }
                return self.install(config, world, r, io);
            }
        };
        self.room.local(m)
    }
    fn install(
        &mut self,
        config: &mut Config,
        world: &mut OpeningWorld,
        r: Scenario,
        io: &Worker,
    ) -> NetResult<()> {
        let (next, rules, manual, bookmark, save) = if r.source == Source::CleanSave {
            let (next, header, save) =
                restore(config, r.bookmark.as_deref().ok_or("incompatible_save")?)?;
            (
                next,
                header.rules()?,
                header.manual_opening_date,
                header.opening_bookmark,
                Some(save),
            )
        } else {
            let rules = r.rules()?;
            let next = prepare(config, &rules, r.date)?;
            let bookmark = r.bookmark.unwrap_or_default();
            (next, rules, bookmark.is_empty(), bookmark, None)
        };
        let mut scenario = scenario(config, &rules, &bookmark, &next, save.as_ref())?;
        scenario.scenario_rev = r.scenario_rev;
        self.room.install_scenario(scenario, next.state(), save)?;
        config.rules = rules;
        config.manual = manual;
        config.bookmark = bookmark;
        *world = next;
        self.shadow = world.state().clone();
        io.room(&self.state(), HOST, Some(world.clone()));
        Ok(())
    }
    fn metadata(
        &mut self,
        d: AuthoritativeDelta,
        base: bool,
    ) -> Vec<augustus_core::SimulationEvent> {
        let previous = self.seat.monthly_power.take().map(|(_, _, values)| values);
        if let SeatSyncTarget::Country(tag) = &d.target
            && let Some(values) = d.updated_monthly_power(previous, base)
        {
            self.seat.monthly_power = Some((tag.clone(), d.date, values));
        }
        if base || d.budget.is_some() {
            self.seat.budget = d.budget.map(Arc::new);
        }
        if base || d.lists.pending_events.is_some() {
            self.seat.masks = d
                .lists
                .pending_events
                .unwrap_or_default()
                .into_iter()
                .map(|p| (p.event.instance_id, p.legal_option_mask))
                .collect();
        }
        d.events
    }
}
impl Client {
    fn lobby(&mut self, config: &Config, world: &mut OpeningWorld, io: &Worker) -> NetResult<()> {
        let c = &mut self.remote;
        let Some(r) = &c.state else { return Ok(()) };
        let id = c.peer.ok_or("missing_peer")?;
        let scenario = &r.lobby.scenario;
        let m = &r.lobby.members[&id];
        let changed = self.scenario_rev != Some(scenario.scenario_rev);
        if self.blocked == Some(scenario.scenario_rev) {
            io.room(r, id, None);
            return Ok(());
        }
        if changed && c.shadow().is_none() {
            let local = if self.scenario_rev.is_none()
                && c.negotiated_revision == Some(scenario.scenario_rev)
                && world.start_date() == scenario.date
                && self.blocked.is_none()
                && !m.loaded
            {
                Ok(world.clone())
            } else {
                prepare(config, &scenario.rules()?, scenario.date)
            };
            let result = local.and_then(|next| {
                if !scenario
                    .content
                    .diff_domains(&content_fingerprint(next.state())?)
                    .is_empty()
                {
                    return Err("content_mismatch".into());
                }
                Ok(next)
            });
            match result {
                Ok(next) => *world = next,
                Err(e) if config.interactive && self.scenario_rev.is_some() => {
                    self.blocked = Some(scenario.scenario_rev);
                    io.room(r, id, None);
                    io.publish(|n| n.rule_error(&e.to_string(), false));
                    return Ok(());
                }
                Err(e) => return Err(format!("rules: {e}").into()),
            }
        }
        self.blocked = None;
        self.scenario_rev = Some(scenario.scenario_rev);
        io.room(r, id, changed.then(|| world.clone()));
        if c.shadow().is_none() {
            if !m.loaded {
                c.loaded(world.state().clone())?;
            } else if !config.interactive && !m.ready {
                if !config.spectator && m.country.is_none() {
                    c.action(Action::SelectCountry(config.country.clone()))?;
                } else {
                    c.action(Action::Ready(true))?;
                }
            }
        }
        Ok(())
    }
    fn input(&self, input: Input) -> NetResult<()> {
        let c = &self.remote;
        match input {
            Input::RetryRules => unreachable!(),
            Input::Rules { rev, rules } => {
                let mut r = c
                    .state
                    .as_ref()
                    .ok_or("missing_room")?
                    .lobby
                    .scenario
                    .clone();
                if rev != r.scenario_rev || r.source == Source::CleanSave {
                    return Ok(());
                }
                r.set_rules(&rules)?;
                c.action(Action::SetScenario(Box::new(r)))?;
            }
            Input::Action(a) => c.action(a)?,
            Input::Launch => c.send_control(Remote::Start)?,
            Input::Limited(b) => c.send_control(Remote::LimitedLedger(b))?,
            Input::Scenario {
                save,
                value,
                bookmark,
            } => {
                let mut r = c
                    .state
                    .as_ref()
                    .ok_or("missing_room")?
                    .lobby
                    .scenario
                    .clone();
                if save {
                    r.source = Source::CleanSave;
                    r.bookmark = None; // Dedicated servers only load their configured save.
                } else {
                    r.source = Source::History;
                    r.date = serde_json::from_value(json!(value))?;
                    r.bookmark = Some(bookmark);
                }
                c.action(Action::SetScenario(Box::new(r)))?;
            }
        }
        Ok(())
    }
    fn reconnect(
        &mut self,
        io: &Worker,
        config: &Config,
        opening: &mut OpeningWorld,
    ) -> NetResult<()> {
        io.publish(|n| n.phase("Reconnecting"));
        if let Some(t) = self.remote.token {
            self.resume = Some((t, self.remote.last_event_seq));
        }
        let (token, seq) = self.resume.ok_or("missing_token")?;
        for _ in 0..30 {
            if io.stop.load(Ordering::Acquire) {
                return Err("closed".into());
            }
            thread::park_timeout(Duration::from_millis(150));
            match io.connect(config, opening, Some((token, seq))) {
                Err(e) if e.to_string().starts_with("rules:") => return Err(e),
                Err(_) => continue,
                Ok(client) => self.remote = client,
            }
            io.publish(|n| n.phase("CatchingUp"));
            return Ok(());
        }
        Err("disconnected".into())
    }
    fn relay_info(&self) -> Option<(String, String)> {
        let ConnectEndpoint::Relay {
            host,
            port,
            code: Some(code),
            tls,
        } = &self.endpoint
        else {
            return None;
        };
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.clone()
        };
        Some((
            code.clone(),
            format!(
                "relay{}://{host}:{port}/{code}",
                if *tls { "s" } else { "" }
            ),
        ))
    }
}
impl RuntimeDriver {
    fn send(&mut self, action: PlayAction) -> NetResult<()> {
        match self {
            Self::NetHost(h) => h.room.local(match action {
                PlayAction::Chat(text) => Message::LobbyAction {
                    rev: h.room.lobby.state.rev,
                    action: Action::Chat(text),
                },
                PlayAction::Control(c) => Message::Control(c),
            }),
            Self::NetClient(c) => {
                match action {
                    PlayAction::Chat(t) => c.remote.send_chat(t)?,
                    PlayAction::Control(a) => c.remote.send_control(a)?,
                }
                Ok(())
            }
            _ => Err("invalid_driver".into()),
        }
    }
    pub(super) fn control(&mut self, c: Control) {
        let _ = self.send(PlayAction::Control(match c {
            Control::Speed(s) => Remote::Speed(s),
            Control::Pause(b) => Remote::Pause(b),
            _ => return,
        }));
    }
    fn propose(&mut self, command: Command) -> NetResult<u64> {
        match self {
            Self::NetClient(c) => Ok(c.remote.send_command(command)?),
            Self::NetHost(h) => {
                let seat = h.room.lobby.state.members[&HOST]
                    .seat
                    .ok_or("missing_seat")?;
                let sequence = h.sequence + 1;
                h.room.local(Message::SubmitCommand(Proposal {
                    generation: h.generation,
                    seat,
                    sequence,
                    command,
                }))?;
                h.sequence = sequence;
                Ok(sequence)
            }
            _ => Err("invalid_driver".into()),
        }
    }
}

#[cfg(test)]
#[path = "../../../../augustus-net/tests/support/rules_installation.rs"]
mod rules_installation;

#[cfg(test)]
mod tests {
    use super::{rules_installation::*, *};
    use std::fs;

    #[test]
    fn listen_rules_prejoin_retries_without_reserving_a_seat() {
        let host = installation();
        let guest = installation();
        let mod_id = "mod/island.mod";
        let install_mod = |game: &Path| {
            fs::create_dir_all(game.join("mod/island")).unwrap();
            fs::write(game.join(mod_id), r#"name="Island" path="mod/island""#).unwrap();
        };
        install_mod(host.path());
        fs::remove_file(guest.path().join(COURT)).unwrap();
        let (actions, inputs) = mpsc::channel();
        let config = Config {
            inputs,
            interactive: true,
            name: "Island".into(),
            game: host.path().into(),
            profile: None,
            cache: host.path().join("cache"),
            endpoint: ConnectEndpoint::Direct {
                host: "127.0.0.1".into(),
                port: 0,
            },
            tls_ca: None,
            host: true,
            nick: "Host".into(),
            admin_password: String::new(),
            password: Some("orchid".into()),
            country: String::new(),
            seats: vec![],
            spectator: false,
            save: String::new(),
            rules: RoomRules {
                dlcs: vec![COURT.into()],
                mods: vec![mod_id.into()],
                scripts: true,
            },
            bookmark: String::new(),
            manual: false,
        };
        let initial = OpeningWorld::load(guest.path()).unwrap();
        let world = prepare(&config, &config.rules, initial.start_date()).unwrap();
        let mut server = Server::new(&config, &world, None).unwrap();
        let initial_admission = server.state().admitted_dlcs;
        let listener = server.listener.as_ref().unwrap();
        let guest_config = Config {
            game: guest.path().into(),
            cache: guest.path().join("cache"),
            endpoint: ConnectEndpoint::Direct {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
            },
            host: false,
            nick: "Guest".into(),
            rules: RoomRules::default(),
            ..config
        };
        let client = Runtime::room(guest_config, initial).unwrap();
        let mut wait = |loaded: bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Ok((socket, _)) = listener.accept() {
                    server.room.attach(V4Link::new(socket, true).unwrap());
                }
                server.room.poll().unwrap();
                if let Some(batch) = client.poll() {
                    for event in batch.notices.events {
                        assert_ne!(event["terminal"], true, "{event}");
                        if event["code"] == "rules_retry" {
                            assert!(!loaded && batch.notices.room.is_none());
                            assert_eq!(server.room.lobby.state.members.len(), 1);
                            return event;
                        }
                    }
                    if let Some(room) = batch.notices.room {
                        assert!(loaded);
                        if room["members"][room["peer"].to_string()]["loaded"] == true {
                            return room;
                        }
                    }
                }
                assert!(Instant::now() < deadline, "waiting for loaded={loaded}");
                thread::yield_now();
            }
        };
        let missing_dlc = wait(false);
        assert_eq!(missing_dlc["rules"]["dlcs"], json!([COURT]));
        assert!(missing_dlc["message"].as_str().unwrap().contains(COURT));
        fs::copy(host.path().join(COURT), guest.path().join(COURT)).unwrap();
        actions.send((0, Input::RetryRules)).unwrap();
        let missing_mod = wait(false);
        assert_eq!(missing_mod["rules"]["mods"], json!([mod_id]));
        assert!(missing_mod["message"].as_str().unwrap().contains(mod_id));
        install_mod(guest.path());
        actions.send((0, Input::RetryRules)).unwrap();
        let loaded = wait(true);
        assert_eq!(loaded["admitted_dlcs"], json!([COURT]));
        assert_eq!(initial_admission, [COURT]);
        assert_eq!(server.room.lobby.state.members.len(), 2);
    }
}
