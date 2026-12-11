// SPDX-License-Identifier: GPL-3.0-only

use std::path::{Path, PathBuf};

use super::VfsError;

/// Normalize a virtual path while preserving its spelling.
pub fn validate_virtual_path(path: &Path) -> Result<String, VfsError> {
    let invalid = || VfsError::invalid(path, "expected a safe relative content path");
    let text = path.to_str().ok_or_else(invalid)?;
    if text.starts_with(['/', '\\']) {
        return Err(invalid());
    }
    let mut parts = Vec::new();
    for part in text.split(['/', '\\']) {
        match part {
            "" | "." => {}
            _ if part.trim_end_matches(' ') == ".." => return Err(invalid()),
            _ if part.contains([':', '\0']) => return Err(invalid()),
            _ => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

/// Strip a prefix by ASCII case-insensitive component identity, preserving the suffix spelling.
/// Also accepts native absolute paths when mapping files back into a mount.
pub fn content_suffix<'a>(path: &'a Path, prefix: &Path) -> Option<&'a Path> {
    if let (Some(mut rest), Some(prefix)) = (path.to_str(), prefix.to_str())
        && !rest.starts_with(['/', '\\'])
        && !prefix.starts_with(['/', '\\'])
    {
        for expected in prefix
            .split(['/', '\\'])
            .filter(|part| !matches!(*part, "" | "."))
        {
            let actual;
            (actual, rest) = next_component(rest)?;
            if !actual.eq_ignore_ascii_case(expected) {
                return None;
            }
        }
        return Some(Path::new(rest.trim_start_matches(['/', '\\'])));
    }
    let mut parts = path.components();
    for expected in prefix.components() {
        let actual = parts.next()?;
        if !actual
            .as_os_str()
            .eq_ignore_ascii_case(expected.as_os_str())
        {
            return None;
        }
    }
    Some(parts.as_path())
}

fn next_component(mut path: &str) -> Option<(&str, &str)> {
    loop {
        let (part, suffix) = path.split_once(['/', '\\']).unwrap_or((path, ""));
        if !matches!(part, "" | ".") {
            return Some((part, suffix));
        }
        if suffix.is_empty() {
            return None;
        }
        path = suffix;
    }
}

pub(super) fn under(key: &str, prefix: &str) -> bool {
    prefix.is_empty()
        || key == prefix
        || key
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub(super) fn virtual_path(root: &Path, path: &Path) -> Result<String, VfsError> {
    let relative: PathBuf = path
        .strip_prefix(root)
        .expect("path within directory mount")
        .into();
    validate_virtual_path(&relative)
}
