// SPDX-License-Identifier: GPL-3.0-only

//! Explicit import only. Never implicitly enable launcher mods at startup.

use super::{
    dlc::{DlcSelection, key_for},
    mods::{ModCatalog, ModDescriptor, ModSource},
};
use crate::Error;
use rusqlite::{Connection, OpenFlags};
use std::{fs, path::Path};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PlaysetModRef {
    pub game_registry_id: Option<String>,
    pub steam_id: Option<String>,
    pub dir_path: Option<String>,
    pub archive_path: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum PlaysetSource {
    Sqlite,
    DlcLoad,
    #[default]
    None,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImportedPlayset {
    pub source: PlaysetSource,
    pub error: String,
    pub enabled_mods: Vec<String>,
    pub missing_ids: Vec<String>,
}

fn query<T>(
    path: &Path,
    read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Result<T, Error> {
    // Escape URI delimiters before appending immutable, including for relative filenames.
    let absolute = std::path::absolute(path).map_err(|source| Error::Read {
        path: path.into(),
        source,
    })?;
    let name = absolute
        .to_str()
        .ok_or_else(|| Error::invalid(path, "invalid SQLite filename"))?;
    #[cfg(windows)]
    let name = name
        .strip_prefix(r"\\?\")
        .unwrap_or(name)
        .replace('\\', "/");
    let name = name
        .replace('%', "%25")
        .replace('?', "%3F")
        .replace('#', "%23");
    let uri = format!("file:{name}?mode=ro&immutable=1");
    Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .and_then(|db| read(&db))
    .map_err(|e| Error::invalid(path, e.to_string()))
}

pub fn read_active_playset_dlcs(sqlite_path: &Path) -> Result<Vec<(String, bool)>, Error> {
    query(sqlite_path, |db| {
        let mut stmt = db.prepare(
            "SELECT d.dlcId, d.enabled FROM playsets_dlcs d
            JOIN playsets p ON p.id = d.playsetId
            WHERE p.isActive = 1 AND p.isRemoved = 0 AND d.enabled IN (0,1) AND d.dlcId IS NOT NULL",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    })
}

pub fn read_active_playset_mods(sqlite_path: &Path) -> Result<Vec<PlaysetModRef>, Error> {
    query(sqlite_path, |db| {
        // No active playset allows JSON fallback. An intentionally empty playset does not.
        db.query_row(
            "SELECT 1 FROM playsets WHERE isActive = 1 AND isRemoved = 0",
            [],
            |_| Ok(()),
        )?;
        let mut stmt = db.prepare(
            "SELECT m.gameRegistryId, CAST(m.steamId AS TEXT), m.dirPath, m.archivePath, m.displayName
            FROM playsets_mods pm
            JOIN playsets p ON p.id = pm.playsetId
            JOIN mods m ON m.id = pm.modId
            WHERE p.isActive = 1 AND p.isRemoved = 0 AND pm.enabled = 1
            ORDER BY pm.position ASC",
        )?;
        stmt.query_map([], |r| {
            let field = |i: usize| {
                r.get::<_, Option<String>>(i)
                    .map(|value| value.filter(|s| !s.trim().is_empty()))
            };
            Ok(PlaysetModRef {
                game_registry_id: field(0)?,
                steam_id: field(1)?,
                dir_path: field(2)?,
                archive_path: field(3)?,
                display_name: field(4)?,
            })
        })?
        .collect()
    })
}

fn path_key(path: &Path) -> String {
    key_for(
        &path
            .canonicalize()
            .unwrap_or_else(|_| path.into())
            .to_string_lossy(),
    )
    .trim_end_matches('/')
    .to_owned()
}

impl PlaysetModRef {
    fn find<'a>(
        &self,
        catalog: &'a ModCatalog,
        profile: &Path,
        game: &Path,
    ) -> Option<&'a ModDescriptor> {
        let entries = &catalog.entries;
        if let Some(id) = &self.game_registry_id {
            let key = key_for(id);
            if let Some(m) = entries.iter().find(|m| m.id == key) {
                return Some(m);
            }
        }
        if let Some(id) = &self.steam_id
            && let Some(m) = entries
                .iter()
                .find(|m| m.remote_file_id.as_ref() == Some(id))
        {
            return Some(m);
        }
        for raw in [self.dir_path.as_ref(), self.archive_path.as_ref()]
            .into_iter()
            .flatten()
        {
            let path = raw.replace('\\', "/");
            let keys = [profile, game].map(|root| path_key(&root.join(&path)));
            if let Some(m) = entries.iter().find(|m| match &m.source {
                Some(ModSource::Directory(p) | ModSource::Archive(p)) => {
                    keys.contains(&path_key(p))
                }
                None => false,
            }) {
                return Some(m);
            }
        }
        let name = self.display_name.as_ref()?.trim();
        entries
            .iter()
            .find(|m| m.name.trim().eq_ignore_ascii_case(name))
    }
}

pub fn import_paradox_playset(
    game_dir: &Path,
    profile_dir: Option<&Path>,
    catalog: &ModCatalog,
) -> ImportedPlayset {
    let profile = profile_dir.unwrap_or(game_dir);
    let mut result = ImportedPlayset::default();
    let sqlite = profile.join("launcher-v2.sqlite");
    let refs = match read_active_playset_mods(&sqlite) {
        Ok(refs) => {
            result.source = PlaysetSource::Sqlite;
            refs
        }
        Err(sql_error) => {
            let path = profile.join("dlc_load.json");
            let selection = fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| DlcSelection::parse(&bytes).map_err(|e| e.to_string()));
            match selection {
                Ok(selection) => {
                    result.source = PlaysetSource::DlcLoad;
                    selection
                        .enabled_mods
                        .into_iter()
                        .map(|id| PlaysetModRef {
                            game_registry_id: Some(id),
                            ..Default::default()
                        })
                        .collect()
                }
                Err(error) => {
                    result.error = format!("{}: {error}", path.display());
                    if sqlite.exists() {
                        result.error = format!("{sql_error}. {}", result.error);
                    }
                    return result;
                }
            }
        }
    };
    for item in refs {
        if let Some(m) = item.find(catalog, profile, game_dir) {
            if !result.enabled_mods.contains(&m.id) {
                result.enabled_mods.push(m.id.clone());
            }
        } else if let Some(id) = item
            .game_registry_id
            .or(item.steam_id)
            .or(item.dir_path)
            .or(item.archive_path)
            .or(item.display_name)
        {
            result.missing_ids.push(id);
        }
    }
    result
}
