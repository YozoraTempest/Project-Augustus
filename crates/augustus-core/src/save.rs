// SPDX-License-Identifier: GPL-3.0-only

use std::{fs, path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::world::SavedProvinces;
use crate::{
    Country, GameClock, GameDate, GameSpeed, MilitaryState, Simulation, WarState, World, WorldError,
};

/// Save schema version used by every core save envelope.
pub const SAVE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveEnvelope {
    pub schema_version: u32,
    pub module_id: String,
    pub content_root: String,
    pub opening_date: GameDate,
    pub game: SavedGame,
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
    provinces: SavedProvinces,
    military: MilitaryState,
    #[serde(default)]
    wars: WarState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedClock {
    date: GameDate,
    speed: u32,
    // 一秒模拟进度等于一天，保留纳秒部分可避免读档丢失不足一天的进度。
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
    #[error("save war state is invalid")]
    InvalidWar,
    #[error("save world state is invalid: {0}")]
    InvalidWorld(#[from] WorldError),
}

impl SavedGame {
    pub fn capture(world: &World, simulation: &Simulation, player_country: &str) -> Self {
        let clock = simulation.clock();
        Self {
            player_country: player_country.to_owned(),
            clock: SavedClock {
                date: clock.date(),
                speed: clock.speed().multiplier(),
                progress_nanos: clock.progress().subsec_nanos(),
            },
            countries: world.countries().values().cloned().collect(),
            provinces: SavedProvinces::capture(world),
            military: world.military().clone(),
            wars: world.clone_wars(),
        }
    }

    /// 先构建完整结果，调用者只在全部成功后替换当前会话。
    pub fn restore(self, content: &World) -> Result<RestoredGame, SaveError> {
        let speed = GameSpeed::from_multiplier(self.clock.speed)
            .filter(|_| self.clock.progress_nanos < 1_000_000_000)
            .ok_or(SaveError::InvalidClock)?;
        let mut world = content.restore_state(self.countries, self.provinces, self.clock.date)?;
        // 行军是否合法依赖战争关系，必须先恢复战争。
        world.restore_wars(self.wars, self.clock.date)?;
        world.restore_military(self.military, self.clock.date)?;
        if world.country(&self.player_country).is_none() {
            return Err(SaveError::UnknownPlayer);
        }
        Ok(RestoredGame {
            player_country: self.player_country,
            simulation: Simulation::from_clock(GameClock::restore(
                self.clock.date,
                speed,
                Duration::from_nanos(u64::from(self.clock.progress_nanos)),
            )),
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
        ensure_schema_version(header.schema_version)?;
        serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)
    }

    pub fn write_atomic(path: &Path, envelope: &SaveEnvelope) -> Result<(), SaveCodecError> {
        let bytes = Self::encode_json(envelope)?;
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
            .write_all(&bytes)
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

fn ensure_schema_version(found: u32) -> Result<(), SaveCodecError> {
    if found != SAVE_SCHEMA_VERSION {
        return Err(SaveCodecError::UnsupportedSchemaVersion {
            found,
            expected: SAVE_SCHEMA_VERSION,
        });
    }
    Ok(())
}

impl SaveError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::IncompatibleContent => "save.incompatible_content",
            Self::UnknownPlayer => "save.unknown_player",
            Self::InvalidClock => "save.invalid_clock",
            Self::InvalidConstruction(_) => "save.invalid_construction",
            Self::InvalidMilitary => "save.invalid_military",
            Self::InvalidWar => "save.invalid_war",
            Self::InvalidWorld(_) => "save.invalid_world",
        }
    }
}

#[cfg(test)]
mod codec_tests {
    use std::fs;

    use super::{
        SAVE_SCHEMA_VERSION, SaveCodec, SaveCodecError, SaveEnvelope, SavedClock, SavedGame,
        SavedProvinces,
    };
    use crate::{GameDate, MilitaryState, WarState};

    fn envelope() -> SaveEnvelope {
        SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".to_owned(),
            content_root: "content".to_owned(),
            opening_date: GameDate::new(1444, 11, 11).unwrap(),
            game: SavedGame {
                player_country: "AAA".to_owned(),
                clock: SavedClock {
                    date: GameDate::new(1444, 11, 11).unwrap(),
                    speed: 1,
                    progress_nanos: 0,
                },
                countries: Vec::new(),
                provinces: SavedProvinces::default(),
                military: MilitaryState::default(),
                wars: WarState::default(),
            },
        }
    }

    #[test]
    fn v1_json_and_atomic_file_round_trip() {
        let envelope = envelope();
        let bytes = SaveCodec::encode_json(&envelope).unwrap();
        let decoded = SaveCodec::decode_json(&bytes).unwrap();
        assert_eq!(SaveCodec::encode_json(&decoded).unwrap(), bytes);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("save.json");
        SaveCodec::write_atomic(&path, &envelope).unwrap();
        let from_file = SaveCodec::read_file(&path).unwrap();
        assert_eq!(SaveCodec::encode_json(&from_file).unwrap(), bytes);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn rejects_non_v1_schema_before_decoding_payload() {
        let error = SaveCodec::decode_json(br#"{"schema_version":9}"#).unwrap_err();
        assert!(matches!(
            error,
            SaveCodecError::UnsupportedSchemaVersion {
                found: 9,
                expected: SAVE_SCHEMA_VERSION
            }
        ));
    }
}
