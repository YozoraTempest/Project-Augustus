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

use super::{DebugResult, Reply, SessionEvents, country_event_parties};
use crate::{
    error_text::{CommandSubject, player_command},
    save::SaveFile,
};

pub(super) type CommandFailure = (&'static str, String);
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
    pub world: OpeningWorld,
    pub simulation: Simulation,
    pub player: Option<String>,
    pub history: Option<Arc<SessionEvents>>,
    pub tainted: bool,
    pub suspended: bool,
    host: Host,
    events: EventSink,
    debug_cursor: u64,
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
            host,
            events: EventSink::for_commit(),
            debug_cursor,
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

    pub(super) fn advance(&mut self, elapsed: Duration) -> u32 {
        self.simulation.accrue_time(elapsed);
        if !Host::day_due(&self.simulation) {
            return 0;
        }
        self.host
            .seal(
                self.world.state_mut(),
                &mut self.simulation,
                Vec::new(),
                true,
                &mut self.events,
            )
            .expect("local day due")
            .1
            .days
    }

    pub(super) fn set_paused(&mut self, paused: bool) {
        if self.simulation.clock().is_paused() != paused {
            self.apply_control(Control::Pause(paused));
        }
    }

    pub(super) fn set_speed(&mut self, speed: GameSpeed) {
        if self.simulation.clock().speed() != speed {
            self.apply_control(Control::Speed(speed.level()));
        }
    }

    fn apply_control(&mut self, control: Control) {
        self.host
            .seal(
                self.world.state_mut(),
                &mut self.simulation,
                vec![control],
                false,
                &mut self.events,
            )
            .expect("validated local clock control");
    }

    pub(super) fn execute(
        &mut self,
        command: Command,
        player: &str,
        events: bool,
    ) -> CommandResult {
        if ViewSeat(Some(1)).country(self.host.seats()) != Some(player) {
            return Err(("session.not_started", "当前没有该玩家国家".into()));
        }
        let subject = CommandSubject::from_command(&self.world, &command);
        let sequence = self.host.sequence(1).unwrap() + 1;
        self.host
            .submit(
                1,
                Proposal {
                    generation: self.host.generation(),
                    seat: 1,
                    sequence,
                    command,
                },
            )
            .map_err(|error| ("session.command_rejected", error.to_string()))?;
        let (_, mut outcome) = self
            .host
            .seal_local(
                self.world.state_mut(),
                &mut self.simulation,
                Vec::new(),
                false,
                events.then_some(&mut self.events),
            )
            .expect("accepted local input");
        outcome.receipts.pop().unwrap().result.map_err(|error| {
            (
                error.error_code(),
                player_command(&self.world, player, &subject, &error),
            )
        })
    }

    pub(super) fn save(
        &self,
        path: &Path,
        compress: bool,
        directory: String,
        manual_date: bool,
        bookmark: String,
    ) -> Result<(), String> {
        let game = self.player.as_deref().map_or_else(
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
        )
        .write(path, compress)
    }

    fn collect_events(&mut self) -> Vec<(GameDate, EventKind)> {
        let mut received = Vec::new();
        if let Some(history) = &mut self.history {
            if self.events.latest_seq() != 0 {
                let history = Arc::make_mut(history);
                for event in self.events.drain() {
                    if country_event_parties(&event.kind).is_some() {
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
                country_event_parties(&event.kind)
                    .is_some()
                    .then_some((event.date, event.kind))
            }));
        }
        received
    }

    fn commit(&mut self, previous_player: Option<String>, at: Instant) -> Update {
        let player_changed = previous_player != self.player;
        if player_changed {
            // 单机调试换国开启新的本地世代。联机移交只走 Control::Assign。
            self.host = new_local_host(&mut self.world, self.player.as_deref())
                .expect("debug selected an existing country");
        }
        let mut events = Vec::new();
        if let Some(history) = &self.history
            && self.debug_cursor != history.events.latest_seq()
        {
            events.extend(
                history
                    .events
                    .query(self.debug_cursor, None, None)
                    .filter(|event| country_event_parties(&event.kind).is_some())
                    .map(|event| (event.date, event.kind.clone())),
            );
        }
        events.extend(self.collect_events());
        let control_changed = self.world.state_mut().take_control_changed();
        let dirty = self.world.state_mut().take_change_log();
        let world = (player_changed || control_changed || !dirty.domains.is_empty())
            .then(|| self.world.state().clone());
        Update {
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
            events,
        }
    }
}

pub(super) struct Update {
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
    events: Vec<(GameDate, EventKind)>,
}

pub(super) fn merge_dirty(pending: &mut WorldChangeLog, new: WorldChangeLog) {
    pending.revision = new.revision;
    pending.domains.insert(new.domains);
    pending.countries.extend(new.countries);
    pending.provinces.extend(new.provinces);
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
    pub update: Option<Update>,
    pub receipts: Vec<(i64, Receipt)>,
}

impl Published {
    fn commit(&mut self, mut next: Update) -> Option<World> {
        let mut retired = None;
        if let Some(previous) = self.update.take() {
            if next.world.is_none() {
                next.world = previous.world;
            } else {
                retired = previous.world;
            }
            next.control_changed |= previous.control_changed;
            next.player_changed |= previous.player_changed;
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
            worker: Some(worker),
        })
    }

    fn send(&self, exclude_duration: bool, job: Job) -> bool {
        self.sender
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
        Some((value, std::mem::take(&mut *self.published.lock().unwrap())))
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
        self.notify(|_| {});
        if let Some(worker) = self.worker.take() {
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
            if state.advance(Duration::ZERO) == 0 {
                continue;
            }
            None
        };
        let update = state.commit(player, accounted_through);
        let retired = {
            let mut output = output.lock().unwrap();
            let retired = output.commit(update);
            if let Some(complete) = complete {
                complete(&mut output);
            }
            retired
        };
        drop(retired);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use augustus_core::{DirtyDomains, GameSpeed, SavedGame};

    #[test]
    fn local_debug_and_wall_clock_stop_cleanly_at_calendar_end() {
        use crate::session::debug_runtime_mutation;
        use serde_json::{Map, Value};

        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot/tests/fixtures/m15_world");
        let opening = OpeningWorld::load(fixture).unwrap();
        let start = GameDate::new(i16::MAX, 12, 30).unwrap();
        let last = GameDate::new(i16::MAX, 12, 31).unwrap();
        let mut state = State::new(
            opening,
            Simulation::new(start),
            Some("FRA".into()),
            Some(Arc::default()),
            false,
            false,
        )
        .unwrap();
        let yesman = Map::from_iter([("line".into(), Value::from("yesman on"))]);
        debug_runtime_mutation(&mut state, "debug_exec", &yesman).unwrap();
        assert!(state.world.state().yesman_enabled());
        assert!(
            state
                .execute(
                    Command::SetArmyMaintenance {
                        country: "FRA".into(),
                        ratio_permille: 750,
                    },
                    "FRA",
                    true,
                )
                .is_ok()
        );
        assert_eq!(state.simulation.clock().date(), start);
        state.set_speed(GameSpeed::Four);
        state.set_paused(false);
        state.simulation.accrue_time(Duration::from_millis(50));
        let progress = state.simulation.clock().day_fraction();
        assert!(progress > 0.);
        state.set_paused(true);
        assert_eq!(state.advance(Duration::from_secs(1)), 0);
        assert_eq!(state.simulation.clock().day_fraction(), progress);
        state.set_paused(false);
        let days = Map::from_iter([("days".into(), Value::from(1))]);
        debug_runtime_mutation(&mut state, "advance", &days).unwrap();
        assert_eq!(state.simulation.clock().date(), last);
        assert_eq!(state.advance(Duration::from_millis(200)), 0);
        state.set_paused(false);
        assert!(state.simulation.clock().is_paused());
        assert_eq!(state.simulation.clock().day_fraction(), 0.);
    }

    #[test]
    fn busy_worker_does_not_block_poll_and_commits_commands_before_save_in_fifo_order() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot/tests/fixtures/m15_world");
        let mut opening = OpeningWorld::load(fixture).unwrap();
        opening.state_mut().track_player_visibility(Some("FRA"));
        // Settling December 1 as well catches a partial publication between the clock and finances.
        let start = GameDate::new(1444, 11, 30).unwrap();
        let mut serial = opening.state().clone();
        let mut serial_clock = Simulation::new(start);
        let loan = Command::TakeLoan {
            country: "FRA".into(),
        };
        serial.execute(loan.clone(), start).unwrap();
        serial_clock.set_speed(GameSpeed::Five);
        serial_clock.set_paused(false);
        assert_eq!(
            serial_clock.advance_one_day_for(&mut serial, Duration::ZERO, Some("FRA")),
            1
        );
        serial_clock.set_paused(true);

        let runtime = Runtime::start(
            State::new(
                opening,
                Simulation::new(start),
                Some("FRA".into()),
                None,
                false,
                true,
            )
            .unwrap(),
        )
        .unwrap();
        let (entered, ready) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        assert!(runtime.enqueue(1, false, move |state| {
            entered.send(()).unwrap();
            // The timeout also lets a broken blocking-poll implementation fail instead of hanging.
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            Receipt::Command(state.execute(loan, "FRA", true))
        }));
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(runtime.poll().unwrap().update.is_none());
        assert!(runtime.enqueue(2, false, |state| {
            state.set_speed(GameSpeed::Five);
            state.set_paused(false);
            assert_eq!(state.advance(Duration::ZERO), 1);
            state.set_paused(true);
            Receipt::Debug(Ok(Reply::from(serde_json::Value::Null)))
        }));
        release.send(()).unwrap();
        let (saved, published) = runtime
            .call(true, |state| {
                SavedGame::capture(state.world.state(), &state.simulation, "FRA")
            })
            .unwrap();
        assert_eq!(
            published
                .receipts
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(matches!(&published.receipts[0].1, Receipt::Command(Ok(_))));
        let mut committed = published.update.unwrap();
        assert_eq!(
            committed.simulation.clock().date(),
            GameDate::new(1444, 12, 1).unwrap()
        );
        assert!(committed.simulation.clock().is_paused());
        assert!(committed.dirty.month_ticked);
        assert!(
            committed
                .dirty
                .domains
                .contains(DirtyDomains::CLOCK | DirtyDomains::TREASURY)
        );
        assert_eq!(committed.take_events().count(), 0);
        let actual = committed.world.unwrap();
        let expected = SavedGame::capture(&serial, &serial_clock, "FRA");
        assert_eq!(
            serde_json::to_vec(&saved).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
        let reloaded = saved.restore(&actual).unwrap();
        assert_eq!(
            reloaded.simulation.clock().date(),
            serial_clock.clock().date()
        );
        assert!(reloaded.simulation.clock().is_paused());
        assert_eq!(
            reloaded.world.country("FRA").unwrap().finances.treasury(),
            actual.country("FRA").unwrap().finances.treasury()
        );
        assert!(runtime.poll().unwrap().receipts.is_empty());
    }
}
