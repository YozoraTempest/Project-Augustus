// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;

use augustus_core::{GameDate, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame};

pub(crate) struct SaveFile {
    pub game_directory: String,
    pub opening_date: GameDate,
    pub game: SavedGame,
}

impl SaveFile {
    pub fn new(game_directory: String, opening_date: GameDate, game: SavedGame) -> Self {
        Self {
            game_directory,
            opening_date,
            game,
        }
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let envelope =
            SaveCodec::read_file(path).map_err(|error| crate::error_text::save(&error))?;
        Ok(Self {
            game_directory: envelope.content_root,
            opening_date: envelope.opening_date,
            game: envelope.game,
        })
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        let envelope = SaveEnvelope {
            debug_tainted: false,
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".to_owned(),
            content_root: self.game_directory.clone(),
            opening_date: self.opening_date,
            game: self.game.clone(),
        };
        SaveCodec::write_atomic(path, &envelope).map_err(|error| crate::error_text::save(&error))
    }
}
