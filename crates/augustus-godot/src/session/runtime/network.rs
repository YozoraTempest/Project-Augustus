// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::lockstep::{StateFingerprint, content_fingerprint};
use augustus_net::{
    Result as NetResult,
    lobby::{Action, Capacity, HOST, Lobby, LobbyState, Role, Scenario, Source, Status},
    proof::Divergence,
    replica::Session,
    room::{Decision, Room},
    transport::{Execution, Incoming, Link, Verification, Wake},
    wire::{Context, Hello, Message, Mode, TCP_PROTOCOL_VERSION},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    net::{SocketAddr, TcpListener, TcpStream},
};

pub(in crate::session) enum Input {
    Action(Action),
    Scenario {
        save: bool,
        value: String,
        bookmark: String,
    },
    Launch,
    Preloaded,
}
pub(in crate::session) struct Config {
    pub inputs: Receiver<Input>,
    pub interactive: bool,
    pub name: String,
    pub stack: Option<Arc<augustus_eu4::content::ContentStack>>,
    pub address: SocketAddr,
    pub host: bool,
    pub nick: String,
    pub password: Option<String>,
    pub country: String,
    pub seats: Vec<String>,
    pub spectator: bool,
    pub save: String,
    pub mods: Vec<String>,
    pub bookmark: String,
    pub manual: bool,
}
#[derive(Default)]
pub(in crate::session) struct Notices {
    pub room: Option<Value>,
    pub preview: Option<OpeningWorld>,
    pub chat: Vec<Value>,
    pub events: Vec<Value>,
    pub progress: Option<(usize, usize)>,
    pub selection: Option<(bool, String)>,
}
impl Notices {
    pub(super) fn error(&mut self, code: &'static str) {
        self.events
            .push(json!({"code":code,"message":project(code,&[]),"terminal":true}))
    }
    fn phase(&mut self, phase: &str) {
        self.events.push(json!({"phase":phase}))
    }
    fn divergence(&mut self, e: &Divergence, date: &str, verified: u64) {
        let mut detail = json!(e);
        detail["date"] = json!(date);
        detail["last_verified"] = json!(verified);
        self.events
            .push(json!({"code":"net.oos","message":project("net.oos",&[]),"detail":detail}))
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
pub(super) struct Server {
    writer: Option<Sender<(i64, WriteSave)>>,
    room: Room,
    listener: TcpListener,
    rev: u64,
    chat: u64,
    progress: (usize, usize),
    statuses: BTreeMap<u32, Status>,
    synced: std::collections::BTreeSet<u32>,
}
pub(super) struct Client {
    address: SocketAddr,
    link: Link,
    session: Session,
    token: [u8; 32],
    content: StateFingerprint,
    chat: u64,
    recovering: bool,
    frames: VecDeque<(u64, String, u64)>,
    progress: (usize, usize),
}
pub(super) fn denied() -> CommandFailure {
    ("net.denied", project("net.denied", &[]))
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
    flight: Option<((u64, u32, u64), CommandSubject)>,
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
    fn dispatch(&mut self, driver: &mut RuntimeDriver, world: &OpeningWorld, player: Option<&str>) {
        while self.flight.is_none() {
            let Some(order) = self.orders.front() else {
                break;
            };
            if let Some(cmd) = order.commands.front()
                && Some(cmd.actor_country()) == player
                && let Ok(key) = driver.propose(cmd.clone())
            {
                self.flight = Some((key, CommandSubject::from_command(world, cmd)));
                break;
            }
            self.resolve(Err(denied()))
        }
    }
    fn receive(
        &mut self,
        execution: &mut Execution,
        generation: u64,
        world: &OpeningWorld,
        player: &str,
    ) {
        for r in execution.outcome.receipts.drain(..) {
            if let Some((key, subject)) = &self.flight
                && *key == (generation, r.seat, r.sequence)
            {
                self.resolve(
                    r.result
                        .map_err(|e| (e.error_code(), player_command(world, player, subject, &e))),
                )
            }
        }
    }
}
pub(in crate::session) enum PlayAction {
    Chat(String),
    Decide(u32, Decision),
    Resync,
}
impl Runtime {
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
                let failure = match (&mut state.driver, action) {
                    (RuntimeDriver::NetHost(server), PlayAction::Chat(text)) => server
                        .room
                        .action(HOST, server.room.lobby.state.rev, Action::Chat(text))
                        .err()
                        .map(|_| "net.chat"),
                    (RuntimeDriver::NetClient(client), PlayAction::Chat(text))
                        if !client.recovering =>
                    {
                        client
                            .link
                            .send(
                                client.session.context,
                                Message::Lobby {
                                    rev: 0,
                                    action: Action::Chat(text),
                                },
                            )
                            .err()
                            .map(|_| "net.denied")
                    }
                    (RuntimeDriver::NetHost(server), PlayAction::Decide(peer, decision)) => {
                        let allowed = match decision {
                            Decision::Return => {
                                server.synced.contains(&peer)
                                    && server.statuses.get(&peer) == Some(&Status::Ai)
                            }
                            Decision::Ai | Decision::Continue => {
                                server.statuses.get(&peer) == Some(&Status::Lost)
                            }
                            _ => true,
                        };
                        (!allowed || server.room.decide(HOST, peer, decision).is_err())
                            .then_some("net.denied")
                    }
                    (RuntimeDriver::NetClient(client), PlayAction::Resync) => {
                        // An OOS report already requests a full checkpoint.
                        if client.recovering {
                            None
                        } else {
                            let s = &mut client.session;
                            client.recovering = s.recover(&client.link, s.confirmed).is_ok();
                            (!client.recovering).then_some("net.denied")
                        }
                    }
                    _ => Some("net.denied"),
                };
                Box::new(move |batch| {
                    if let Some(code) = failure {
                        batch.notices.notice(code)
                    }
                })
            }),
        )
    }

    pub(in crate::session) fn network_save(
        &self,
        id: i64,
        capture: impl FnOnce(&State) -> WriteSave + Send + 'static,
    ) -> bool {
        let published = self.published.clone();
        let stop = self.stop.clone();
        self.send(
            false,
            Box::new(move |state| {
                if matches!(state.driver, RuntimeDriver::NetHost(_)) {
                    let write = capture(state);
                    if let RuntimeDriver::NetHost(server) = &mut state.driver {
                        let writer = server.writer.get_or_insert_with(|| {
                            let (tx, rx) = mpsc::channel::<(i64, WriteSave)>();
                            thread::spawn(move || {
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
                            tx
                        });
                        if writer.send((id, write)).is_ok() {
                            return Box::new(|_| {});
                        }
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
                let result = io.launch(config, world).and_then(|state| io.play(state));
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
                            "save" => "net.save",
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
    fn room(&self, lobby: &LobbyState, peer: u32) {
        self.room_with_preview(lobby, peer, None)
    }
    fn room_with_preview(&self, lobby: &LobbyState, peer: u32, preview: Option<OpeningWorld>) {
        self.room_with_status(lobby, peer, preview, None)
    }
    fn room_with_status(
        &self,
        lobby: &LobbyState,
        peer: u32,
        preview: Option<OpeningWorld>,
        server: Option<&Server>,
    ) {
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
        let waiting: Vec<_> = lost
            .iter()
            .filter(|m| m.role == Role::Human)
            .map(|m| m.peer)
            .collect();
        let waiting = server.map_or(waiting, |s| s.room.waiting.iter().copied().collect());
        let value = json!({
            "synced":server.map(|s|&s.synced),
            "ai":lobby.scenario.ai,"lost":lost,"waiting":waiting,
            "launchable":lobby.roster().is_ok(),"host":lobby.host,"scenario_rev":lobby.scenario.scenario_rev,
            "bookmark":lobby.scenario.bookmark,"domains":domains,"checksum":format!("{summary:016x}")[..8].to_owned(),
            "version":format!("Augustus {} / TCP v{}",env!("CARGO_PKG_VERSION"),TCP_PROTOCOL_VERSION),
            "rev":lobby.rev, "peer":peer, "members":lobby.members, "capacity":lobby.capacity,
            "name":lobby.room_name, "date":lobby.scenario.date.to_string(),
            "source":lobby.scenario.source, "countries":lobby.scenario.countries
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
    fn connect(&self, address: SocketAddr) -> NetResult<Link> {
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
        Ok(Link::with_wake(stream, false, || {}, self.wake.clone())?)
    }
    fn launch(&self, mut config: Config, mut world: OpeningWorld) -> NetResult<State> {
        super::super::network::prepare(&mut config, &mut world)?;
        if self.stop.load(Ordering::Acquire) {
            return Err("closed".into());
        }
        let mut simulation = Simulation::new(world.start_date());
        let mut source = if config.save.is_empty() {
            Source::History
        } else {
            super::super::network::restore(&mut config, &mut world, &mut simulation)
                .map_err(|_| "save")?;
            Source::CleanSaveV7
        };
        let content = content_fingerprint(world.state())?;
        if self.stop.load(Ordering::Acquire) {
            return Err("closed".into());
        }
        let driver = if config.host {
            let mut server = Server::new(
                &config,
                &world,
                &simulation,
                source,
                content,
                self.wake.clone(),
            )?;
            println!("host-ready {}", config.address);
            let mut launched = false;
            while !server.room.started {
                self.wait(Duration::from_millis(15))?;
                server.poll(self)?;
                let room = &mut server.room;
                if room.started {
                    break;
                }
                if room.authority.is_none() {
                    if launched {
                        if !config.interactive {
                            return Err("launch_aborted".into());
                        }
                        self.aborted();
                        launched = false;
                    }
                    let mut launch = false;
                    while let Ok(input) = config.inputs.try_recv() {
                        match input {
                            Input::Action(action) => {
                                if room.action(HOST, room.lobby.state.rev, action).is_err() {
                                    self.publish(|n| n.notice("net.conflict"))
                                }
                            }
                            Input::Scenario {
                                save,
                                value,
                                bookmark,
                            } => {
                                let result =
                                    change_scenario(&mut config, &world, save, value, bookmark);
                                match result {
                                    Ok((next, sim, scenario)) => {
                                        source = scenario.source;
                                        room.action(
                                            HOST,
                                            room.lobby.state.rev,
                                            Action::SetScenario(Box::new(scenario)),
                                        )?;
                                        world = next;
                                        simulation = sim;
                                        self.room_with_preview(
                                            &room.lobby.state,
                                            HOST,
                                            Some(world.clone()),
                                        );
                                    }
                                    Err(_) => self.publish(|n| {
                                        n.notice(if save {
                                            "net.save"
                                        } else {
                                            "session.scenario_load"
                                        })
                                    }),
                                }
                            }
                            Input::Launch => launch = true,
                            Input::Preloaded => {}
                        }
                    }
                    if launch && room.lobby.roster().is_err() {
                        self.aborted()
                    }
                    if let Ok(roster) = room.lobby.roster()
                        && (launch || !config.interactive && roster.len() == config.seats.len())
                    {
                        room.launch(
                            world.state().clone(),
                            simulation.clone(),
                            Verification {
                                checkpoint_every: 32.try_into()?,
                                verify_every_frame: false,
                            },
                        )?;
                        launched = true;
                        self.publish(|n| n.phase("CatchingUp"))
                    }
                }
            }
            if source == Source::History {
                server.room.control(HOST, Control::Speed(3))?;
            }
            if !config.interactive {
                server.room.control(HOST, Control::Pause(false))?;
            }
            RuntimeDriver::NetHost(Box::new(server))
        } else {
            RuntimeDriver::NetClient(Box::new(self.join(
                &config,
                &mut world,
                &mut simulation,
                content,
            )?))
        };
        self.publish(|n| n.selection = Some((config.manual, config.bookmark)));
        Ok(State {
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
        })
    }
    fn aborted(&self) {
        self.publish(|n| {
            n.phase("Lobby");
            n.notice("net.abort")
        })
    }
    fn join(
        &self,
        config: &Config,
        world: &mut OpeningWorld,
        sim: &mut Simulation,
        mut content: StateFingerprint,
    ) -> NetResult<Client> {
        let link = self.connect(config.address)?;
        let mut ctx = Context {
            room_id: 0,
            generation: 0,
            connection: 0,
        };
        link.send(
            ctx,
            Message::Hello(Hello {
                versions: Default::default(),
                capabilities: vec![Mode::Realtime],
                nickname: config.nick.clone(),
                password: config.password.clone(),
                role: if config.spectator {
                    Role::Observer
                } else {
                    Role::Human
                },
                content: content.clone(),
            }),
        )?;
        let (mut peer, mut token, mut chat, mut progress) = (0, [0; 32], 0, (0, 0));
        let mut session: Option<Session> = None;
        let mut lobby: Option<LobbyState> = None;
        let mut preloaded = !config.interactive;
        let mut verified = false;
        let mut acted = None;
        let mut pending_preview: Option<(u64, OpeningWorld)> = None;
        let mut generation = 0;
        loop {
            self.progress(&mut progress, link.checkpoint_progress());
            while let Ok(input) = config.inputs.try_recv() {
                match input {
                    Input::Action(action) if session.is_none() => {
                        if let Some(state) = &lobby {
                            link.send(
                                ctx,
                                Message::Lobby {
                                    rev: state.rev,
                                    action,
                                },
                            )?;
                        }
                    }
                    Input::Preloaded if session.is_some() => preloaded = true,
                    _ => {}
                }
            }
            if verified && preloaded {
                link.send(ctx, Message::LaunchAck)?;
                verified = false;
            }
            let packet = match link.poll()? {
                None => {
                    self.wait(Duration::from_millis(20))?;
                    continue;
                }
                Some(Incoming::Checkpoint(c, b, t, data)) if c == ctx => {
                    session
                        .as_mut()
                        .ok_or("missing_launch")?
                        .checkpoint(b, t, &data)?;
                    continue;
                }
                Some(Incoming::Packet(p)) => p,
                _ => return Err("context".into()),
            };
            match packet.kind {
                Message::Reject(e)
                    if peer != 0
                        && config.interactive
                        && matches!(
                            e.code.as_str(),
                            "occupied"
                                | "invalid_country"
                                | "forbidden"
                                | "chat_limit"
                                | "launch_locked"
                        ) =>
                {
                    self.publish(|n| n.notice("net.conflict"))
                }
                Message::Reject(e) => return Err(e.code.into()),
                Message::Welcome {
                    peer: id,
                    resume_token,
                    mode: Mode::Realtime,
                    state,
                } if peer == 0 => {
                    peer = id;
                    token = resume_token;
                    ctx = packet.context;
                    self.room(&state, peer);
                    lobby = Some(state)
                }
                Message::Launch(launch) if session.is_none() => {
                    let state = lobby.as_ref().ok_or("missing_lobby")?;
                    if state.rev != launch.rev
                        || state.roster()? != launch.identity.seats
                        || state.scenario.ai != launch.identity.ai
                        || state.scenario.content != launch.identity.content
                        || packet.context.connection != ctx.connection
                        || packet.context.room_id != ctx.room_id
                        || packet.context.generation <= generation
                    {
                        return Err("launch_mismatch".into());
                    }
                    ctx = packet.context;
                    generation = ctx.generation;
                    self.publish(|n| n.phase("CatchingUp"));
                    session = Some(Session::launch(
                        peer,
                        ctx,
                        *launch,
                        world.state().clone(),
                        sim.clone(),
                        state.scenario.source,
                    )?);
                }
                _ if packet.context != ctx => return Err("context".into()),
                Message::LobbyState(state) => {
                    // Publish the loaded map only after the host accepts this revision.
                    let preview = if state.members.get(&peer).is_some_and(|m| m.loaded) {
                        pending_preview
                            .take()
                            .filter(|(rev, _)| *rev == state.scenario.scenario_rev)
                            .map(|(_, world)| world)
                    } else {
                        None
                    };
                    self.room_with_preview(&state, peer, preview);
                    let state = lobby.insert(state);
                    if acted == Some(state.rev) || session.is_some() {
                        continue;
                    }
                    let member = state.members.get(&peer).ok_or("removed")?;
                    let action = if !member.loaded {
                        let scenario = &state.scenario;
                        if scenario.source == Source::History && scenario.date != world.start_date()
                        {
                            *world = OpeningWorld::from_geography(
                                config.stack.as_ref().ok_or("content")?,
                                world.shared_geography(),
                                &scenario.date.to_string(),
                            )?;
                            *sim = Simulation::new(world.start_date());
                            content = content_fingerprint(world.state())?;
                        }
                        if config.interactive && scenario.source == Source::History {
                            pending_preview = Some((scenario.scenario_rev, world.clone()));
                        }
                        if content != state.scenario.content {
                            return Err("content_mismatch".into());
                        }
                        Action::Loaded {
                            scenario_rev: state.scenario.scenario_rev,
                            content: content.clone(),
                        }
                    } else if config.interactive {
                        continue;
                    } else if !config.spectator && member.country.as_ref() != Some(&config.country)
                    {
                        Action::SelectCountry(config.country.clone())
                    } else if !member.ready {
                        Action::Ready(true)
                    } else {
                        continue;
                    };
                    acted = Some(state.rev);
                    link.send(
                        ctx,
                        Message::Lobby {
                            rev: state.rev,
                            action,
                        },
                    )?
                }
                Message::AbortLaunch(_) => {
                    ctx.generation = 0;
                    session = None;
                    acted = None;
                    preloaded = !config.interactive;
                    verified = false;
                    self.aborted()
                }
                Message::ChatLine(line) => self.chat(&mut chat, &line),
                Message::Current { through, state, .. } => {
                    session
                        .as_mut()
                        .ok_or("missing_launch")?
                        .current(through, &state)?;
                    verified = true
                }
                Message::Start => {
                    let session = session.ok_or("missing_launch")?;
                    session.local().ok_or("missing_base")?;
                    return Ok(Client {
                        address: config.address,
                        link,
                        session,
                        token,
                        content,
                        chat,
                        progress,
                        recovering: false,
                        frames: VecDeque::new(),
                    });
                }
                _ => return Err("unexpected_packet".into()),
            }
        }
    }
    fn play(&self, mut state: State) -> NetResult<()> {
        let result = self.drive(&mut state);
        let cancelled = self.stop.load(Ordering::Acquire);
        state.pending.cancel();
        state.pending.flush(self);
        if let RuntimeDriver::NetHost(server) = state.driver {
            drop(server.listener);
            let mut room = server.room;
            if cancelled {
                // A client may still be applying a month tick. Closing immediately can
                // make its final ACK fail before it consumes Done. Only the retiring
                // worker waits here, with no listener or connection to the next room.
                room.done = true;
                let deadline = Instant::now() + Duration::from_secs(10);
                while !room.finished() && room.waiting.is_empty() && Instant::now() < deadline {
                    let _ = self.receiver.recv_timeout(Duration::from_millis(20));
                    self.queued.store(false, Ordering::Release);
                    if room.poll_peers().is_err() {
                        break;
                    }
                }
            }
            room.finish()
        }
        result
    }
    fn drive(&self, state: &mut State) -> NetResult<()> {
        state.install(self, true)?;
        loop {
            let wait = match &state.driver {
                RuntimeDriver::NetHost(_) if !state.simulation.clock().is_paused() => {
                    Duration::from_millis(2)
                }
                _ => Duration::from_millis(20),
            };
            let work = self.wait(wait)?;
            if let Some(work) = work {
                let complete = (work.job)(state);
                if let Ok(mut output) = self.output.lock() {
                    complete(&mut output)
                }
            }
            state
                .pending
                .dispatch(&mut state.driver, &state.world, state.player.as_deref());
            let step = match &mut state.driver {
                RuntimeDriver::NetHost(server) => {
                    server.poll(self)?;
                    if server.room.tick(false)?.is_some() {
                        Step::Frame
                    } else {
                        Step::Idle
                    }
                }
                RuntimeDriver::NetClient(client) => match client.poll(self) {
                    Err(e) if e.is::<std::io::Error>() => {
                        state.pending.cancel();
                        state.pending.flush(self);
                        client.reconnect(self)?;
                        Step::Idle
                    }
                    result => result?,
                },
                RuntimeDriver::Local(_) => return Err("driver".into()),
            };
            match step {
                Step::Frame => state.install(self, false)?,
                Step::Reset => state.install(self, true)?,
                Step::Rejected => state.pending.resolve(Err(denied())),
                Step::End => break,
                Step::Idle => {}
            }
            state.pending.flush(self);
        }
        Ok(())
    }
}
enum Step {
    Idle,
    Frame,
    Reset,
    Rejected,
    End,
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
        .countries()
        .keys()
        .filter(|t| world.state().owned_land_provinces(t).next().is_some())
        .cloned()
        .collect()
}
fn change_scenario(
    config: &mut Config,
    world: &OpeningWorld,
    save: bool,
    value: String,
    bookmark: String,
) -> NetResult<(OpeningWorld, Simulation, Scenario)> {
    let mut next = if save {
        world.clone()
    } else {
        OpeningWorld::from_geography(
            config.stack.as_ref().ok_or("content")?,
            world.shared_geography(),
            &value,
        )?
    };
    let mut sim = Simulation::new(next.start_date());
    let source = if save {
        config.save = value;
        super::super::network::restore(config, &mut next, &mut sim)?;
        Source::CleanSaveV7
    } else {
        config.manual = bookmark.is_empty();
        config.bookmark = bookmark;
        Source::History
    };
    let scenario = Scenario {
        source,
        date: sim.clock().date(),
        bookmark: (!config.bookmark.is_empty()).then(|| config.bookmark.clone()),
        ai: true,
        content_hint: config.mods.join(", "),
        scenario_rev: 0,
        content: content_fingerprint(next.state())?,
        countries: living(&next),
    };
    Ok((next, sim, scenario))
}
// Room exposes its host notifications as display strings. Keep that format
// local to the adapter and look up the detection date in the proof journal.
fn room_divergence(event: &str) -> Option<Divergence> {
    let (fields, domains) = event.strip_prefix("OOS ")?.split_once(" domains=")?;
    let mut data = json!({"domains":serde_json::from_str::<Vec<String>>(domains).ok()?});
    for field in fields.split_whitespace() {
        let (key, value) = field.split_once('=')?;
        data[key] = if key == "kind" {
            json!(value)
        } else {
            json!(value.parse::<u64>().ok()?)
        };
    }
    serde_json::from_value(data).ok()
}
impl Server {
    fn new(
        config: &Config,
        world: &OpeningWorld,
        simulation: &Simulation,
        source: Source,
        content: StateFingerprint,
        wake: Wake,
    ) -> NetResult<Self> {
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
        let scenario = Scenario {
            source,
            date: simulation.clock().date(),
            bookmark: (!config.bookmark.is_empty()).then(|| config.bookmark.clone()),
            ai: true,
            content_hint: config.mods.join(", "),
            scenario_rev: 1,
            content,
            countries: if config.interactive {
                living(world)
            } else {
                config.seats.clone()
            },
        };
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
        let mut room = Room::new(lobby, Mode::Realtime, config.password.clone())?;
        room.wake = wake;
        let listener = TcpListener::bind(config.address)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            room,
            listener,
            writer: None,
            rev: 0,
            chat: 0,
            progress: (0, 0),
            statuses: BTreeMap::new(),
            synced: Default::default(),
        })
    }
    fn poll(&mut self, io: &Worker) -> NetResult<()> {
        self.room.poll(&self.listener)?;
        let lobby = &self.room.lobby;
        let mut changed = false;
        for event in self.room.events.drain(..) {
            if let Some(peer) = event
                .strip_prefix("synced peer=")
                .and_then(|v| v.split_whitespace().next()?.parse::<u32>().ok())
            {
                self.synced.insert(peer);
                changed = true;
            } else if let Some(e) = room_divergence(&event)
                && let Some(a) = &self.room.authority
                && let Some(proof) = a.journal.proof(e.frame)
            {
                let verified = (e
                    .frame
                    .saturating_sub(augustus_net::recovery::HISTORY as u64)
                    ..e.frame)
                    .rev()
                    .find(|&n| a.journal.proof(n).is_some_and(|p| p.state.is_some()))
                    .unwrap_or(0);
                io.publish(|n| n.divergence(&e, &proof.date.to_string(), verified));
            }
        }
        if changed
            || self.rev != lobby.state.rev
            || self.statuses.len() != lobby.state.members.len()
            || lobby
                .state
                .members
                .iter()
                .any(|(id, m)| self.statuses.get(id) != Some(&m.status))
        {
            self.rev = lobby.state.rev;
            self.statuses = lobby
                .state
                .members
                .iter()
                .map(|(&id, m)| (id, m.status))
                .collect();
            self.synced
                .retain(|id| matches!(self.statuses.get(id), Some(Status::Connected | Status::Ai)));
            io.room_with_status(&lobby.state, HOST, None, Some(self));
        }
        for line in &lobby.history {
            io.chat(&mut self.chat, line)
        }
        io.progress(&mut self.progress, self.room.checkpoint_progress());
        Ok(())
    }
}
impl RuntimeDriver {
    pub(super) fn control(&mut self, c: Control) {
        match self {
            Self::NetHost(server) => {
                let _ = server.room.control(HOST, c);
            }
            Self::NetClient(client)
                if c == Control::Pause(true)
                    && !client.recovering
                    && client
                        .session
                        .local()
                        .and_then(|l| l.replica.seat_for_peer(client.session.peer))
                        .is_some() =>
            {
                let _ = client
                    .link
                    .send(client.session.context, Message::Control(c));
            }
            _ => {}
        }
    }
    fn propose(&mut self, cmd: Command) -> NetResult<(u64, u32, u64)> {
        let (generation, seat, water) = match self {
            Self::NetHost(server) => {
                let a = server.room.authority.as_mut().ok_or("inactive")?;
                let host = &a.game.host;
                let seat = host.seat_for_peer(HOST).ok_or("unseated")?;
                let key = (host.generation(), seat, host.sequence(seat));
                a.local(vec![cmd])?;
                key
            }
            Self::NetClient(client) if !client.recovering => {
                let s = &mut client.session;
                let replica = &s.local().ok_or("inactive")?.replica;
                let seat = replica.seat_for_peer(s.peer).ok_or("unseated")?;
                let key = (s.context.generation, seat, replica.sequence(seat));
                s.propose(&client.link, cmd)?;
                key
            }
            _ => return Err("inactive".into()),
        };
        Ok((
            generation,
            seat,
            water
                .and_then(|n| n.checked_add(1))
                .ok_or(FrameError::CounterLimit)?,
        ))
    }
}

impl State {
    fn install(&mut self, io: &Worker, reset: bool) -> NetResult<()> {
        let before = self.simulation.clock();
        let (date, speed, paused) = (before.date(), before.speed(), before.is_paused());
        let previous = self.player.clone();
        let (generation, player, world, sim, execution) = match &mut self.driver {
            RuntimeDriver::NetHost(server) => {
                let a = server.room.authority.as_mut().ok_or("inactive")?;
                let game = &mut a.game;
                let tag = ViewSeat(game.host.seat_for_peer(HOST)).country(game.host.seats());
                game.world.track_player_visibility(tag);
                let world = game.world.clone();
                game.world.take_change_log();
                game.world.take_control_changed();
                (
                    game.host.generation(),
                    tag.map(str::to_owned),
                    world,
                    game.simulation.clone(),
                    a.execution.take(),
                )
            }
            RuntimeDriver::NetClient(client) => {
                let s = &mut client.session;
                let local = s.local().ok_or("inactive")?;
                let tag = ViewSeat(local.replica.seat_for_peer(s.peer))
                    .country(local.replica.seats())
                    .map(str::to_owned);
                let sim = local.simulation.clone();
                (
                    s.context.generation,
                    tag,
                    s.published_world().ok_or("inactive")?,
                    sim,
                    s.execution.take(),
                )
            }
            _ => return Err("driver".into()),
        };
        *self.world.state_mut() = world;
        self.simulation = sim;
        self.player = player;
        let reset = reset || previous != self.player;
        if reset {
            self.pending.cancel();
            self.events = EventSink::for_commit()
        } else if let Some(mut result) = execution {
            self.pending.receive(
                &mut result,
                generation,
                &self.world,
                self.player.as_deref().unwrap_or_default(),
            );
            self.events = result.events;
            if result.outcome.frame.is_multiple_of(30) {
                println!(
                    "network frame={} date={}",
                    result.outcome.frame,
                    self.simulation.clock().date()
                )
            }
        }
        let mut update = self.commit(previous, Instant::now())?;
        let clock = self.simulation.clock();
        update.date_changed = date != clock.date();
        update.clock_changed =
            update.date_changed || speed != clock.speed() || paused != clock.is_paused();
        if reset {
            update.reset = true;
            update.world = Some(self.world.state().clone());
            update.dirty.domains = augustus_core::DirtyDomains::ALL;
        }
        if let Ok(mut output) = io.output.lock() {
            if reset {
                output.notices.phase("Playing")
            }
            output.commit(update);
            output.receipts.append(&mut self.pending.ready);
        }
        Ok(())
    }
}

impl Client {
    fn reconnect(&mut self, io: &Worker) -> NetResult<()> {
        self.recovering = true;
        io.publish(|n| {
            n.phase("Lost");
            n.notice("net.lost");
            n.phase("Reconnecting")
        });
        for _ in 0..8 {
            // Leave FIFO jobs for the driver to reject while catching up.
            thread::park_timeout(Duration::from_millis(750));
            if io.stop.load(Ordering::Acquire) {
                return Err("closed".into());
            }
            let Ok(link) = io.connect(self.address) else {
                continue;
            };
            let s = &self.session;
            link.send(
                s.context,
                Message::Resume {
                    transport: TCP_PROTOCOL_VERSION,
                    peer: s.peer,
                    token: self.token,
                    confirmed: s.confirmed,
                    content: self.content.clone(),
                },
            )?;
            self.link = link;
            return Ok(());
        }
        Err("timeout".into())
    }
    fn poll(&mut self, io: &Worker) -> NetResult<Step> {
        io.progress(&mut self.progress, self.link.checkpoint_progress());
        let s = &mut self.session;
        let Some(incoming) = self.link.poll()? else {
            return Ok(Step::Idle);
        };
        // A wake may represent several packets. Recheck the inbox after processing this one.
        (io.wake)();
        let packet = match incoming {
            Incoming::Checkpoint(c, base, t, data) if c == s.context => {
                self.recovering = true;
                io.publish(|n| n.phase("CatchingUp"));
                s.checkpoint(base, t, &data)?;
                return Ok(Step::Idle);
            }
            Incoming::Packet(p) => p,
            _ => return Err("context".into()),
        };
        match packet.kind {
            Message::Resumed(next)
                if self.recovering
                    && packet.context.room_id == s.context.room_id
                    && packet.context.generation == s.context.generation
                    && packet.context.connection > s.context.connection =>
            {
                self.token = next;
                s.context = packet.context;
            }
            Message::Reject(e) if e.code == "chat_limit" => io.publish(|n| n.notice("net.chat")),
            Message::Reject(e) => return Err(e.code.into()),
            _ if packet.context != s.context => return Err("context".into()),
            Message::Tail { through } => {
                self.recovering = true;
                s.tail(through)?
            }
            Message::Current { through, state, .. } => {
                s.current(through, &state)?;
                self.link.send(s.context, Message::SyncAck(through))?;
                self.recovering = false;
                return Ok(Step::Reset);
            }
            Message::Frame { sealed, proof } => {
                if !self.recovering {
                    if self.frames.len() == augustus_net::recovery::HISTORY {
                        self.frames.pop_front();
                    }
                    self.frames
                        .push_back((proof.frame, proof.date.to_string(), s.verified));
                }
                match s.frame(&self.link, sealed, proof, |_| {}) {
                    Ok(Some(_)) => return Ok(Step::Frame),
                    Ok(None) => {}
                    Err(e) if e.is::<Divergence>() && !self.recovering => {
                        self.recovering = true;
                        io.publish(|n| {
                            n.phase("Frozen");
                            if let Some((_, date, last)) = self.frames.back() {
                                n.divergence(e.downcast_ref::<Divergence>().unwrap(), date, *last)
                            }
                        })
                    }
                    Err(e) => return Err(e),
                }
            }
            Message::OosNotice(e) => {
                if e.peer != s.peer
                    && let Some((_, date, last)) =
                        self.frames.iter().find(|(f, _, _)| *f == e.frame)
                {
                    io.publish(|n| n.divergence(&e, date, *last));
                }
            }
            Message::Rejected(items) => {
                s.rejected(items);
                return Ok(Step::Rejected);
            }
            Message::LobbyState(state) => io.room(&state, s.peer),
            Message::ChatLine(line) => io.chat(&mut self.chat, &line),
            Message::Done => return Ok(Step::End),
            _ => return Err("unexpected_packet".into()),
        }
        Ok(Step::Idle)
    }
}
