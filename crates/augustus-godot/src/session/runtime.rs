// SPDX-License-Identifier: GPL-3.0-only

use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use augustus_core::{
    Command, CommandOutcome, EventKind, EventSink, GameDate, GameSpeed, Simulation, World,
    WorldChangeLog,
    lockstep::{Control, FrameError, Host, Proposal, ViewSeat},
};
use augustus_eu4::world::OpeningWorld;

use super::{DebugResult, Reply, SessionEvents, retain_frontend_event};
use crate::{
    error_text::{CommandSubject, player_command, project, render},
    save::SaveFile,
};

mod metrics;
pub(super) mod network;
use network::{Notices, Pending, RuntimeDriver};

pub(super) type CommandFailure = (String, String);
pub(super) type CommandResult = Result<(CommandOutcome, bool), CommandFailure>;

fn new_local_host(world: &mut OpeningWorld, player: Option<&str>) -> Result<Host, FrameError> {
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    Host::local(
        world.state_mut(),
        GENERATION.fetch_add(1, Ordering::Relaxed),
        player,
    )
}

pub(super) enum Receipt {
    Command(CommandResult),
    ArmyMove(CommandResult, Vec<i64>, Option<CommandFailure>),
    Save(Result<(), String>),
    Debug(DebugResult<Reply>),
}

pub(super) struct State {
    metrics: Option<metrics::Recorder>,
    pub world: OpeningWorld,
    pub simulation: Simulation,
    pub player: Option<String>,
    pub history: Option<Arc<SessionEvents>>,
    pub tainted: bool,
    pub suspended: bool,
    driver: RuntimeDriver,
    pending: Pending,
    failure: Option<FrameError>,
    events: EventSink,
    debug_cursor: u64,
    pub(super) manual_step: bool,
}

impl State {
    pub(super) fn new(
        mut world: OpeningWorld,
        simulation: Simulation,
        player: Option<String>,
        history: Option<Arc<SessionEvents>>,
        tainted: bool,
        suspended: bool,
    ) -> Result<Self, FrameError> {
        let debug_cursor = history
            .as_ref()
            .map_or(0, |value| value.events.latest_seq());
        let host = new_local_host(&mut world, player.as_deref())?;
        Ok(Self {
            world,
            simulation,
            player,
            history,
            tainted,
            suspended,
            driver: RuntimeDriver::Local(Box::new(host)),
            pending: Pending::default(),
            failure: None,
            events: EventSink::for_commit(),
            debug_cursor,
            metrics: None,
            manual_step: false,
        })
    }

    pub(super) fn set_debug_enabled(&mut self, enabled: bool) {
        if enabled {
            self.history.get_or_insert_with(Default::default);
        } else {
            self.history = None;
            self.debug_cursor = 0;
        }
    }

    pub(super) fn fail(&mut self, e: FrameError) {
        self.failure = Some(e)
    }
    pub(super) fn local(&self) -> bool {
        matches!(self.driver, RuntimeDriver::Local(_))
    }

    pub(super) fn advance(&mut self, elapsed: Duration) -> Result<u32, FrameError> {
        let RuntimeDriver::Local(host) = &mut self.driver else {
            return Err(FrameError::CannotAdvance);
        };
        self.simulation.accrue_time(elapsed);
        if !Host::day_due(&self.simulation) {
            return Ok(0);
        }
        let mut seal = || {
            host.seal_local(
                self.world.state_mut(),
                &mut self.simulation,
                vec![],
                true,
                Some(&mut self.events),
            )
        };
        let result = match &mut self.metrics {
            Some(recorder) => recorder.seal(seal),
            None => seal(),
        };
        Ok(result?.1.days)
    }

    pub(super) fn set_paused(&mut self, paused: bool) {
        if self.simulation.clock().is_paused() != paused {
            self.apply_control(Control::Pause(paused))
        }
    }
    pub(super) fn set_speed(&mut self, speed: GameSpeed) {
        if self.simulation.clock().speed() != speed {
            self.apply_control(Control::Speed(speed.level()))
        }
    }
    fn apply_control(&mut self, control: Control) {
        if let RuntimeDriver::Local(host) = &mut self.driver {
            if let Err(e) = host.seal_local(
                self.world.state_mut(),
                &mut self.simulation,
                vec![control],
                false,
                Some(&mut self.events),
            ) {
                self.failure = Some(e)
            }
        } else {
            self.driver.control(control)
        }
    }

    pub(super) fn execute(
        &mut self,
        command: Command,
        player: &str,
        events: bool,
    ) -> CommandResult {
        let RuntimeDriver::Local(host) = &mut self.driver else {
            return Err(network::denied());
        };
        if self.failure.is_some() {
            return Err(network::denied());
        }
        if ViewSeat(Some(1)).country(host.seats()) != Some(player) {
            return Err((
                "session.not_started".into(),
                render(&self.world, "FE_NO_COUNTRY_SELECTED", &[])
                    .unwrap_or_else(|| project("unknown_country", &[])),
            ));
        }
        let subject = CommandSubject::from_command(&self.world, &command);
        let annexation_target = match &command {
            Command::StartAnnexation { target, .. } | Command::CancelAnnexation { target, .. } => {
                Some(target.clone())
            }
            _ => None,
        };
        let Some(sequence) = host.sequence(1).and_then(|n| n.checked_add(1)) else {
            self.failure = Some(FrameError::CounterLimit);
            return Err(network::denied());
        };
        host.submit(
            1,
            Proposal {
                generation: host.generation(),
                seat: 1,
                sequence,
                command,
            },
        )
        .map_err(|error| {
            eprintln!("Rejected local simulation order: {error}");
            (
                "session.command_rejected".into(),
                project("session.command_rejected", &[]),
            )
        })?;
        let receipt = host
            .seal_local(
                self.world.state_mut(),
                &mut self.simulation,
                vec![],
                false,
                events.then_some(&mut self.events),
            )
            .and_then(|(_, mut outcome)| outcome.receipts.pop().ok_or(FrameError::PendingInput))
            .map_err(|e| {
                self.failure = Some(e);
                network::denied()
            })?;
        receipt.result.map_err(|error| {
            let message = annexation_target
                .as_deref()
                .and_then(|target| super::annexation_failure(&self.world, target, &error))
                .unwrap_or_else(|| player_command(&self.world, player, &subject, &error));
            (error.error_code().into(), message)
        })
    }

    pub(super) fn save(
        &self,
        path: &Path,
        compress: bool,
        directory: String,
        manual_date: bool,
        bookmark: String,
        active_mods: Vec<String>,
    ) -> Result<(), String> {
        if matches!(self.driver, RuntimeDriver::NetClient(_)) {
            return Err(project("net.denied", &[]));
        }
        let game = self.player.as_deref().filter(|_| self.local()).map_or_else(
            || augustus_core::SavedGame::capture_observing(self.world.state(), &self.simulation),
            |player| {
                augustus_core::SavedGame::capture(self.world.state(), &self.simulation, player)
            },
        );
        SaveFile::new(
            directory,
            self.world.start_date(),
            game,
            self.tainted,
            manual_date,
            bookmark,
            active_mods,
        )
        .write(path, compress)
    }

    fn collect_events(&mut self) -> Vec<(GameDate, EventKind)> {
        let mut received = Vec::new();
        let player = self.player.as_deref();
        if let Some(history) = &mut self.history {
            if self.events.latest_seq() != 0 {
                let history = Arc::make_mut(history);
                for event in self.events.drain() {
                    if retain_frontend_event(&event.kind, player) {
                        received.push((event.date, event.kind.clone()));
                    }
                    history.events.push(event.date, event.kind);
                }
                self.events = EventSink::for_commit();
            }
            // Debug commands write directly to their bounded history.
            self.debug_cursor = history.events.latest_seq();
        } else {
            received.extend(self.events.drain().filter_map(|event| {
                retain_frontend_event(&event.kind, player).then_some((event.date, event.kind))
            }));
        }
        received
    }

    fn commit(
        &mut self,
        previous_player: Option<String>,
        at: Instant,
    ) -> Result<Update, FrameError> {
        if let Some(e) = self.failure.take() {
            return Err(e);
        }
        if self.local() {
            super::identity::follow_local_player(self.world.state_mut(), &mut self.player);
        }
        let player_changed = previous_player != self.player;
        if player_changed
            && let RuntimeDriver::Local(host) = &mut self.driver
            && ViewSeat(Some(1)).country(host.seats()) != self.player.as_deref()
        {
            **host = new_local_host(&mut self.world, self.player.as_deref())?;
        }
        let mut events = Vec::new();
        if let Some(history) = &self.history
            && self.debug_cursor != history.events.latest_seq()
        {
            events.extend(
                history
                    .events
                    .query(self.debug_cursor, None, None)
                    .filter(|event| retain_frontend_event(&event.kind, self.player.as_deref()))
                    .map(|event| (event.date, event.kind.clone())),
            );
        }
        events.extend(self.collect_events());
        let control_changed = self.world.state_mut().take_control_changed();
        let dirty = self.world.state_mut().take_change_log();
        let world = (player_changed || control_changed || !dirty.domains.is_empty())
            .then(|| self.world.state().clone());
        Ok(Update {
            reset: false,
            world,
            simulation: self.simulation.clone(),
            player: self.player.clone(),
            history: self.history.clone(),
            tainted: self.tainted,
            suspended: self.suspended,
            at,
            dirty,
            control_changed,
            player_changed,
            date_changed: false,
            clock_changed: false,
            manual_step: std::mem::take(&mut self.manual_step),
            events,
        })
    }
}

pub(super) struct Update {
    pub reset: bool,
    pub world: Option<World>,
    pub simulation: Simulation,
    pub player: Option<String>,
    pub history: Option<Arc<SessionEvents>>,
    pub tainted: bool,
    pub suspended: bool,
    pub at: Instant,
    pub dirty: WorldChangeLog,
    pub control_changed: bool,
    pub player_changed: bool,
    pub date_changed: bool,
    pub clock_changed: bool,
    pub manual_step: bool,
    events: Vec<(GameDate, EventKind)>,
}

pub(super) fn merge_dirty(pending: &mut WorldChangeLog, new: WorldChangeLog) {
    pending.revision = new.revision;
    pending.domains.insert(new.domains);
    pending.countries.extend(new.countries);
    pending.provinces.extend(new.provinces);
    pending
        .map_control_provinces
        .extend(new.map_control_provinces);
    pending.map_ownership_changed |= new.map_ownership_changed;
    pending.armies.extend(new.armies);
    pending.month_ticked |= new.month_ticked;
}

impl Update {
    pub(super) fn take_events(&mut self) -> impl Iterator<Item = (GameDate, EventKind)> + '_ {
        self.events.drain(..)
    }
}

#[derive(Default)]
pub(super) struct Published {
    pub notices: Notices,
    pub seat: Option<network::SeatRead>,
    pub query_replies: Vec<super::query_cache::Reply>,
    pub update: Option<Update>,
    pub receipts: Vec<(i64, Receipt)>,
}

impl Published {
    fn commit(&mut self, mut next: Update) -> Option<World> {
        let mut retired = None;
        if let Some(previous) = self.update.take() {
            if next.reset {
                self.update = Some(next);
                return previous.world;
            }
            next.reset = previous.reset;
            if next.world.is_none() {
                next.world = previous.world;
            } else {
                retired = previous.world;
            }
            next.control_changed |= previous.control_changed;
            next.player_changed |= previous.player_changed;
            next.date_changed |= previous.date_changed;
            next.clock_changed |= previous.clock_changed;
            next.manual_step |= previous.manual_step;
            let mut dirty = previous.dirty;
            merge_dirty(&mut dirty, next.dirty);
            next.dirty = dirty;
            let mut events = previous.events;
            events.append(&mut next.events);
            next.events = events;
        }
        self.update = Some(next);
        retired
    }
}

type Complete = Box<dyn FnOnce(&mut Published) + Send>;
type Job = Box<dyn FnOnce(&mut State) -> Complete + Send>;

struct Work {
    at: Instant,
    exclude_duration: bool,
    job: Job,
}

/// 命令使用一条 FIFO，已提交结果在独立邮箱里合并；渲染线程只尝试领取邮箱。
pub(super) struct Runtime {
    metrics: Option<metrics::Shared>,
    sender: Sender<Work>,
    published: Arc<Mutex<Published>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Runtime {
    pub(super) fn start(state: State) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let published = Arc::new(Mutex::new(Published::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = thread::Builder::new()
            .name("augustus-simulation".into())
            .spawn({
                let published = Arc::clone(&published);
                let stop = Arc::clone(&stop);
                move || run(state, receiver, &published, &stop)
            })?;
        Ok(Self {
            sender,
            published,
            stop,
            metrics: None,
            worker: Some(worker),
        })
    }

    fn send(&self, exclude_duration: bool, job: Job) -> bool {
        !self.stop.load(Ordering::Acquire)
            && self
                .sender
                .send(Work {
                    at: Instant::now(),
                    exclude_duration,
                    job,
                })
                .is_ok()
    }

    pub(super) fn enqueue(
        &self,
        id: i64,
        exclude_duration: bool,
        action: impl FnOnce(&mut State) -> Receipt + Send + 'static,
    ) -> bool {
        self.send(
            exclude_duration,
            Box::new(move |state| {
                let reply = action(state);
                Box::new(move |published| published.receipts.push((id, reply)))
            }),
        )
    }

    pub(super) fn notify(&self, action: impl FnOnce(&mut State) + Send + 'static) {
        let _ = self.send(
            false,
            Box::new(move |state| {
                action(state);
                Box::new(|_| {})
            }),
        );
    }

    /// 兼容直接调用原生同步 API 的工具；日常帧从不调用此方法。
    pub(super) fn call<T: Send + 'static>(
        &self,
        exclude_duration: bool,
        action: impl FnOnce(&mut State) -> T + Send + 'static,
    ) -> Option<(T, Published)> {
        let (reply, result) = mpsc::channel();
        if !self.send(
            exclude_duration,
            Box::new(move |state| {
                let value = action(state);
                Box::new(move |_| {
                    let _ = reply.send(value);
                })
            }),
        ) {
            return None;
        }
        let value = result.recv().ok()?;
        Some((value, std::mem::take(&mut *self.published.lock().ok()?)))
    }

    pub(super) fn poll(&self) -> Option<Published> {
        self.published
            .try_lock()
            .ok()
            .map(|mut batch| std::mem::take(&mut *batch))
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.sender.send(Work {
            at: Instant::now(),
            exclude_duration: false,
            job: Box::new(|_| Box::new(|_| {})),
        });
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            // 工作线程析构模拟状态时仍会执行扩展代码，必须在 DLL 卸载前结束。
            let _ = worker.join();
        }
    }
}

fn run(mut state: State, receiver: Receiver<Work>, output: &Mutex<Published>, stop: &AtomicBool) {
    let mut accounted_through = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let wait = state
            .simulation
            .clock()
            .time_until_day()
            .filter(|_| !state.suspended);
        let request = if let Some(wait) = wait {
            // 五档为零等待，仍先收队列中的输入，再开始下一次日结。
            let delay = wait.saturating_sub(accounted_through.elapsed());
            match receiver.recv_timeout(delay) {
                Ok(request) => Some(request),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match receiver.recv() {
                Ok(request) => Some(request),
                Err(_) => break,
            }
        };
        if stop.load(Ordering::Acquire) {
            break;
        }
        let at = request.as_ref().map_or_else(Instant::now, |job| job.at);
        if !state.suspended {
            state
                .simulation
                .accrue_time(at.saturating_duration_since(accounted_through));
        }
        accounted_through = accounted_through.max(at);
        let player = state.player.clone();
        let read_clock = |state: &State| {
            let clock = state.simulation.clock();
            (clock.date(), clock.is_paused(), clock.speed())
        };
        let before = read_clock(&state);
        let complete = if let Some(work) = request {
            let clock_mode = |state: &State| {
                let clock = state.simulation.clock();
                (state.suspended, clock.is_paused(), clock.speed())
            };
            let before = clock_mode(&state);
            let complete = (work.job)(&mut state);
            if work.exclude_duration || before != clock_mode(&state) {
                accounted_through = Instant::now();
            }
            Some(complete)
        } else {
            match state.advance(Duration::ZERO) {
                Ok(0) => continue,
                Ok(_) => {}
                Err(e) => state.failure = Some(e),
            }
            None
        };
        let after = read_clock(&state);
        let mut update = match state.commit(player, accounted_through) {
            Ok(update) => update,
            Err(error) => {
                eprintln!("Simulation frozen: {error}");
                stop.store(true, Ordering::Release);
                if let Ok(mut batch) = output.lock() {
                    batch.notices.error("net.frame");
                }
                break;
            }
        };
        update.date_changed = before.0 != after.0;
        update.clock_changed = before != after;
        let retired = {
            let Ok(mut output) = output.lock() else { break };
            let retired = output.commit(update);
            if let Some(complete) = complete {
                complete(&mut output);
            }
            retired
        };
        drop(retired);
        if let Some(recorder) = &mut state.metrics {
            recorder.published(before.0, after.0, state.suspended || after.1);
        }
    }
}
