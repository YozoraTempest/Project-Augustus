// SPDX-License-Identifier: GPL-3.0-only

//! 只读取得原版启动器所选的可选扩展；内置资源由安装本身提供。

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use augustus_eu4::{
    Error,
    assets::dlc::{DlcEntry, load_builtin_dlcs, load_dlcs},
    content::ContentStack,
};
use serde_json::Value;

#[derive(Default)]
struct Selection {
    enabled: BTreeSet<String>,
    disabled: BTreeSet<String>,
}

impl Selection {
    fn parse(bytes: &[u8]) -> Result<(Self, bool), serde_json::Error> {
        let config: Value = serde_json::from_slice(bytes)?;
        let list = |key: &str| {
            config
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(key_for)
                .collect()
        };
        Ok((
            Self {
                enabled: list("enabled_dlcs"),
                disabled: list("disabled_dlcs"),
            },
            config.get("enabled_dlcs").is_some_and(Value::is_array),
        ))
    }

    fn allows(&self, dlc: &DlcEntry, archive: &str, builtin: bool) -> bool {
        let archive = key_for(archive);
        let descriptor = format!("{}.dlc", archive.trim_end_matches(".zip"));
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
        !keys.iter().any(|key| self.disabled.contains(*key))
            && (builtin || keys.iter().any(|key| self.enabled.contains(*key)))
    }
}

fn key_for(name: &str) -> String {
    name.trim().replace('\\', "/").to_ascii_lowercase()
}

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

fn read_selection(content: &ContentStack, documents: &Path) -> Result<Selection, Error> {
    let parse = |path: PathBuf, bytes: &[u8]| {
        Selection::parse(bytes).map_err(|error| Error::InvalidData {
            path,
            message: error.to_string(),
        })
    };
    match content.read("dlc_load.json") {
        Ok(file) => return parse(file.path, &file.bytes).map(|(selection, _)| selection),
        Err(Error::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let Some(profile) = profile_path(content, documents) else {
        return Ok(Selection::default());
    };
    let path = profile.join("dlc_load.json");
    let (mut selection, explicit) = match fs::read(&path) {
        Ok(bytes) => parse(path, &bytes)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => (Selection::default(), false),
        Err(source) => return Err(Error::Read { path, source }),
    };
    let playsets = profile.join("launcher-v2.sqlite");
    if !explicit && playsets.is_file() {
        selection.enabled = active_playset(&playsets)?;
    }
    Ok(selection)
}

/// 返回启用归档的相对路径；未启用的外部档案不进入资源索引。
pub(crate) fn active_archives(
    content: &ContentStack,
    documents: &Path,
) -> Result<Vec<String>, Error> {
    let selection = read_selection(content, documents)?;
    let mut archives = Vec::new();
    for (builtin, catalog) in [
        (true, load_builtin_dlcs(content)?),
        (false, load_dlcs(content)?),
    ] {
        for dlc in catalog.entries {
            if let Some(archive) = &dlc.archive
                && selection.allows(&dlc, archive, builtin)
            {
                archives.push(archive.clone());
            }
        }
    }
    Ok(archives)
}

#[cfg(not(windows))]
fn active_playset(_path: &Path) -> Result<BTreeSet<String>, Error> {
    // 非 Windows 仍可用原版目录资源和显式 enabled_dlcs，不依赖外部 sqlite 命令。
    Ok(BTreeSet::new())
}

#[cfg(windows)]
fn active_playset(path: &Path) -> Result<BTreeSet<String>, Error> {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};

    type Row =
        unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int;

    #[link(name = "winsqlite3")]
    unsafe extern "C" {
        fn sqlite3_open_v2(
            name: *const c_char,
            db: *mut *mut c_void,
            flags: c_int,
            vfs: *const c_char,
        ) -> c_int;
        fn sqlite3_exec(
            db: *mut c_void,
            sql: *const c_char,
            callback: Option<Row>,
            context: *mut c_void,
            message: *mut *mut c_char,
        ) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
    }

    unsafe extern "C" fn collect(
        context: *mut c_void,
        count: c_int,
        values: *mut *mut c_char,
        _: *mut *mut c_char,
    ) -> c_int {
        // SQLite 同步调用，第一列是非空 dlcId；context 指向查询期间活着的集合。
        unsafe {
            if count == 1 && !(*values).is_null() {
                let ids = &mut *context.cast::<BTreeSet<String>>();
                ids.insert(key_for(&CStr::from_ptr(*values).to_string_lossy()));
            }
        }
        0
    }

    let mut uri = String::from("file:///");
    for byte in path.to_string_lossy().replace('\\', "/").bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~/:".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(&mut uri, "%{byte:02X}").unwrap();
        }
    }
    // 只读取启动器已写入主文件的活动 playset；不创建 journal、WAL 或 SHM。
    uri.push_str("?mode=ro&immutable=1");
    let uri = CString::new(uri).unwrap();
    let mut db = std::ptr::null_mut();
    let mut ids = BTreeSet::new();
    let sql = c"SELECT d.dlcId FROM playsets_dlcs d JOIN playsets p ON p.id = d.playsetId
                WHERE p.isActive = 1 AND p.isRemoved = 0 AND d.enabled = 1 AND d.dlcId IS NOT NULL";
    // URI 和结果集合在 SQLite 调用结束前有效。所有路径都以只读模式打开。
    let code = unsafe {
        const READ_ONLY_URI: c_int = 0x01 | 0x40;
        let open = sqlite3_open_v2(uri.as_ptr(), &mut db, READ_ONLY_URI, std::ptr::null());
        let code = if open == 0 {
            sqlite3_exec(
                db,
                sql.as_ptr(),
                Some(collect),
                (&raw mut ids).cast(),
                std::ptr::null_mut(),
            )
        } else {
            open
        };
        if !db.is_null() {
            sqlite3_close(db);
        }
        code
    };
    if code != 0 {
        return Err(Error::InvalidData {
            path: path.to_path_buf(),
            message: format!("无法读取活动扩展配置（SQLite {code}）"),
        });
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use augustus_eu4::assets::parse_dlc;

    use super::*;

    #[test]
    fn optional_archives_must_be_enabled_and_disabled_ids_win() {
        let dlc = parse_dlc(
            br#"name="Test Pack" archive="dlc/dlc123_test/dlc123.zip" pops_id="eu4_dlc123_test""#,
        )
        .unwrap();
        let archive = dlc.archive.as_deref().unwrap();
        assert!(!Selection::default().allows(&dlc, archive, false));
        assert!(Selection::default().allows(&dlc, archive, true));
        let (selected, _) = Selection::parse(br#"{"enabled_dlcs":["eu4_dlc123_test"]}"#).unwrap();
        assert!(selected.allows(&dlc, archive, false));
        let (disabled, _) = Selection::parse(
            br#"{"enabled_dlcs":["eu4_dlc123_test"],"disabled_dlcs":["dlc/dlc123_test/dlc123.dlc"]}"#,
        )
        .unwrap();
        assert!(!disabled.allows(&dlc, archive, false));
        assert!(!disabled.allows(&dlc, archive, true));
    }
}
