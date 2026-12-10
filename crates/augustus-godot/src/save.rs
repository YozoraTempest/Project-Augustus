// SPDX-License-Identifier: GPL-3.0-only

use std::{fs, io::Write, path::Path};

use augustus_core::{
    GameDate, MIN_SUPPORTED_SAVE_SCHEMA_VERSION, SAVE_SCHEMA_VERSION, SaveCodec, SaveCodecError,
    SaveEnvelope, SavedGame,
};
use godot::{classes::file_access::CompressionMode, prelude::*};
use serde::{Deserialize, Serialize, de::IgnoredAny};

const MAX_EXPANDED_SAVE: usize = 256 * 1024 * 1024;

fn read_json(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = fs::read(path).map_err(|source| {
        crate::error_text::save(&SaveCodecError::Io {
            operation: "read",
            source,
        })
    })?;
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(bytes);
    }
    let decoded = PackedByteArray::from(bytes.as_slice())
        .decompress_dynamic(Some(MAX_EXPANDED_SAVE), CompressionMode::GZIP)
        .map_err(|()| "无法解压存档".to_owned())?;
    Ok(decoded.to_vec())
}

#[derive(Deserialize)]
struct SaveListing {
    schema_version: u32,
    module_id: String,
    content_root: String,
    opening_date: GameDate,
    game: ListingGame,
}

#[derive(Deserialize)]
struct ListingGame {
    player_country: String,
    clock: ListingClock,
    #[serde(rename = "countries")]
    _countries: IgnoredAny,
    #[serde(rename = "provinces")]
    _provinces: IgnoredAny,
    #[serde(rename = "military")]
    _military: IgnoredAny,
}

#[derive(Deserialize)]
struct ListingClock {
    date: GameDate,
}

#[derive(Default, Deserialize, Serialize)]
struct OpeningSelection {
    #[serde(default)]
    manual_opening_date: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    opening_bookmark: String,
}

pub(crate) struct SaveFile {
    pub game_directory: String,
    pub opening_date: GameDate,
    pub game: SavedGame,
    pub debug_tainted: bool,
    pub manual_opening_date: bool,
    pub opening_bookmark: String,
}

impl SaveFile {
    pub fn new(
        game_directory: String,
        opening_date: GameDate,
        game: SavedGame,
        debug_tainted: bool,
        manual_opening_date: bool,
        opening_bookmark: String,
    ) -> Self {
        Self {
            game_directory,
            opening_date,
            game,
            debug_tainted,
            manual_opening_date,
            opening_bookmark,
        }
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = read_json(path)?;
        let envelope =
            SaveCodec::decode_json(&bytes).map_err(|error| crate::error_text::save(&error))?;
        if envelope.module_id != "eu4" {
            return Err("存档来自其他游戏模块".to_owned());
        }
        let selection: OpeningSelection = serde_json::from_slice(&bytes)
            .map_err(|error| crate::error_text::save(&SaveCodecError::Decode(error)))?;
        Ok(Self {
            game_directory: envelope.content_root,
            opening_date: envelope.opening_date,
            game: envelope.game,
            debug_tainted: envelope.debug_tainted,
            manual_opening_date: selection.manual_opening_date,
            opening_bookmark: selection.opening_bookmark,
        })
    }

    /// Write a JSON or gzip save at `path`, keeping the previous file until the replacement is ready.
    pub fn write(&self, path: &Path, compress: bool) -> Result<(), String> {
        let envelope = SaveEnvelope {
            debug_tainted: self.debug_tainted,
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".to_owned(),
            content_root: self.game_directory.clone(),
            opening_date: self.opening_date,
            game: self.game.clone(),
        };
        #[derive(Serialize)]
        struct SelectedOpeningSave {
            #[serde(flatten)]
            envelope: SaveEnvelope,
            #[serde(flatten)]
            selection: OpeningSelection,
        }
        let bytes = serde_json::to_vec_pretty(&SelectedOpeningSave {
            envelope,
            selection: OpeningSelection {
                manual_opening_date: self.manual_opening_date,
                opening_bookmark: self.opening_bookmark.clone(),
            },
        })
        .map_err(|error| crate::error_text::save(&SaveCodecError::Encode(error)))?;
        if !compress {
            return SaveCodec::write_encoded_atomic(path, &bytes)
                .map_err(|error| crate::error_text::save(&error));
        }
        if bytes.len() > MAX_EXPANDED_SAVE {
            return Err("存档超出压缩大小限制".to_owned());
        }
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder
            .write_all(&bytes)
            .map_err(|error| error.to_string())?;
        let encoded = encoder.finish().map_err(|error| error.to_string())?;
        SaveCodec::write_encoded_atomic(path, &encoded)
            .map_err(|error| crate::error_text::save(&error))
    }

    /// Read the list row from `path` without constructing the saved world or changing the session.
    pub fn inspect(path: &Path) -> VarDictionary {
        let mut result = VarDictionary::new();
        let listing = read_json(path).and_then(|bytes| {
            serde_json::from_slice::<SaveListing>(&bytes)
                .map_err(|error| crate::error_text::save(&SaveCodecError::Decode(error)))
        });
        match listing {
            Ok(entry) => {
                result.set("country", entry.game.player_country.as_str());
                result.set("date", entry.game.clock.date.to_string().as_str());
                result.set("directory", entry.content_root.as_str());
                let error = if !(MIN_SUPPORTED_SAVE_SCHEMA_VERSION..=SAVE_SCHEMA_VERSION)
                    .contains(&entry.schema_version)
                {
                    result.set("error_key", "SAVEITEM_UNSAFE_EXPLANTION");
                    "存档版本不受支持"
                } else if entry.module_id != "eu4" {
                    "存档来自其他游戏模块"
                } else if !Path::new(&entry.content_root)
                    .join("map/default.map")
                    .is_file()
                {
                    "找不到存档所需的游戏目录"
                } else if entry.game.clock.date < entry.opening_date {
                    "存档日期早于开局日期"
                } else {
                    ""
                };
                result.set("error", error);
            }
            Err(error) => {
                result.set("error", error.as_str());
            }
        }
        result
    }
}
