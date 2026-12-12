// SPDX-License-Identifier: GPL-3.0-only

//! 只读取得原版启动器配置和活动播放集。

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use augustus_eu4::{
    Error,
    assets::dlc::{DlcArchive, DlcSelection, selected_archives},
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
        match active_playset(&playsets) {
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

#[cfg(not(windows))]
fn active_playset(_path: &Path) -> Result<Vec<(String, bool)>, Error> {
    Ok(Vec::new())
}

#[cfg(windows)]
fn active_playset(path: &Path) -> Result<Vec<(String, bool)>, Error> {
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
            if count == 2 && !(*values).is_null() && !(*values.add(1)).is_null() {
                let ids = &mut *context.cast::<Vec<(String, bool)>>();
                ids.push((
                    CStr::from_ptr(*values).to_string_lossy().into_owned(),
                    CStr::from_ptr(*values.add(1)).to_bytes() == b"1",
                ));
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
    let mut ids = Vec::new();
    let sql = c"SELECT d.dlcId, d.enabled FROM playsets_dlcs d JOIN playsets p ON p.id = d.playsetId
                WHERE p.isActive = 1 AND p.isRemoved = 0 AND d.enabled IN (0, 1) AND d.dlcId IS NOT NULL";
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
