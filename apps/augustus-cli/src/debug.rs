// SPDX-License-Identifier: GPL-3.0-only

//! In-process game session shared by the MCP tools and the CLI tests.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
};

use augustus_core::debug::{
    DebugContext, DebugError, DebugOutcome, execute_debug, parse_console_line,
};
use augustus_core::{
    CommandOutcome, EventSink, EventType, ModifierKey, PeaceAiDecision, SAVE_SCHEMA_VERSION,
    SaveCodec, SaveEnvelope, SavedGame, Simulation, SimulationEvent, WarAiDecision, World,
};
use augustus_eu4::world::OpeningWorld;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::{
    command_args::{self, Args},
    state_reports as report,
};

mod console;
mod legal;
#[cfg(test)]
pub(crate) mod tests;

const HISTORY: usize = 512;
const MAX_ADVANCE_DAYS: u32 = 3650;

pub(crate) type Result<T = Value> = std::result::Result<T, Failure>;

#[derive(Debug)]
pub(crate) struct Failure {
    pub code: &'static str,
    pub message: String,
}

impl Failure {
    pub fn new(code: &'static str, message: impl ToString) -> Self {
        Self {
            code,
            message: message.to_string(),
        }
    }

    pub fn not_started() -> Self {
        Self::new("session.not_started", "Start a headless session first")
    }
}

pub(crate) struct Reply {
    pub data: Value,
    pub events: Vec<SimulationEvent>,
}

impl From<Value> for Reply {
    fn from(data: Value) -> Self {
        Self {
            data,
            events: Vec::new(),
        }
    }
}

pub(crate) struct RunningGame {
    world: World,
    simulation: Simulation,
    opening_date: augustus_core::GameDate,
    player: Option<String>,
    content_root: PathBuf,
    pub debug_dir: Option<PathBuf>,
    debug_enabled: bool,
    debug_tainted: bool,
    events: EventSink,
    decisions: VecDeque<AiRecord>,
    ai_seq: u64,
    country_names: BTreeMap<String, String>,
    province_names: BTreeMap<u32, String>,
}

#[derive(Serialize)]
struct AiRecord {
    seq: u64,
    #[serde(flatten)]
    decision: AiDecision,
}

#[derive(Serialize)]
#[serde(tag = "phase", content = "decision", rename_all = "snake_case")]
enum AiDecision {
    Peace(PeaceAiDecision),
    War(WarAiDecision),
}

impl AiDecision {
    fn country(&self) -> &str {
        match self {
            Self::Peace(decision) => &decision.country,
            Self::War(decision) => &decision.country,
        }
    }
}

impl RunningGame {
    pub fn open(
        content_root: PathBuf,
        country: String,
        debug_dir: Option<PathBuf>,
        debug_enabled: bool,
    ) -> Result<Self> {
        let opening = OpeningWorld::load(&content_root)
            .map_err(|e| Failure::new("session.open_failed", e))?;
        if !opening
            .country_summary(&country)
            .is_some_and(|summary| summary.provinces != 0)
        {
            return Err(Failure::new(
                "session.invalid_country",
                format!("{country} must own a province at the opening date"),
            ));
        }
        let countries = opening
            .state()
            .countries()
            .keys()
            .map(|tag| (tag.clone(), opening.display_name(tag)))
            .collect();
        let provinces = opening
            .state()
            .provinces()
            .keys()
            .map(|&id| (id, opening.province_name(id)))
            .collect();
        let mut session = Self::new(
            opening.state().clone(),
            Simulation::new(opening.start_date()),
            country,
            content_root,
            debug_enabled,
        );
        session.debug_dir = debug_dir;
        session.country_names = countries;
        session.province_names = provinces;
        Ok(session)
    }

    fn new(
        world: World,
        simulation: Simulation,
        country: String,
        content_root: PathBuf,
        debug_enabled: bool,
    ) -> Self {
        Self {
            world,
            opening_date: simulation.clock().date(),
            simulation,
            player: Some(country),
            content_root,
            debug_dir: None,
            debug_enabled,
            debug_tainted: false,
            events: EventSink::default(),
            decisions: VecDeque::new(),
            ai_seq: 0,
            country_names: BTreeMap::new(),
            province_names: BTreeMap::new(),
        }
    }

    pub fn status(&self) -> Value {
        json!({"mode": "headless", "country": self.player, "clock": report::clock_report(&self.simulation),
            "debug_enabled": self.debug_enabled, "debug_tainted": self.debug_tainted,
            "latest_seq": self.events.latest_seq(), "latest_ai_seq": self.ai_seq})
    }

    pub fn save(&self, path: &Path) -> Result {
        let envelope = SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            opening_date: self.opening_date,
            content_root: self.content_root.to_string_lossy().into_owned(),
            debug_tainted: self.debug_tainted,
            game: SavedGame::capture(&self.world, &self.simulation, self.player()?),
        };
        let path = if path.parent() == Some(Path::new("")) {
            Path::new(".").join(path)
        } else {
            path.to_path_buf()
        };
        SaveCodec::write_atomic(&path, &envelope).map_err(|e| Failure::new(e.error_code(), e))?;
        Ok(self.status())
    }

    pub fn load(&mut self, path: &Path) -> Result {
        let envelope = SaveCodec::read_file(path).map_err(|e| Failure::new(e.error_code(), e))?;
        let restored = envelope
            .game
            .restore(&self.world)
            .map_err(|e| Failure::new(e.error_code(), e))?;
        self.world = restored.world;
        self.simulation = restored.simulation;
        self.opening_date = envelope.opening_date;
        self.player = Some(restored.player_country);
        self.debug_tainted = envelope.debug_tainted;
        // A load starts a new timeline. Return the reset cursors in status().
        self.events = EventSink::default();
        self.decisions.clear();
        self.ai_seq = 0;
        Ok(self.status())
    }

    fn player(&self) -> Result<&str> {
        self.player.as_deref().ok_or_else(|| {
            Failure::new(
                "session.no_player",
                "Select a player country to perform this action",
            )
        })
    }

    pub fn execute(&mut self, kind: &str, args: &Map<String, Value>) -> Result<Reply> {
        let command = command_args::decode(kind, args, self.player()?)?;
        let since = self.events.latest_seq();
        let outcome = self
            .world
            .execute_with_events(
                command,
                self.simulation.clock().date(),
                Some(&mut self.events),
            )
            .map_err(|e| Failure::new(e.error_code(), e))?;
        let data = match outcome {
            CommandOutcome::Applied => json!({}),
            CommandOutcome::ArmySplit { new_army_id } => json!({"new_army_id": new_army_id}),
        };
        Ok(Reply {
            data,
            events: self.events.query(since, None, None).cloned().collect(),
        })
    }

    pub fn advance(&mut self, days: u32, stop_on: &[EventType]) -> Result<Reply> {
        if days > MAX_ADVANCE_DAYS {
            return Err(Failure::new(
                "advance.invalid_days",
                format!("Advance accepts at most {MAX_ADVANCE_DAYS} days"),
            ));
        }
        let mut advanced = 0;
        let mut events = Vec::new();
        let mut reason = json!("completed");
        while advanced < days {
            let mut daily = augustus_cli::daily_events(&self.world);
            let result = self.simulation.advance_days_with_events(
                &mut self.world,
                1,
                self.player.as_deref(),
                Some(&mut daily),
            );
            if result.days == 0 {
                reason = json!("calendar_limit");
                break;
            }
            advanced += result.days;
            let mut matched = None;
            for event in daily.query(0, None, None) {
                let kind = event.kind.event_type();
                if stop_on.contains(&kind) {
                    matched.get_or_insert(kind);
                }
                self.events.push(event.date, event.kind.clone());
                events.push(SimulationEvent {
                    seq: self.events.latest_seq(),
                    ..event.clone()
                });
            }
            for decision in result
                .peace_decisions
                .into_iter()
                .map(AiDecision::Peace)
                .chain(result.decisions.into_iter().map(AiDecision::War))
            {
                self.ai_seq += 1;
                if self.decisions.len() == HISTORY {
                    self.decisions.pop_front();
                }
                self.decisions.push_back(AiRecord {
                    seq: self.ai_seq,
                    decision,
                });
            }
            if let Some(kind) = matched {
                reason = json!(kind);
                break;
            }
        }
        Ok(Reply {
            data: json!({"days": advanced, "stop_reason": reason, "clock": report::clock_report(&self.simulation),
            "latest_seq": self.events.latest_seq(), "latest_ai_seq": self.ai_seq}),
            events,
        })
    }

    pub fn poll(
        &self,
        since_seq: u64,
        since_ai_seq: u64,
        country: Option<&str>,
        types: &[EventType],
    ) -> Reply {
        let oldest_seq = self
            .events
            .query(0, None, None)
            .next()
            .map(|event| event.seq);
        let oldest_ai_seq = self.decisions.front().map(|record| record.seq);
        let events = self
            .events
            .query(since_seq, country, None)
            .filter(|event| types.is_empty() || types.contains(&event.kind.event_type()))
            .cloned()
            .collect();
        let decisions: Vec<_> = self
            .decisions
            .iter()
            .filter(|record| {
                record.seq > since_ai_seq
                    && country.is_none_or(|tag| record.decision.country() == tag)
            })
            .collect();
        Reply {
            data: json!({"latest_seq": self.events.latest_seq(), "oldest_seq": oldest_seq,
            "events_truncated": oldest_seq.is_some_and(|oldest| since_seq < oldest - 1),
            "latest_ai_seq": self.ai_seq, "oldest_ai_seq": oldest_ai_seq,
            "ai_decisions_truncated": oldest_ai_seq.is_some_and(|oldest| since_ai_seq < oldest - 1),
            "ai_decisions": decisions}),
            events,
        }
    }

    pub fn debug_exec(
        &mut self,
        line: Option<&str>,
        kind: Option<&str>,
        args: &Map<String, Value>,
    ) -> Result<Reply> {
        let mut ctx = DebugContext::when_enabled(
            self.debug_enabled,
            &mut self.world,
            &mut self.simulation,
            &mut self.player,
            &mut self.debug_tainted,
        )
        .map_err(debug_failure)?;
        let command = match (line, kind) {
            (Some(line), None) if args.is_empty() => {
                parse_console_line(line).map_err(debug_failure)?
            }
            (None, Some(kind)) => console::decode(kind, args)?,
            _ => return Err(debug_failure(DebugError::InvalidSyntax)),
        };
        let outcome = execute_debug(&mut ctx, command).map_err(debug_failure)?;
        let mut reply = Reply::from(
            json!({"outcome": outcome, "debug_tainted": self.debug_tainted, "country": self.player}),
        );
        if let DebugOutcome::Advanced {
            event_count,
            events,
            ..
        } = outcome
        {
            // Core debug steps return their own bounded event history. Reassign retained
            // events to this session's sequence before exposing them to poll_events.
            reply.data["events_truncated"] = json!(event_count > events.len() as u64);
            reply.events = events
                .into_iter()
                .map(|event| {
                    self.events.push(event.date, event.kind.clone());
                    SimulationEvent {
                        seq: self.events.latest_seq(),
                        ..event
                    }
                })
                .collect();
            let report = &mut reply.data["outcome"];
            report
                .as_object_mut()
                .expect("debug outcome is an object")
                .remove("events");
        }
        Ok(reply)
    }

    fn country(&self, tag: &str) -> Result {
        report::country_report(
            &self.world,
            tag,
            self.country_names.get(tag).map_or(tag, String::as_str),
        )
        .map_err(|e| Failure::new("query.unknown_country", e))
    }

    pub fn observe(&self) -> Value {
        let world = &self.world;
        let player = self.player.as_deref();
        let mut uncored = Vec::new();
        let mut neighbors = BTreeSet::new();
        if let Some(tag) = player {
            for (&id, province) in world
                .provinces()
                .iter()
                .filter(|(_, province)| province.owner.as_deref() == Some(tag))
            {
                if !province.cores.contains(tag) {
                    uncored.push(json!({"province_id": id, "coring": province.coring}));
                }
                for neighbor in world
                    .land_neighbors(id)
                    .into_iter()
                    .flat_map(|edges| edges.keys())
                {
                    if let Some(owner) = world
                        .province(*neighbor)
                        .and_then(|p| p.owner.as_deref())
                        .filter(|owner| *owner != tag)
                    {
                        neighbors.insert(owner);
                    }
                }
            }
        }
        let mut hints = Vec::new();
        if let Some(tag) = player {
            if let Some(budget) = world
                .country_monthly_budget(tag)
                .filter(|budget| budget.balance() < augustus_core::Money::ZERO)
            {
                hints.push(json!({"code": "budget.deficit", "monthly_balance": budget.balance()}));
            }
            if !uncored.is_empty() {
                hints.push(json!({"code": "province.uncored", "count": uncored.len()}));
            }
            let idle: Vec<_> = world
                .armies()
                .iter()
                .filter(|(_, army)| {
                    army.country == tag && army.movement.is_none() && army.battle_id().is_none()
                })
                .map(|(&id, _)| id)
                .collect();
            if !idle.is_empty() {
                hints.push(json!({"code": "army.idle", "army_ids": idle}));
            }
        }
        let mut event_counts = BTreeMap::new();
        for event in self.events.query(0, player, None) {
            *event_counts
                .entry(event_type_name(event.kind.event_type()))
                .or_insert(0usize) += 1;
        }
        let wars: Vec<_> = player
            .into_iter()
            .flat_map(|tag| world.wars_of(tag))
            .map(report::war_value)
            .collect();
        let battles: Vec<_> = world
            .battles()
            .values()
            .filter(|battle| {
                player.is_none_or(|tag| {
                    (0..=1).flat_map(|side| battle.side_armies(side)).any(|id| {
                        world
                            .armies()
                            .get(id)
                            .is_some_and(|army| army.country == tag)
                    })
                })
            })
            .map(report::battle_value)
            .collect();
        json!({"session": self.status(), "player": player.and_then(|tag| self.country(tag).ok()), "wars": wars,
            "battles": battles, "neighbors": neighbors, "uncored_provinces": uncored, "recent_event_counts": event_counts, "hints": hints})
    }

    pub fn query(&self, kind: &str, values: &Map<String, Value>) -> Result {
        let world = &self.world;
        let date = self.simulation.clock().date();
        let args = Args::new(values, "query.invalid_argument");
        let tag = || -> Result<String> {
            args.optional("tag")?
                .map_or_else(|| self.player().map(str::to_owned), Ok)
        };
        match kind {
            "clock" => Ok(report::clock_report(&self.simulation)),
            "country" => self.country(&tag()?),
            "province" => {
                let id: u32 = args.required("id")?;
                let fallback = id.to_string();
                report::province_report(
                    world,
                    id,
                    self.province_names.get(&id).unwrap_or(&fallback),
                    date,
                )
                .map_err(|e| Failure::new("query.unknown_province", e))
            }
            "armies" => match args.optional("id")? {
                Some(id) => report::army_report(world, id, date)
                    .map_err(|e| Failure::new("query.unknown_army", e)),
                None => {
                    report::armies_report(world, args.optional::<String>("tag")?.as_deref(), date)
                        .map_err(|e| Failure::new("query.unknown_country", e))
                }
            },
            "battles" => match args.optional("id")? {
                Some(id) => report::battle_report(world, id)
                    .map_err(|e| Failure::new("query.unknown_battle", e)),
                None => Ok(report::battles_report(world)),
            },
            "peace" => {
                report::peace_report(world, &tag()?, &args.required::<String>("enemy")?, date)
                    .map_err(|e| Failure::new(e.error_code(), e))
            }
            "modifiers" => {
                let key: ModifierKey = args.required("key")?;
                match args.optional("province_id")? {
                    Some(id) => world
                        .province_modifier_breakdown(id, key)
                        .map(|value| json!(value))
                        .ok_or_else(|| {
                            Failure::new(
                                "query.unknown_province",
                                format!("Unknown province: {id}"),
                            )
                        }),
                    None => {
                        let country = tag()?;
                        world
                            .country_modifier_breakdown(&country, key)
                            .map(|value| json!(value))
                            .ok_or_else(|| {
                                Failure::new(
                                    "query.unknown_country",
                                    format!("Unknown country: {country}"),
                                )
                            })
                    }
                }
            }
            "world_summary" => {
                let wars = world
                    .countries()
                    .keys()
                    .flat_map(|tag| world.wars_of(tag).filter(move |war| war.attacker() == tag))
                    .count();
                Ok(
                    json!({"clock": report::clock_report(&self.simulation), "countries": world.countries().len(),
                    "provinces": world.provinces().len(), "armies": world.armies().len(), "battles": world.battles().len(), "wars": wars}),
                )
            }
            _ => Err(Failure::new(
                "query.unknown_kind",
                format!("Unsupported query: {kind}"),
            )),
        }
    }
}

fn debug_failure(error: DebugError) -> Failure {
    Failure::new(error.error_code(), error)
}

fn event_type_name(kind: EventType) -> String {
    match json!(kind) {
        Value::String(name) => name,
        _ => unreachable!("event types are strings"),
    }
}
