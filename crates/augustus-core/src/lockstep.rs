// SPDX-License-Identifier: GPL-3.0-only

//! 主机封帧、连续重放与检查点。显示视角和本机计时不决定命令或日结内容。

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{
    Command, CommandError, CommandOutcome, EventSink, GameClock, GameSpeed, SavedGame, Simulation,
    World,
};

pub(crate) mod fingerprint;
pub use fingerprint::{StateFingerprint, content_fingerprint};

// Checkpoints validate the simulation protocol separately from the save schema.
pub const PROTOCOL_VERSION: u32 = 76;
pub const RULES_VERSION: u32 = 75;
pub const RANDOM_VERSION: u32 = 1;
pub type SeatId = u32;
pub type PeerId = u32;
pub type SeatRoster = BTreeMap<SeatId, Seat>;

/// 固定的发令国家与当前操作它的对端。无对端时由启用的 AI 接管。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    pub country: String,
    pub peer: Option<PeerId>,
}

/// 本地展示选择，不参与封帧、日结和存档。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewSeat(pub Option<SeatId>);

impl ViewSeat {
    pub fn country(self, seats: &SeatRoster) -> Option<&str> {
        Some(seats.get(&self.0?)?.country.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub generation: u64,
    pub seat: SeatId,
    pub sequence: u64,
    pub command: Command,
}

/// 主机控制。席位移交从下一帧起授权，水位不清零。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Pause(bool),
    /// 速度档位 1–5；联机仅由主机封帧决定何时推进。
    Speed(u32),
    Assign {
        seat: SeatId,
        peer: Option<PeerId>,
    },
}

/// 帧内先按清单发令，再应用主机控制，最后按需推进一天。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedFrame {
    pub generation: u64,
    pub number: u64,
    pub commands: Vec<Proposal>,
    pub controls: Vec<Control>,
    pub advance: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CommandReceipt {
    pub seat: SeatId,
    pub sequence: u64,
    pub result: Result<(CommandOutcome, bool), CommandError>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FrameOutcome {
    pub frame: u64,
    pub days: u32,
    pub receipts: Vec<CommandReceipt>,
}

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("session generation {actual} does not match {expected}")]
    Generation { expected: u64, actual: u64 },
    #[error("unknown seat {0}")]
    UnknownSeat(SeatId),
    #[error("invalid or repeated country in the roster: {0}")]
    SeatCountry(String),
    #[error("peer does not control seat {0}")]
    Peer(SeatId),
    #[error("command actor does not control seat {0}")]
    Actor(SeatId),
    #[error("seat {seat} already accepted input {sequence}")]
    DuplicateInput { seat: SeatId, sequence: u64 },
    #[error("seat {seat} expected input {expected}, received {actual}")]
    InputGap {
        seat: SeatId,
        expected: u64,
        actual: u64,
    },
    #[error("frame or input number exceeds the session range")]
    CounterLimit,
    #[error("regiment count exceeds the command range")]
    CommandRange,
    #[error("expected frame {expected}, received {actual}")]
    FrameGap { expected: u64, actual: u64 },
    #[error("conflicting copies of buffered frame {0}")]
    FrameConflict(u64),
    #[error("frame {0} exceeds the receive window; request a checkpoint")]
    ReceiveWindow(u64),
    #[error("frame {0} is outside the retained log; request a checkpoint")]
    History(u64),
    #[error("cannot advance a paused or exhausted calendar")]
    CannotAdvance,
    #[error("unsupported game speed {0}")]
    Speed(u32),
    #[error("debug yesman is incompatible with a replayable session")]
    DebugRules,
    #[error("seal pending inputs before capturing a checkpoint")]
    PendingInput,
    #[error("checkpoint version or input watermarks are invalid")]
    Checkpoint,
    #[error(transparent)]
    Save(#[from] crate::SaveError),
    #[error("could not encode authoritative state: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("authoritative state contains a binary floating-point value")]
    FloatingPoint,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FrameState {
    generation: u64,
    last_frame: u64,
    seats: SeatRoster,
    water: BTreeMap<SeatId, u64>,
    ai_enabled: bool,
}

impl FrameState {
    fn control_roster(&self, world: &World) -> crate::campaign::ControlRoster {
        world.control_roster(
            self.ai_enabled,
            self.seats
                .values()
                .map(|s| (s.country.as_str(), s.peer.is_some())),
        )
    }
    fn seat_for_peer(&self, peer: PeerId) -> Option<SeatId> {
        self.seats
            .iter()
            .find_map(|(&id, seat)| (seat.peer == Some(peer)).then_some(id))
    }

    fn generation_is(&self, actual: u64) -> Result<(), FrameError> {
        if self.generation != actual {
            return Err(FrameError::Generation {
                expected: self.generation,
                actual,
            });
        }
        Ok(())
    }

    fn validate_roster(&self, world: &World) -> Result<(), FrameError> {
        let mut countries = BTreeSet::new();
        for seat in self.seats.values() {
            if world.country(&seat.country).is_none() || !countries.insert(&seat.country) {
                return Err(FrameError::SeatCountry(seat.country.clone()));
            }
        }
        if self.seats.keys().ne(self.water.keys()) {
            return Err(FrameError::Checkpoint);
        }
        Ok(())
    }

    fn check_input(&self, proposal: &Proposal, seen: u64) -> Result<(), FrameError> {
        self.generation_is(proposal.generation)?;
        let seat = &self.seats[&proposal.seat];
        if seat.peer.is_none() || seat.country != proposal.command.actor_country() {
            return Err(FrameError::Actor(proposal.seat));
        }
        if let Command::SplitArmy { count, .. } = proposal.command
            && u32::try_from(count).is_err()
        {
            return Err(FrameError::CommandRange);
        }
        if proposal.sequence <= seen {
            return Err(FrameError::DuplicateInput {
                seat: proposal.seat,
                sequence: proposal.sequence,
            });
        }
        let expected = next_number(seen)?;
        if proposal.sequence != expected {
            return Err(FrameError::InputGap {
                seat: proposal.seat,
                expected,
                actual: proposal.sequence,
            });
        }
        Ok(())
    }

    fn validate(&self, frame: &SealedFrame, simulation: &Simulation) -> Result<(), FrameError> {
        self.generation_is(frame.generation)?;
        let expected = next_number(self.last_frame)?;
        if frame.number != expected {
            return Err(FrameError::FrameGap {
                expected,
                actual: frame.number,
            });
        }
        let mut accepted = BTreeMap::new();
        for input in &frame.commands {
            let seen = self
                .water
                .get(&input.seat)
                .ok_or(FrameError::UnknownSeat(input.seat))?;
            let seen = accepted.entry(input.seat).or_insert(*seen);
            self.check_input(input, *seen)?;
            *seen = input.sequence;
        }
        let mut paused = simulation.clock().is_paused();
        for control in &frame.controls {
            match *control {
                Control::Pause(value) => paused = value,
                Control::Speed(speed) if GameSpeed::from_level(speed).is_none() => {
                    return Err(FrameError::Speed(speed));
                }
                Control::Assign { seat, .. } if !self.seats.contains_key(&seat) => {
                    return Err(FrameError::UnknownSeat(seat));
                }
                _ => {}
            }
        }
        if frame.advance && (paused || simulation.clock().date().checked_add_days(1).is_none()) {
            return Err(FrameError::CannotAdvance);
        }
        Ok(())
    }

    fn apply(
        &mut self,
        world: &mut World,
        simulation: &mut Simulation,
        frame: &SealedFrame,
        mut sink: Option<&mut EventSink>,
    ) -> Result<FrameOutcome, FrameError> {
        self.validate(frame, simulation)?;
        let date = simulation.clock().date();
        let mut cursor = world.identity_events().len();
        let mut receipts = Vec::with_capacity(frame.commands.len());
        for input in &frame.commands {
            let command_humans = self
                .seats
                .values()
                .filter(|s| s.peer.is_some())
                .map(|s| s.country.as_str())
                .collect::<Vec<_>>();
            let moving = match input.command {
                Command::MoveArmy { army_id, .. } | Command::AppendArmyWaypoint { army_id, .. } => {
                    Some(army_id)
                }
                _ => None,
            };
            fn movement(world: &World, id: u32) -> Option<&crate::ArmyMovement> {
                world
                    .army_rows()
                    .get(&id)
                    .and_then(|army| army.movement.as_ref())
            }
            let before = moving.and_then(|id| movement(world, id)).cloned();
            let result = if self.seats[&input.seat].country != input.command.actor_country() {
                Err(CommandError::IdentityChanged)
            } else {
                world
                    .execute_order(
                        input.command.clone(),
                        date,
                        sink.as_deref_mut(),
                        self.ai_enabled.then_some(&command_humans),
                        None,
                        // 禁用 AI 只改变脚本判定，和约仍由实际在席的对手确认。
                        &command_humans,
                    )
                    .map(|outcome| {
                        let moved = moving.is_some_and(|id| before.as_ref() != movement(world, id));
                        (outcome, moved)
                    })
            };
            self.follow_identities(world, &mut cursor);
            self.water.insert(input.seat, input.sequence);
            receipts.push(CommandReceipt {
                seat: input.seat,
                sequence: input.sequence,
                result,
            });
        }
        for control in &frame.controls {
            match *control {
                Control::Pause(value) => simulation.set_paused(value),
                Control::Speed(speed) => {
                    simulation.set_speed(GameSpeed::from_level(speed).unwrap())
                }
                Control::Assign { seat, peer } => self.seats.get_mut(&seat).unwrap().peer = peer,
            }
        }
        if frame
            .controls
            .iter()
            .any(|c| matches!(c, Control::Assign { .. }))
        {
            world.apply_control(self.control_roster(world));
        }
        let days = if frame.advance {
            let humans = self
                .seats
                .values()
                .filter(|seat| seat.peer.is_some())
                .map(|seat| seat.country.as_str())
                .collect::<Vec<_>>();
            u32::from(simulation.advance_sealed_day(
                world,
                self.ai_enabled.then_some(humans.as_slice()),
                sink,
            ))
        } else {
            0
        };
        self.follow_identities(world, &mut cursor);
        self.last_frame = frame.number;
        Ok(FrameOutcome {
            frame: frame.number,
            days,
            receipts,
        })
    }

    fn follow_identities(&mut self, world: &World, cursor: &mut usize) {
        let events = world.identity_events();
        for crate::WorldEvent::IdentityChanged(edge) in &events[*cursor..] {
            for seat in self
                .seats
                .values_mut()
                .filter(|s| s.country == edge.old_instance.tag)
            {
                seat.country.clone_from(&edge.new_instance.tag);
            }
        }
        *cursor = events.len();
    }
    fn checkpoint(&self, world: &World, simulation: &Simulation) -> Result<Checkpoint, FrameError> {
        ensure_replayable(world)?;
        let clock = simulation.clock();
        let normalized = Simulation::from_clock(
            simulation.opening_date(),
            GameClock::restore(clock.date(), clock.speed(), Duration::ZERO),
        );
        Ok(Checkpoint {
            schema_version: crate::SAVE_SCHEMA_VERSION,
            protocol: PROTOCOL_VERSION,
            rules_selection: world.rules_selection().clone(),
            frame: self.clone(),
            paused: clock.is_paused(),
            game: SavedGame::capture_observing(world, &normalized),
        })
    }
}

fn next_number(last: u64) -> Result<u64, FrameError> {
    last.checked_add(1).ok_or(FrameError::CounterLimit)
}

fn ensure_replayable(world: &World) -> Result<(), FrameError> {
    if world.yesman_enabled() {
        return Err(FrameError::DebugRules);
    }
    Ok(())
}

/// 主机在模拟线程中合并已认证的提案，并按接纳顺序封好下一帧。
pub struct Host {
    state: FrameState,
    pending: Vec<Proposal>,
    history: VecDeque<SealedFrame>,
    history_limit: usize,
    local: bool,
}

impl Host {
    /// 建立网络主机。席位国必须存在且唯一；日志最多保留 `history_limit` 帧。
    pub fn new(
        world: &mut World,
        generation: u64,
        seats: SeatRoster,
        ai_enabled: bool,
        history_limit: usize,
    ) -> Result<Self, FrameError> {
        ensure_replayable(world)?;
        Self::start(world, generation, seats, ai_enabled, history_limit, false)
    }

    /// 建立单机主机：席位和对端编号均为 1；无席位时全 AI 观战。
    pub fn local(
        world: &mut World,
        generation: u64,
        player: Option<&str>,
    ) -> Result<Self, FrameError> {
        let seats = player
            .map(|country| {
                (
                    1,
                    Seat {
                        country: country.to_owned(),
                        peer: Some(1),
                    },
                )
            })
            .into_iter()
            .collect();
        Self::start(world, generation, seats, true, 0, true)
    }

    fn start(
        world: &mut World,
        generation: u64,
        seats: SeatRoster,
        ai_enabled: bool,
        history_limit: usize,
        local: bool,
    ) -> Result<Self, FrameError> {
        let water = seats.keys().copied().map(|id| (id, 0)).collect();
        let state = FrameState {
            generation,
            last_frame: 0,
            seats,
            water,
            ai_enabled,
        };
        state.validate_roster(world)?;
        world.apply_control(state.control_roster(world));
        if !local {
            world.enable_lockstep_exploration();
        }
        Ok(Self {
            state,
            pending: Vec::new(),
            history: VecDeque::new(),
            history_limit,
            local,
        })
    }

    /// 验证独立认证的 `peer` 和连续输入号，返回该提案将进入的帧号。
    pub fn submit(&mut self, peer: PeerId, proposal: Proposal) -> Result<u64, FrameError> {
        let number = self.check_submission(peer, &proposal)?;
        self.pending.push(proposal);
        Ok(number)
    }

    /// 用已认证的 `PeerId` 核对 `Proposal` 的席位、世代与连续序号，返回候选帧号，不入队。
    pub fn check_submission(&self, peer: PeerId, proposal: &Proposal) -> Result<u64, FrameError> {
        self.state.generation_is(proposal.generation)?;
        let seat = self
            .state
            .seats
            .get(&proposal.seat)
            .ok_or(FrameError::UnknownSeat(proposal.seat))?;
        if seat.peer != Some(peer) {
            return Err(FrameError::Peer(proposal.seat));
        }
        let seen = self
            .pending
            .iter()
            .rev()
            .find(|input| input.seat == proposal.seat)
            .map_or(self.state.water[&proposal.seat], |input| input.sequence);
        self.state.check_input(proposal, seen)?;
        next_number(self.state.last_frame)
    }

    /// 封好并执行一帧；规则失败写入回执，整帧结构错误时保留待封提案。
    pub fn seal(
        &mut self,
        world: &mut World,
        simulation: &mut Simulation,
        controls: Vec<Control>,
        advance: bool,
        sink: &mut EventSink,
    ) -> Result<(SealedFrame, FrameOutcome), FrameError> {
        self.seal_with_sink(world, simulation, controls, advance, Some(sink))
    }

    /// 单机沿用调用方的事件订阅选择；所有命令照常生成回执。
    pub fn seal_local(
        &mut self,
        world: &mut World,
        simulation: &mut Simulation,
        controls: Vec<Control>,
        advance: bool,
        sink: Option<&mut EventSink>,
    ) -> Result<(SealedFrame, FrameOutcome), FrameError> {
        assert!(self.local);
        self.seal_with_sink(world, simulation, controls, advance, sink)
    }

    fn seal_with_sink(
        &mut self,
        world: &mut World,
        simulation: &mut Simulation,
        controls: Vec<Control>,
        advance: bool,
        sink: Option<&mut EventSink>,
    ) -> Result<(SealedFrame, FrameOutcome), FrameError> {
        if !self.local {
            ensure_replayable(world)?;
        }
        let frame = SealedFrame {
            generation: self.state.generation,
            number: next_number(self.state.last_frame)?,
            commands: std::mem::take(&mut self.pending),
            controls,
            advance,
        };
        match self.state.apply(world, simulation, &frame, sink) {
            Ok(outcome) => {
                if self.history_limit > 0 {
                    if self.history.len() == self.history_limit {
                        self.history.pop_front();
                    }
                    self.history.push_back(frame.clone());
                }
                Ok((frame, outcome))
            }
            Err(error) => {
                self.pending = frame.commands;
                Err(error)
            }
        }
    }

    pub fn last_frame(&self) -> u64 {
        self.state.last_frame
    }

    pub fn generation(&self) -> u64 {
        self.state.generation
    }

    pub fn seats(&self) -> &SeatRoster {
        &self.state.seats
    }

    pub fn seat_for_peer(&self, peer: PeerId) -> Option<SeatId> {
        self.state.seat_for_peer(peer)
    }

    pub fn sequence(&self, seat: SeatId) -> Option<u64> {
        self.state.water.get(&seat).copied()
    }

    /// 本地主机可提交下一日时返回 true；封帧消费者不调用它。
    pub fn day_due(simulation: &Simulation) -> bool {
        simulation.clock().time_until_day() == Some(Duration::ZERO)
    }

    /// 返回 `after` 之后的连续封帧；窗口外的客户端改收检查点。
    pub fn frames_after(
        &self,
        after: u64,
    ) -> Result<impl Iterator<Item = &SealedFrame>, FrameError> {
        let oldest = self
            .history
            .front()
            .map_or(self.last_frame(), |first| first.number - 1);
        if !(oldest..=self.last_frame()).contains(&after) {
            return Err(FrameError::History(after));
        }
        Ok(self.history.iter().skip((after - oldest) as usize))
    }

    /// 在完整帧边界捕获权威状态及水位，要求待封队列为空。
    pub fn checkpoint(
        &self,
        world: &World,
        simulation: &Simulation,
    ) -> Result<Checkpoint, FrameError> {
        if !self.pending.is_empty() {
            return Err(FrameError::PendingInput);
        }
        self.state.checkpoint(world, simulation)
    }

    pub fn fingerprint(
        &self,
        world: &World,
        simulation: &Simulation,
    ) -> Result<StateFingerprint, FrameError> {
        fingerprint::state(&self.state, world, simulation)
    }
}

/// 帧边界的存档，不含本地视角、显示进度或调试数据。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Checkpoint {
    schema_version: u32,
    protocol: u32,
    rules_selection: crate::RulesSelection,
    frame: FrameState,
    paused: bool,
    game: SavedGame,
}

impl Checkpoint {
    pub fn last_frame(&self) -> u64 {
        self.frame.last_frame
    }

    pub fn generation(&self) -> u64 {
        self.frame.generation
    }

    /// 以双方已确认的内容恢复完整世界，随后可接收检查点之后的封帧。
    pub fn restore(
        self,
        content: &World,
        buffer_window: usize,
    ) -> Result<(World, Simulation, Replica), FrameError> {
        if self.schema_version != crate::SAVE_SCHEMA_VERSION || self.protocol != PROTOCOL_VERSION {
            return Err(FrameError::Checkpoint);
        }
        let restored = self
            .game
            .restore_checkpoint(content, self.rules_selection)?;
        let mut world = restored.world;
        let mut simulation = restored.simulation;
        if !restored.player_country.is_empty() {
            return Err(FrameError::Checkpoint);
        }
        self.frame.validate_roster(&world)?;
        if !world.has_control(&self.frame.control_roster(&world)) {
            return Err(FrameError::Checkpoint);
        }
        world.restore_lockstep_exploration();
        simulation.set_paused(self.paused);
        Ok((
            world,
            simulation,
            Replica {
                state: self.frame,
                buffered: BTreeMap::new(),
                buffer_window,
            },
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameArrival {
    Contiguous,
    Buffered,
    Duplicate,
}

/// 按序消费已认证主机发布的封帧，缓存缺口后的帧。
pub struct Replica {
    state: FrameState,
    buffered: BTreeMap<u64, SealedFrame>,
    buffer_window: usize,
}

impl Replica {
    /// 暂存封帧供 `apply_next` 消费；过旧或相同副本不会重放。
    pub fn insert(&mut self, frame: SealedFrame) -> Result<FrameArrival, FrameError> {
        self.state.generation_is(frame.generation)?;
        if frame.number <= self.last_frame() {
            return Ok(FrameArrival::Duplicate);
        }
        let next = next_number(self.last_frame())?;
        if frame.number - next > self.buffer_window as u64 {
            return Err(FrameError::ReceiveWindow(frame.number));
        }
        if let Some(existing) = self.buffered.get(&frame.number) {
            return if existing == &frame {
                Ok(FrameArrival::Duplicate)
            } else {
                Err(FrameError::FrameConflict(frame.number))
            };
        }
        let arrival = if frame.number == next {
            FrameArrival::Contiguous
        } else {
            FrameArrival::Buffered
        };
        self.buffered.insert(frame.number, frame);
        Ok(arrival)
    }

    /// 执行至多一帧。缺下一帧时返回 `None`，错误帧不修改该帧的世界或水位。
    pub fn apply_next(
        &mut self,
        world: &mut World,
        simulation: &mut Simulation,
        sink: &mut EventSink,
    ) -> Result<Option<FrameOutcome>, FrameError> {
        ensure_replayable(world)?;
        let next = next_number(self.last_frame())?;
        let Some(frame) = self.buffered.remove(&next) else {
            return Ok(None);
        };
        self.state
            .apply(world, simulation, &frame, Some(sink))
            .map(Some)
    }

    /// 已收到后续帧而下一帧缺失时，返回应该向主机索要的帧号。
    pub fn missing_frame(&self) -> Option<u64> {
        let next = self.last_frame().checked_add(1)?;
        (self.buffered.first_key_value()?.0 > &next).then_some(next)
    }

    pub fn last_frame(&self) -> u64 {
        self.state.last_frame
    }

    pub fn generation(&self) -> u64 {
        self.state.generation
    }

    pub fn seats(&self) -> &SeatRoster {
        &self.state.seats
    }

    pub fn seat_for_peer(&self, peer: PeerId) -> Option<SeatId> {
        self.state.seat_for_peer(peer)
    }

    pub fn sequence(&self, seat: SeatId) -> Option<u64> {
        self.state.water.get(&seat).copied()
    }

    pub fn fingerprint(
        &self,
        world: &World,
        simulation: &Simulation,
    ) -> Result<StateFingerprint, FrameError> {
        fingerprint::state(&self.state, world, simulation)
    }
}
