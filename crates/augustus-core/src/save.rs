// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tempfile::NamedTempFile;

use crate::{
    Country, DiplomacyState, GameClock, GameDate, GameSpeed, MilitaryState, MonarchPowerPool,
    Province, Simulation, WarState, World, WorldError,
};

/// Save schema version used by every core save envelope.
pub const SAVE_SCHEMA_VERSION: u32 = 4;
pub const MIN_SUPPORTED_SAVE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveEnvelope {
    pub schema_version: u32,
    pub module_id: String,
    pub content_root: String,
    pub opening_date: GameDate,
    #[serde(default, skip_serializing_if = "is_clean")]
    pub debug_tainted: bool,
    pub game: SavedGame,
}

fn is_clean(debug_tainted: &bool) -> bool {
    !debug_tainted
}

pub struct SaveCodec;

#[derive(Debug, thiserror::Error)]
pub enum SaveCodecError {
    #[error("unsupported save schema version {found}, expected {expected}")]
    UnsupportedSchemaVersion { found: u32, expected: u32 },
    #[error("failed to encode save envelope: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("failed to decode save envelope: {0}")]
    Decode(serde_json::Error),
    #[error("failed to {operation} save file: {source}")]
    Io {
        operation: &'static str,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedGame {
    player_country: String,
    clock: SavedClock,
    countries: Vec<Country>,
    provinces: BTreeMap<u32, Province>,
    military: MilitaryState,
    #[serde(default)]
    naval: crate::naval::NavalState,
    #[serde(default)]
    wars: WarState,
    #[serde(default)]
    diplomacy: DiplomacyState,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    exploration: BTreeMap<String, BTreeSet<u32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedClock {
    opening_date: GameDate,
    date: GameDate,
    speed: u32,
    // 只保留未结算日已等过的现实时间；到期的日结须在当前会话提交。
    progress_nanos: u32,
}

pub struct RestoredGame {
    pub player_country: String,
    pub simulation: Simulation,
    pub world: World,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("save content is incompatible with current country or province definitions")]
    IncompatibleContent,
    #[error("save player country does not exist")]
    UnknownPlayer,
    #[error("save clock speed or intra-day progress is invalid")]
    InvalidClock,
    #[error("save construction state is invalid for province {0}")]
    InvalidConstruction(u32),
    #[error("save military, movement, recruitment, or army identifiers are invalid")]
    InvalidMilitary,
    #[error("save naval state or routes are invalid")]
    InvalidNaval,
    #[error("save war state is invalid")]
    InvalidWar,
    #[error("save exploration references unknown countries or inactive provinces")]
    InvalidExploration,
    #[error("save world state is invalid: {0}")]
    InvalidWorld(#[from] WorldError),
}

impl SavedGame {
    pub fn capture(world: &World, simulation: &Simulation, player_country: &str) -> Self {
        let clock = simulation.clock();
        let (countries, provinces) = world.capture_entities();
        Self {
            player_country: player_country.to_owned(),
            clock: SavedClock {
                opening_date: simulation.opening_date(),
                date: clock.date(),
                speed: clock.speed().level(),
                progress_nanos: if clock.progress() < clock.speed().day_interval() {
                    clock.progress().as_nanos() as u32
                } else {
                    0
                },
            },
            countries,
            provinces,
            military: world.military().clone(),
            naval: (*world.naval).clone(),
            wars: world.clone_wars(),
            diplomacy: world.diplomacy().clone(),
            exploration: world.exploration_memory().clone(),
        }
    }

    /// Capture an observer session. An empty player tag is reserved for this mode.
    pub fn capture_observing(world: &World, simulation: &Simulation) -> Self {
        Self::capture(world, simulation, "")
    }

    /// 先构建完整结果，调用者只在全部成功后替换当前会话。
    pub fn restore(self, content: &World) -> Result<RestoredGame, SaveError> {
        self.restore_with_mode(content, false)
    }

    /// Restore a game for a session that supports a spectator without a player country.
    pub fn restore_with_observer(self, content: &World) -> Result<RestoredGame, SaveError> {
        self.restore_with_mode(content, true)
    }

    fn restore_with_mode(
        self,
        content: &World,
        allow_observer: bool,
    ) -> Result<RestoredGame, SaveError> {
        let progress = Duration::from_nanos(u64::from(self.clock.progress_nanos));
        let speed = GameSpeed::from_level(self.clock.speed)
            .filter(|speed| {
                (progress.is_zero() || progress < speed.day_interval())
                    && self.clock.opening_date <= self.clock.date
            })
            .ok_or(SaveError::InvalidClock)?;
        let mut world = content.restore_state(self.countries, self.provinces, self.clock.date)?;
        // 军队路线校验依赖已恢复的战争关系和通行权。
        world.restore_wars(self.wars, self.clock.date)?;
        world.restore_diplomacy(self.diplomacy, self.clock.date)?;
        world.restore_navy(self.naval, self.clock.date)?;
        world.restore_military(self.military, self.clock.date)?;
        if !(allow_observer && self.player_country.is_empty())
            && world.country(&self.player_country).is_none()
        {
            return Err(SaveError::UnknownPlayer);
        }
        let tracked = self.exploration.contains_key(&self.player_country);
        world.restore_exploration(self.exploration)?;
        if tracked {
            world.track_player_visibility(Some(&self.player_country));
        }
        Ok(RestoredGame {
            player_country: self.player_country,
            simulation: Simulation::from_clock(
                self.clock.opening_date,
                GameClock::restore(self.clock.date, speed, progress),
            ),
            world,
        })
    }
}

impl SaveCodecError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnsupportedSchemaVersion { .. } => "save.unsupported_schema_version",
            Self::Encode(_) => "save.encode_failed",
            Self::Decode(_) => "save.decode_failed",
            Self::Io { operation, .. } => match *operation {
                "read" => "save.read_failed",
                "write" => "save.write_failed",
                "sync" => "save.sync_failed",
                "replace" => "save.replace_failed",
                _ => "save.io_failed",
            },
        }
    }
}

impl SaveCodec {
    pub fn encode_json(envelope: &SaveEnvelope) -> Result<Vec<u8>, SaveCodecError> {
        ensure_schema_version(envelope.schema_version)?;
        serde_json::to_vec_pretty(envelope).map_err(SaveCodecError::Encode)
    }

    pub fn decode_json(bytes: &[u8]) -> Result<SaveEnvelope, SaveCodecError> {
        #[derive(Deserialize)]
        struct Header {
            schema_version: u32,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)?;
        match header.schema_version {
            SAVE_SCHEMA_VERSION => serde_json::from_slice(bytes).map_err(SaveCodecError::Decode),
            1..=3 => {
                let value = serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)?;
                let value = match header.schema_version {
                    1 => migrate_v2_to_v3(migrate_v1_to_v2(value)),
                    2 => migrate_v2_to_v3(value),
                    _ => value,
                };
                serde_json::from_value(migrate_v3_to_v4(value)).map_err(SaveCodecError::Decode)
            }
            found => Err(SaveCodecError::UnsupportedSchemaVersion {
                found,
                expected: SAVE_SCHEMA_VERSION,
            }),
        }
    }

    pub fn write_atomic(path: &Path, envelope: &SaveEnvelope) -> Result<(), SaveCodecError> {
        let bytes = Self::encode_json(envelope)?;
        Self::write_encoded_atomic(path, &bytes)
    }

    /// Replace the save at `path` with encoded bytes after writing and syncing them.
    pub fn write_encoded_atomic(path: &Path, bytes: &[u8]) -> Result<(), SaveCodecError> {
        let directory = path.parent().ok_or_else(|| SaveCodecError::Io {
            operation: "write",
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "save path has no parent",
            ),
        })?;
        let mut pending =
            NamedTempFile::new_in(directory).map_err(|source| SaveCodecError::Io {
                operation: "write",
                source,
            })?;
        use std::io::Write;
        pending
            .write_all(bytes)
            .map_err(|source| SaveCodecError::Io {
                operation: "write",
                source,
            })?;
        pending
            .as_file()
            .sync_all()
            .map_err(|source| SaveCodecError::Io {
                operation: "sync",
                source,
            })?;
        pending.persist(path).map_err(|error| SaveCodecError::Io {
            operation: "replace",
            source: error.error,
        })?;
        Ok(())
    }

    pub fn read_file(path: &Path) -> Result<SaveEnvelope, SaveCodecError> {
        let bytes = fs::read(path).map_err(|source| SaveCodecError::Io {
            operation: "read",
            source,
        })?;
        Self::decode_json(&bytes)
    }
}

// Preserve state written by later v1 builds while filling fields absent in older saves.
fn migrate_v1_to_v2(mut envelope: Value) -> Value {
    let opening_date = envelope["opening_date"].clone();
    envelope["schema_version"] = json!(2);
    let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut) else {
        return envelope;
    };
    if let Some(clock) = game.get_mut("clock").and_then(Value::as_object_mut) {
        clock.insert("opening_date".into(), opening_date);
    }
    if let Some(countries) = game.get_mut("countries").and_then(Value::as_array_mut) {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            country.entry("stability").or_insert(json!(0));
            country
                .entry("monarch_power")
                .or_insert_with(|| json!(MonarchPowerPool::default()));
            if let Some(finances) = country.get_mut("finances").and_then(Value::as_object_mut) {
                for (key, value) in [
                    ("army_maintenance_permille", json!(1000)),
                    ("loans", json!([])),
                    ("next_loan_id", json!(1)),
                    ("bankrupt_until", Value::Null),
                    ("production_remainder", json!("0")),
                    ("fort_remainder", json!("0")),
                    ("interest_remainder", json!("0")),
                ] {
                    finances.entry(key).or_insert(value);
                }
                if let Some(settlement) = finances
                    .get_mut("last_settlement")
                    .and_then(Value::as_object_mut)
                {
                    for field in ["production", "fort_maintenance", "loan_interest"] {
                        settlement.entry(field).or_insert(json!("0"));
                    }
                }
            }
        }
    }
    if let Some(provinces) = game.get_mut("provinces").and_then(Value::as_object_mut) {
        for province in provinces.values_mut().filter_map(Value::as_object_mut) {
            let owner = province.get("owner").and_then(Value::as_str);
            let cores = json!(owner.into_iter().collect::<Vec<_>>());
            for (key, value) in [
                ("cores", cores),
                ("coring", Value::Null),
                ("local_autonomy_milli", json!(0)),
                ("autonomy_changed_until", Value::Null),
                ("autonomy_action", Value::Null),
                ("fort_mothballed", json!(false)),
            ] {
                province.entry(key).or_insert(value);
            }
        }
    }
    envelope
}

fn migrate_v2_to_v3(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(3);
    let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut) else {
        return envelope;
    };
    game.entry("diplomacy").or_insert_with(|| json!({}));
    let Some(wars) = game.get_mut("wars").and_then(Value::as_object_mut) else {
        game.insert("wars".into(), json!({}));
        return envelope;
    };
    let Some(active) = wars.get_mut("active").and_then(Value::as_object_mut) else {
        return envelope;
    };
    for war in active.values_mut().filter_map(Value::as_object_mut) {
        let has_new_sides = war
            .get("attackers")
            .and_then(Value::as_object)
            .is_some_and(|side| !side.is_empty())
            || war
                .get("defenders")
                .and_then(Value::as_object)
                .is_some_and(|side| !side.is_empty());
        if has_new_sides {
            continue;
        }
        let started_on = war.get("started_on").cloned().unwrap_or(Value::Null);
        let attacker = war
            .get("attacker")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let defender = war
            .get("defender")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let (Some(attacker), Some(defender)) = (attacker, defender) {
            let participant = |tag: String| {
                (
                    tag,
                    json!({
                        "role": "leader",
                        "joined_on": started_on,
                        "overlord": null,
                    }),
                )
            };
            war.insert(
                "attackers".into(),
                Value::Object([participant(attacker)].into_iter().collect()),
            );
            war.insert(
                "defenders".into(),
                Value::Object([participant(defender)].into_iter().collect()),
            );
        }
        war.entry("attackers").or_insert_with(|| json!({}));
        war.entry("defenders").or_insert_with(|| json!({}));
        war.entry("casus_belli").or_insert_with(|| json!("no_cb"));
        war.entry("coalition_defense")
            .or_insert_with(|| json!(false));
        war.entry("battles").or_insert_with(|| json!([]));
    }
    envelope
}

fn ensure_schema_version(found: u32) -> Result<(), SaveCodecError> {
    if found != SAVE_SCHEMA_VERSION {
        return Err(SaveCodecError::UnsupportedSchemaVersion {
            found,
            expected: SAVE_SCHEMA_VERSION,
        });
    }
    Ok(())
}

fn migrate_v3_to_v4(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(SAVE_SCHEMA_VERSION);
    if let Some(clock) = envelope
        .get_mut("game")
        .and_then(|game| game.get_mut("clock"))
        .and_then(Value::as_object_mut)
    {
        let level = match clock.get("speed").and_then(Value::as_u64) {
            Some(1) => GameSpeed::Two,
            Some(2) => GameSpeed::Three,
            Some(4) => GameSpeed::Four,
            Some(8) => GameSpeed::Five,
            _ => {
                clock.insert("speed".into(), json!(0));
                return envelope;
            }
        };
        clock.insert("speed".into(), json!(level.level()));
        if let Some(progress) = clock.get("progress_nanos").and_then(Value::as_u64) {
            // V3 用十亿纳秒表示一整天；按对应新档恢复日内比例。
            let elapsed = if progress < 1_000_000_000 {
                (u128::from(progress) * level.day_interval().as_nanos() / 1_000_000_000) as u32
            } else {
                u32::MAX
            };
            clock.insert("progress_nanos".into(), json!(elapsed));
        }
    }
    envelope
}

impl SaveError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::IncompatibleContent => "save.incompatible_content",
            Self::UnknownPlayer => "save.unknown_player",
            Self::InvalidClock => "save.invalid_clock",
            Self::InvalidConstruction(_) => "save.invalid_construction",
            Self::InvalidMilitary => "save.invalid_military",
            Self::InvalidNaval => "save.invalid_naval",
            Self::InvalidWar => "save.invalid_war",
            Self::InvalidExploration => "save.invalid_exploration",
            Self::InvalidWorld(_) => "save.invalid_world",
        }
    }
}
