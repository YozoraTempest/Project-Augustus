// SPDX-License-Identifier: GPL-3.0-only

//! EU4 content virtual filesystem and layered override rules.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    path::{Component, Path, PathBuf},
};

use crate::{Error, assets::install::InstallValidation};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LayerKind {
    Base,
    Dlc,
    Mod,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentLayer {
    pub id: String,
    pub kind: LayerKind,
    pub root: PathBuf,
    pub replace_paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentFile {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub virtual_path: PathBuf,
    pub source_path: PathBuf,
    pub layer_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentSource {
    pub virtual_path: PathBuf,
    pub source_path: PathBuf,
    pub layer_id: String,
    pub layer_root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentStack {
    mounts: Vec<ContentLayer>,
}

impl ContentStack {
    pub fn single_base(root: impl Into<PathBuf>) -> Self {
        Self::from_layers(vec![ContentLayer {
            id: "base".to_owned(),
            kind: LayerKind::Base,
            root: root.into(),
            replace_paths: Vec::new(),
        }])
    }

    pub fn from_layers(mut layers: Vec<ContentLayer>) -> Self {
        layers.sort_by_key(|layer| layer.kind);
        for layer in &mut layers {
            layer.replace_paths = layer
                .replace_paths
                .iter()
                .filter_map(|path| validate_virtual_path(path).ok())
                .filter(|path| !path.as_os_str().is_empty())
                .collect();
        }
        Self { mounts: layers }
    }

    pub fn layers(&self) -> &[ContentLayer] {
        &self.mounts
    }

    pub fn read(&self, relative: impl AsRef<Path>) -> Result<ContentFile, Error> {
        let relative = relative.as_ref().to_path_buf();
        let (source, bytes) = self.lookup(&[relative], |path| {
            check_file(path)?;
            std::fs::read(path)
        })?;
        Ok(ContentFile {
            path: source.source_path.clone(),
            bytes,
            virtual_path: source.virtual_path,
            source_path: source.source_path,
            layer_id: source.layer_id,
        })
    }

    pub fn resolve(&self, relative: impl AsRef<Path>) -> Result<ContentSource, Error> {
        self.resolve_first(&[relative.as_ref().to_path_buf()])
    }

    /// Try equivalent names within each layer before descending to a lower layer.
    pub fn resolve_first(&self, paths: &[PathBuf]) -> Result<ContentSource, Error> {
        self.lookup(paths, |path| {
            check_file(path)?;
            std::fs::File::open(path).map(drop)
        })
        .map(|(source, ())| source)
    }

    fn lookup<T>(
        &self,
        paths: &[PathBuf],
        read: impl Fn(&Path) -> std::io::Result<T>,
    ) -> Result<(ContentSource, T), Error> {
        let mut candidates = paths
            .iter()
            .map(|path| validate_virtual_path(path))
            .collect::<Result<Vec<_>, _>>()?;
        let mut last_error = None;
        for layer in self.mounts.iter().rev() {
            for relative in &candidates {
                let path = layer.root.join(relative);
                match read(&path) {
                    Ok(value) => {
                        return Ok((
                            ContentSource {
                                virtual_path: relative.clone(),
                                source_path: path,
                                layer_id: layer.id.clone(),
                                layer_root: layer.root.clone(),
                            },
                            value,
                        ));
                    }
                    Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                        last_error = Some(Error::Read { path, source });
                    }
                    Err(source) => return Err(Error::Read { path, source }),
                }
            }
            candidates.retain(|relative| {
                !layer
                    .replace_paths
                    .iter()
                    .any(|prefix| content_suffix(relative.as_ref(), prefix).is_some())
            });
            if candidates.is_empty() {
                break;
            }
        }
        Err(last_error.unwrap_or_else(|| {
            Error::invalid(
                paths.first().map_or(Path::new(""), PathBuf::as_path),
                "content lookup has no layers or paths",
            )
        }))
    }

    pub fn list_files(
        &self,
        relative: impl AsRef<Path>,
        extension: &str,
        recursive: bool,
    ) -> Result<Vec<PathBuf>, Error> {
        let relative = validate_virtual_path(relative.as_ref())?;
        let extension = extension.trim_start_matches('.');
        let mut files = BTreeSet::new();
        let mut seen = BTreeMap::new();
        let mut blocked = Vec::new();
        for layer in self.mounts.iter().rev() {
            if blocked
                .iter()
                .any(|prefix: &&PathBuf| content_suffix(relative.as_ref(), prefix).is_some())
            {
                break;
            }
            collect_files(
                &layer.root.join(&relative),
                &relative,
                extension,
                recursive,
                &blocked,
                &mut seen,
                &mut files,
            )?;
            blocked.extend(&layer.replace_paths);
        }
        Ok(files.into_iter().collect())
    }

    pub fn resolve_existing_texture(&self, relative: impl AsRef<Path>) -> Result<PathBuf, Error> {
        Ok(self.resolve(relative)?.source_path)
    }

    pub fn validate_module_root(root: &Path) -> Result<InstallValidation, Error> {
        Ok(crate::assets::install::validate_eu4_install(root))
    }
}

fn component_key(component: &OsStr) -> OsString {
    if cfg!(windows) {
        if let Some(text) = component.to_str() {
            return text.to_lowercase().into();
        }
        let mut component = component.to_os_string();
        component.make_ascii_lowercase();
        return component;
    }
    component.to_os_string()
}

/// Strip a path prefix using content path identity, preserving the suffix spelling.
pub fn content_suffix<'a>(path: &'a Path, prefix: &Path) -> Option<&'a Path> {
    if !cfg!(windows) {
        return path.strip_prefix(prefix).ok();
    }
    let mut parts = path.components();
    for expected in prefix.components() {
        let actual = parts.next()?;
        if actual != expected
            && component_key(actual.as_os_str()) != component_key(expected.as_os_str())
        {
            return None;
        }
    }
    Some(parts.as_path())
}

fn validate_virtual_path(path: &Path) -> Result<PathBuf, Error> {
    let text = path.to_string_lossy();
    if text.starts_with(['/', '\\'])
        || (text.as_bytes().get(1) == Some(&b':') && text.as_bytes()[0].is_ascii_alphabetic())
        || path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::Prefix(_) | Component::RootDir
            )
        })
    {
        return Err(Error::invalid(
            path,
            "expected a safe relative content path",
        ));
    }
    Ok(path
        .components()
        .filter(|component| *component != Component::CurDir)
        .collect())
}

fn check_file(path: &Path) -> std::io::Result<()> {
    if std::fs::metadata(path)?.is_file() {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "content path is not a regular file",
        ))
    }
}

fn collect_files(
    directory: &Path,
    relative: &Path,
    extension: &str,
    recursive: bool,
    blocked: &[&PathBuf],
    seen: &mut BTreeMap<PathBuf, bool>,
    files: &mut BTreeSet<PathBuf>,
) -> Result<(), Error> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(Error::Read {
                path: directory.to_path_buf(),
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| Error::Read {
            path: directory.to_path_buf(),
            source,
        })?;
        let next = relative.join(entry.file_name());
        let key: PathBuf = next
            .components()
            .map(|part| component_key(part.as_os_str()))
            .collect();
        if seen.get(&key) == Some(&false)
            || blocked
                .iter()
                .any(|prefix| content_suffix(&next, prefix).is_some())
        {
            continue;
        }
        let file_type = entry.file_type().map_err(|source| Error::Read {
            path: entry.path(),
            source,
        })?;
        // An upper directory shadows a file of the same name, but can merge
        // descendants from lower directories. An upper file shadows both.
        let first = !seen.contains_key(&key);
        seen.entry(key).or_insert(file_type.is_dir());
        if file_type.is_dir() && recursive {
            collect_files(
                &entry.path(),
                &next,
                extension,
                recursive,
                blocked,
                seen,
                files,
            )?;
        } else if first
            && file_type.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|candidate| candidate.eq_ignore_ascii_case(extension))
        {
            files.insert(next);
        }
    }
    Ok(())
}

pub(crate) struct ContentRoot<'a> {
    stack: &'a ContentStack,
}

impl<'a> ContentRoot<'a> {
    pub fn from_stack(stack: &'a ContentStack) -> Self {
        Self { stack }
    }

    pub fn path(&self) -> &Path {
        self.stack
            .layers()
            .first()
            .map_or(Path::new(""), |layer| layer.root.as_path())
    }

    pub fn read(&self, relative: impl AsRef<Path>) -> Result<ContentFile, Error> {
        self.stack.read(relative)
    }

    pub fn text_files(&self, relative: &str) -> Result<Vec<PathBuf>, Error> {
        self.files(relative, "txt")
    }

    pub fn files(&self, relative: &str, extension: &str) -> Result<Vec<PathBuf>, Error> {
        self.stack.list_files(relative, extension, false)
    }
}
