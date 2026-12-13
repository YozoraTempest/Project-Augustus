// SPDX-License-Identifier: GPL-3.0-only

//! EU4 installation validation shared by Rust frontends.

use crate::encoding::Eu4Tape;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use jomini::{TextTape, text::Operator};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallValidation {
    pub root: PathBuf,
    pub valid: bool,
    pub missing: Vec<PathBuf>,
    pub errors: Vec<String>,
}

impl InstallValidation {
    pub fn is_valid(&self) -> bool {
        self.valid
    }
}

const DEFINES_KEYS: &[&str] = &[
    "INFANTRY_COST",
    "SUPPLYLIMIT_BASE_MULTIPLIER",
    "STARTING_ARMY_SIZE",
    "STARTING_ARMY_SIZE_AT_WAR",
    "BASE_COMBAT_WIDTH",
];

const REQUIRED_MAP_KEYS: &[&str] = &[
    "width",
    "height",
    "max_provinces",
    "definitions",
    "provinces",
    "terrain",
    "rivers",
    "terrain_definition",
    "tree_definition",
];

const OPTIONAL_MAP_KEYS: &[&str] = &["adjacencies", "climate"];

const TEXT_DIRECTORIES: &[&str] = &[
    "common/country_tags",
    "common/static_modifiers",
    "common/tradegoods",
    "common/units",
    "history/provinces",
];

pub fn validate_eu4_install(root: &Path) -> InstallValidation {
    let mut result = InstallValidation {
        root: root.to_path_buf(),
        valid: false,
        missing: Vec::new(),
        errors: Vec::new(),
    };
    if !root.is_dir() {
        result.missing.push(root.to_path_buf());
        return result;
    }
    let map_path = root.join("map/default.map");
    let map_fields = match fs::read(&map_path) {
        Ok(bytes) => match parse_map_fields(&map_path, &bytes) {
            Ok(fields) => fields,
            Err(error) => {
                result.errors.push(error);
                BTreeMap::new()
            }
        },
        Err(_) => {
            result.missing.push(map_path.clone());
            BTreeMap::new()
        }
    };
    for key in REQUIRED_MAP_KEYS {
        let Some(value) = map_fields.get(*key) else {
            result
                .missing
                .push(PathBuf::from(format!("map/default.map::{key}")));
            continue;
        };
        if matches!(*key, "width" | "height") && !positive_integer(value, 1) {
            result
                .errors
                .push(format!("map/default.map::{key} must be positive"));
        }
        if *key == "max_provinces" && !positive_integer(value, 2) {
            result
                .errors
                .push("map/default.map::max_provinces must be at least 2".to_owned());
        }
        if !matches!(*key, "width" | "height" | "max_provinces") {
            let relative = safe_map_path(value);
            match relative {
                Some(relative) if !root.join("map").join(relative).is_file() => {
                    result.missing.push(PathBuf::from("map").join(value));
                }
                None => result
                    .errors
                    .push(format!("map/default.map::{key} has an unsafe path")),
                _ => {}
            }
        }
    }
    for key in OPTIONAL_MAP_KEYS {
        if let Some(value) = map_fields.get(*key) {
            match safe_map_path(value) {
                Some(relative) if !root.join("map").join(relative).is_file() => {
                    result.missing.push(PathBuf::from("map").join(value));
                }
                None => result
                    .errors
                    .push(format!("map/default.map::{key} has an unsafe path")),
                _ => {}
            }
        }
    }
    let defines = root.join("common/defines.lua");
    require_file_contains(&mut result, &defines, DEFINES_KEYS);
    require_file_contains(
        &mut result,
        &root.join("common/technologies/mil.txt"),
        &["technology"],
    );
    require_file_contains(
        &mut result,
        &root.join("common/technology.txt"),
        &["groups"],
    );
    for directory in TEXT_DIRECTORIES {
        let path = root.join(directory);
        let has_txt = fs::read_dir(&path)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                entry.file_type().is_ok_and(|kind| kind.is_file())
                    && entry
                        .path()
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
            });
        if !has_txt {
            result.missing.push(PathBuf::from(directory));
        }
    }
    result.valid = result.missing.is_empty() && result.errors.is_empty();
    result
}

fn parse_map_fields(path: &Path, bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let tape =
        TextTape::from_slice(bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut fields = BTreeMap::new();
    for (key, operator, value) in tape.eu4_reader().fields() {
        let key = key.read_str().into_owned();
        if operator.is_some_and(|operator| operator != Operator::Equal) {
            return Err(format!("{}::{key} expected '='", path.display()));
        }
        let scalar = value
            .read_scalar()
            .map_err(|error| format!("{}::{key}: {error}", path.display()))?;
        let value = scalar
            .as_bytes()
            .iter()
            .map(|byte| if *byte == b'\\' { b'/' } else { *byte })
            .collect::<Vec<_>>();
        let value = crate::encoding::decode_eu4_text(&value).into_owned();
        if fields.insert(key.clone(), value).is_some()
            && (REQUIRED_MAP_KEYS.contains(&key.as_str())
                || OPTIONAL_MAP_KEYS.contains(&key.as_str()))
        {
            return Err(format!("{} has duplicate field {key}", path.display()));
        }
    }
    Ok(fields)
}

fn positive_integer(value: &str, minimum: u32) -> bool {
    value.parse::<u32>().is_ok_and(|value| value >= minimum)
}

fn safe_map_path(value: &str) -> Option<&str> {
    let value = value.trim();
    if value.is_empty() || value.starts_with('/') || value.contains("..") || value.contains(':') {
        None
    } else {
        Some(value)
    }
}

fn require_file_contains(result: &mut InstallValidation, path: &Path, keys: &[&str]) {
    match fs::read_to_string(path) {
        Ok(text) if !text.is_empty() && keys.iter().all(|key| text.contains(key)) => {}
        Ok(_) => result
            .errors
            .push(format!("{} is missing required keys", path.display())),
        Err(_) => result.missing.push(path.to_path_buf()),
    }
}
