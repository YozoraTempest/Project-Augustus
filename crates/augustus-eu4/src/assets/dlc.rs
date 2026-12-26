// SPDX-License-Identifier: GPL-3.0-only

//! EU4 DLC descriptor parser backed by jomini.

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use jomini::{TextTape, text::Operator};

use crate::{
    Error,
    content::{ContentStack, validate_virtual_path},
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DlcCatalog {
    pub entries: Vec<DlcEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DlcEntry {
    pub id: String,
    pub name: String,
    pub archive: Option<String>,
    pub category: Option<String>,
    pub playset_id: Option<String>,
}

pub fn parse_dlc(bytes: &[u8]) -> Result<DlcEntry, Error> {
    parse_dlc_bytes(Path::new("<memory>.dlc"), bytes)
}

pub fn parse_dlc_bytes(path: &Path, bytes: &[u8]) -> Result<DlcEntry, Error> {
    let tape = TextTape::from_slice(bytes)
        .map_err(|error| Error::invalid(path, format!("invalid Clausewitz text: {error}")))?;
    let fields = tape.eu4_reader().fields().collect::<Vec<_>>();
    if fields.is_empty() {
        return Err(Error::invalid(path, "empty DLC descriptor"));
    }
    let mut id = String::new();
    let mut name = None;
    let mut archive = None;
    let mut category = None;
    let mut playset_id = None;
    for (key, operator, value) in fields {
        let key_name = key.read_str().into_owned();
        require_equal(path, operator, &key_name)?;
        if id.is_empty()
            && !matches!(
                key_name.as_str(),
                "name" | "archive" | "category" | "pops_id"
            )
        {
            id = key_name.clone();
        }
        match key_name.as_str() {
            "name" => name = Some(read_text(path, &value, "name")?),
            "archive" => {
                // Keep the original case for filesystem lookup. Every consumer,
                // including script feature matching, sees the same virtual path.
                let raw = read_text(path, &value, "archive")?;
                archive = Some(validate_virtual_path(Path::new(raw.trim()))?);
            }
            "category" => category = Some(read_text(path, &value, "category")?),
            "pops_id" => playset_id = Some(read_text(path, &value, "pops_id")?),
            _ => {}
        }
    }
    let name = name.ok_or_else(|| Error::invalid(path, "DLC has no name"))?;
    if id.is_empty() {
        id = name.clone();
    }
    Ok(DlcEntry {
        id,
        name,
        archive,
        category,
        playset_id,
    })
}

pub fn load_dlcs(content: &ContentStack) -> Result<DlcCatalog, Error> {
    load_directory(content, "dlc")
}

/// 内置扩展随原版安装提供，无需额外的启动器授权。
pub fn load_builtin_dlcs(content: &ContentStack) -> Result<DlcCatalog, Error> {
    load_directory(content, "builtin_dlc")
}

fn load_directory(content: &ContentStack, directory: &str) -> Result<DlcCatalog, Error> {
    let mut catalog = DlcCatalog::default();
    for relative in content.list_files(directory, "dlc", true)? {
        let file = content.read(&relative)?;
        catalog
            .entries
            .push(parse_dlc_bytes(&file.path, &file.bytes)?);
    }
    Ok(catalog)
}

pub(super) fn read_text(
    path: &Path,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
    field: &str,
) -> Result<String, Error> {
    if let Ok(text) = value.read_string() {
        return Ok(text);
    }
    value
        .read_scalar()
        .map(|text| crate::encoding::decode_eu4_text(text.as_bytes()).into_owned())
        .map_err(|error| Error::invalid(path, format!("invalid {field}: {error}")))
}

pub(super) fn require_equal(
    path: &Path,
    operator: Option<Operator>,
    field: &str,
) -> Result<(), Error> {
    if operator.is_some_and(|operator| operator != Operator::Equal) {
        return Err(Error::invalid(path, format!("{field}: expected '='")));
    }
    Ok(())
}

#[derive(Default)]
pub struct DlcSelection {
    pub enabled_mods: Vec<String>,
    enabled: Option<BTreeSet<String>>,
    disabled: BTreeSet<String>,
}

impl DlcSelection {
    pub fn parse(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let config: Value = serde_json::from_slice(bytes)?;
        let list = |key: &str| {
            config
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(key_for)
        };
        Ok(Self {
            enabled: config
                .get("enabled_dlcs")
                .and_then(Value::as_array)
                .map(|_| list("enabled_dlcs").collect()),
            disabled: list("disabled_dlcs").collect(),
            enabled_mods: list("enabled_mods").collect(),
        })
    }

    pub fn needs_playset(&self) -> bool {
        self.enabled.is_none()
    }

    pub fn apply_playset(&mut self, switches: Vec<(String, bool)>) {
        if !switches.is_empty() && self.needs_playset() {
            let mut enabled = BTreeSet::new();
            for (id, active) in switches {
                if active {
                    enabled.insert(key_for(&id));
                } else {
                    self.disabled.insert(key_for(&id));
                }
            }
            self.enabled = Some(enabled);
        }
    }

    fn allows(&self, dlc: &DlcEntry, archive: &str, descriptor: &str, builtin: bool) -> bool {
        let archive = key_for(archive);
        let descriptor = key_for(descriptor);
        let name = key_for(&dlc.name);
        let playset = key_for(dlc.playset_id.as_deref().unwrap_or_default());
        let folder = archive.rsplit('/').nth(1).unwrap_or_default();
        let legacy = format!("eu4_{folder}");
        let keys = [
            name.as_str(),
            &archive,
            &descriptor,
            &playset,
            folder,
            &legacy,
        ];
        let matches =
            |ids: &BTreeSet<String>| keys.iter().any(|key| !key.is_empty() && ids.contains(*key));
        // Built-in packs normally have no entry in the launcher's enable list.
        !matches(&self.disabled) && (builtin || self.enabled.as_ref().is_none_or(matches))
    }
}

pub(super) fn key_for(name: &str) -> String {
    name.trim().replace('\\', "/").to_ascii_lowercase()
}

pub struct DlcArchive {
    pub layer_id: String,
    pub archive_path: PathBuf,
}

/// Keep descriptor order within each directory, skipping individual broken packs.
pub fn selected_archives(
    content: &ContentStack,
    selection: &DlcSelection,
    mut warn: impl FnMut(Error),
) -> Result<Vec<DlcArchive>, Error> {
    let mut archives = Vec::new();
    let mut seen = BTreeSet::new();
    for (directory, builtin) in [("builtin_dlc", true), ("dlc", false)] {
        for path in content.list_files(directory, "dlc", true)? {
            let dlc = match content
                .read(&path)
                .and_then(|file| parse_dlc_bytes(&file.path, &file.bytes))
            {
                Ok(dlc) => dlc,
                Err(error) => {
                    warn(error);
                    continue;
                }
            };
            let Some(archive) = &dlc.archive else {
                continue;
            };
            let layer_id = key_for(archive);
            if !layer_id.ends_with(".zip")
                || !selection.allows(&dlc, archive, &path.to_string_lossy(), builtin)
                || !seen.insert(layer_id.clone())
            {
                continue;
            }
            match content.resolve(archive) {
                Ok(source) => archives.push(DlcArchive {
                    layer_id,
                    archive_path: source.source_path,
                }),
                Err(error) => warn(error),
            }
        }
    }
    Ok(archives)
}

#[path = "rules.rs"]
mod rules;
pub use rules::*;
