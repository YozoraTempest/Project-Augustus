// SPDX-License-Identifier: GPL-3.0-only

//! 只读取得原版启动器配置和活动播放集。

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use augustus_eu4::{
    Error,
    assets::dlc::{DlcArchive, DlcSelection, selected_archives},
    assets::playset::read_active_playset_dlcs,
    content::ContentStack,
};
use serde_json::Value;

fn profile_path(content: &ContentStack, documents: &Path) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("AUGUSTUS_EU4_PROFILE") {
        return Some(PathBuf::from(path));
    }
    let settings = content.read("launcher-settings.json").ok()?;
    let settings: Value = serde_json::from_slice(&settings.bytes).ok()?;
    let location = settings.get("gameDataPath")?.as_str()?;
    let location = location.replace("%USER_DOCUMENTS%", documents.to_str()?);
    let path = PathBuf::from(location);
    path.is_absolute().then_some(path)
}

fn read_selection(content: &ContentStack, documents: &Path) -> Result<DlcSelection, Error> {
    let parse = |path: PathBuf, bytes: &[u8]| {
        DlcSelection::parse(bytes).map_err(|error| Error::InvalidData {
            path,
            message: error.to_string(),
        })
    };
    match content.read("dlc_load.json") {
        Ok(file) => return parse(file.path, &file.bytes),
        Err(Error::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let Some(profile) = profile_path(content, documents) else {
        return Ok(DlcSelection::default());
    };
    let path = profile.join("dlc_load.json");
    let mut selection = match fs::read(&path) {
        Ok(bytes) => parse(path, &bytes)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => DlcSelection::default(),
        Err(source) => return Err(Error::Read { path, source }),
    };
    let playsets = profile.join("launcher-v2.sqlite");
    if selection.needs_playset() && playsets.is_file() {
        match read_active_playset_dlcs(&playsets) {
            Ok(switches) => selection.apply_playset(switches),
            Err(error) => godot::prelude::godot_warn!("{error}"),
        }
    }
    Ok(selection)
}

pub(crate) fn active_archives(content: &ContentStack) -> Result<Vec<DlcArchive>, Error> {
    use godot::{
        classes::{Os, os::SystemDir},
        prelude::*,
    };
    let documents = Os::singleton().get_system_dir(SystemDir::DOCUMENTS);
    let selection = read_selection(content, Path::new(&documents.to_string()))?;
    selected_archives(content, &selection, |error| {
        godot_warn!("Skipping DLC: {error}")
    })
}
