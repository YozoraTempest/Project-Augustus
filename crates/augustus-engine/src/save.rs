// SPDX-License-Identifier: GPL-3.0-only

use std::{fs, io::Write, path::Path};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tempfile::NamedTempFile;

use crate::time::GameDate;

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveEnvelope<T> {
    pub schema_version: u32,
    pub module_id: String,
    pub content_root: String,
    pub opening_date: GameDate,
    #[serde(default, skip_serializing_if = "is_clean")]
    pub debug_tainted: bool,
    pub game: T,
}

fn is_clean(debug_tainted: &bool) -> bool {
    !debug_tainted
}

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

pub fn encode_json_pretty<T: Serialize>(envelope: &T) -> Result<Vec<u8>, SaveCodecError> {
    serde_json::to_vec_pretty(envelope).map_err(SaveCodecError::Encode)
}

/// Decode the current schema directly and pass supported older schemas to the migrator.
pub fn decode_envelope_with_migration<T: DeserializeOwned>(
    bytes: &[u8],
    current_version: u32,
    min_supported_version: u32,
    migrate: impl FnOnce(u32, Value) -> Value,
) -> Result<SaveEnvelope<T>, SaveCodecError> {
    decode_with_migration(bytes, current_version, min_supported_version, migrate)
}

/// Modules may extend the envelope with mandatory versioned header fields.
pub fn decode_with_migration<T: DeserializeOwned>(
    bytes: &[u8],
    current_version: u32,
    min_supported_version: u32,
    migrate: impl FnOnce(u32, Value) -> Value,
) -> Result<T, SaveCodecError> {
    #[derive(Deserialize)]
    struct Header {
        schema_version: u32,
    }

    let header: Header = serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)?;
    let found = header.schema_version;
    if found == current_version {
        serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)
    } else if (min_supported_version..current_version).contains(&found) {
        let value = serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)?;
        serde_json::from_value(migrate(found, value)).map_err(SaveCodecError::Decode)
    } else {
        Err(SaveCodecError::UnsupportedSchemaVersion {
            found,
            expected: current_version,
        })
    }
}

/// Replace the save at `path` with encoded bytes after writing and syncing them.
pub fn write_encoded_atomic(path: &Path, bytes: &[u8]) -> Result<(), SaveCodecError> {
    let directory = path.parent().ok_or_else(|| SaveCodecError::Io {
        operation: "write",
        source: std::io::Error::new(std::io::ErrorKind::InvalidInput, "save path has no parent"),
    })?;
    let mut pending = NamedTempFile::new_in(directory).map_err(|source| SaveCodecError::Io {
        operation: "write",
        source,
    })?;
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

pub fn read_bytes(path: &Path) -> Result<Vec<u8>, SaveCodecError> {
    fs::read(path).map_err(|source| SaveCodecError::Io {
        operation: "read",
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_format_and_atomic_replacement() {
        let mut envelope = SaveEnvelope {
            schema_version: 2,
            module_id: "sample".to_owned(),
            content_root: "content".to_owned(),
            opening_date: GameDate::new(10, 1, 1).unwrap(),
            debug_tainted: true,
            game: 42,
        };
        let bytes = encode_json_pretty(&envelope).unwrap();
        let header = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap();
        assert_eq!(header["schema_version"], 2);
        assert_eq!(header["module_id"], "sample");
        assert_eq!(header["content_root"], "content");
        assert_eq!(header["opening_date"], "10.1.1");
        assert_eq!(header["debug_tainted"], true);
        assert_eq!(header["game"], 42);
        assert!(std::str::from_utf8(&bytes).unwrap().lines().count() > 1);

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("game.json");
        write_encoded_atomic(&path, &bytes).unwrap();
        assert_eq!(read_bytes(&path).unwrap(), bytes);

        envelope.debug_tainted = false;
        let clean = encode_json_pretty(&envelope).unwrap();
        assert!(
            !clean
                .windows(b"debug_tainted".len())
                .any(|key| key == b"debug_tainted")
        );
        write_encoded_atomic(&path, &clean).unwrap();
        let restored: SaveEnvelope<u32> =
            decode_envelope_with_migration(&read_bytes(&path).unwrap(), 2, 1, |_, _| {
                panic!("current saves need no migration")
            })
            .unwrap();
        assert_eq!(restored.game, 42);
        assert!(!restored.debug_tainted);
        assert_eq!(encode_json_pretty(&restored).unwrap(), clean);
    }

    #[test]
    fn migrates_supported_versions() {
        let bytes = br#"{"schema_version":1,"module_id":"sample","content_root":"content","opening_date":"1.1.1","game":"42"}"#;
        let restored: SaveEnvelope<u32> =
            decode_envelope_with_migration(bytes, 2, 1, |version, mut value| {
                assert_eq!(version, 1);
                value["schema_version"] = 2.into();
                value["game"] = 42.into();
                value
            })
            .unwrap();
        assert_eq!(restored.schema_version, 2);
        assert_eq!(restored.game, 42);
        assert!(matches!(
            decode_envelope_with_migration::<u32>(bytes, 2, 2, |_, _| panic!("unsupported schema")),
            Err(SaveCodecError::UnsupportedSchemaVersion {
                found: 1,
                expected: 2
            })
        ));
    }
}
