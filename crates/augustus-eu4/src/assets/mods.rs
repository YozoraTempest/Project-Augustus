// SPDX-License-Identifier: GPL-3.0-only

//! EU4 mod discovery, descriptor merging and dependency order.

use super::dlc::{key_for, require_equal};
use crate::{
    Error,
    content::{ContentLayer, LayerKind, MountSource, ZipLayer, validate_virtual_path},
};
use jomini::{TextTape, Windows1252Encoding};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSource {
    Directory(PathBuf),
    Archive(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModOrigin {
    Profile,
    GameDir,
    Explicit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModDescriptor {
    pub id: String,
    pub descriptor_path: PathBuf,
    pub origin: ModOrigin,
    pub name: String,
    pub path: Option<String>,
    pub archive: Option<String>,
    pub replace_paths: Vec<PathBuf>,
    pub dependencies: Vec<String>,
    pub supported_version: Option<String>,
    pub remote_file_id: Option<String>,
    pub version: Option<String>,
    /// Missing installs remain visible in the launcher.
    pub source: Option<ModSource>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMod {
    pub id: String,
    pub source: ModSource,
    pub replace_paths: Vec<PathBuf>,
}

#[derive(Debug, Default)]
pub struct ModCatalog {
    pub entries: Vec<ModDescriptor>,
    pub warnings: Vec<ModWarning>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModWarning {
    BrokenDescriptor {
        path: PathBuf,
        message: String,
    },
    MissingContent {
        mod_id: String,
        target: PathBuf,
    },
    DualSourcePreferPath {
        mod_id: String,
    },
    MissingDependency {
        mod_id: String,
        dependency_name: String,
    },
    CyclicDependency {
        cycle_mod_ids: Vec<String>,
    },
    InvalidReplacePath {
        mod_id: String,
        raw: String,
    },
    UnknownModId {
        mod_id: String,
    },
}

fn descriptor_text(raw: &[u8]) -> String {
    if std::str::from_utf8(raw).is_ok() {
        jomini::Utf8Encoding::decode(raw).into_owned()
    } else {
        Windows1252Encoding::decode(raw).into_owned()
    }
}

fn parse(
    path: &Path,
    bytes: &[u8],
    descriptor: &mut ModDescriptor,
    inner: bool,
    warnings: &mut Vec<ModWarning>,
) -> Result<(), Error> {
    let tape = TextTape::from_slice(bytes).map_err(|e| Error::invalid(path, e.to_string()))?;
    for (key, op, value) in tape.windows1252_reader().fields() {
        let field = key.read_str();
        require_equal(path, op, &field)?;
        let text = || {
            value
                .read_scalar()
                .map(|s| descriptor_text(s.as_bytes()))
                .map_err(|e| Error::invalid(path, e.to_string()))
        };
        // Jomini removes escape characters when decoding strings. Preserve native separators.
        let file = || {
            let scalar = value
                .read_scalar()
                .map_err(|e| Error::invalid(path, e.to_string()))?;
            let raw = scalar
                .as_bytes()
                .iter()
                .map(|&b| if b == b'\\' { b'/' } else { b })
                .collect::<Vec<_>>();
            Ok::<_, Error>(descriptor_text(&raw))
        };
        match field.as_ref() {
            "name" if !inner => descriptor.name = text()?,
            "path" if !inner => descriptor.path = Some(file()?),
            "archive" if !inner => descriptor.archive = Some(file()?),
            "replace_path" => {
                let raw = file()?;
                match validate_virtual_path(Path::new(&raw)) {
                    Ok(p) if !p.is_empty() => {
                        let p = PathBuf::from(p);
                        if !descriptor.replace_paths.contains(&p) {
                            descriptor.replace_paths.push(p);
                        }
                    }
                    _ => warnings.push(ModWarning::InvalidReplacePath {
                        mod_id: descriptor.id.clone(),
                        raw,
                    }),
                }
            }
            "dependencies" => {
                let array = value
                    .read_array()
                    .map_err(|e| Error::invalid(path, e.to_string()))?;
                for item in array.values() {
                    let name = descriptor_text(
                        item.read_scalar()
                            .map_err(|e| Error::invalid(path, e.to_string()))?
                            .as_bytes(),
                    );
                    if !descriptor
                        .dependencies
                        .iter()
                        .any(|d| d.trim().eq_ignore_ascii_case(name.trim()))
                    {
                        descriptor.dependencies.push(name);
                    }
                }
            }
            "supported_version" if descriptor.supported_version.is_none() => {
                descriptor.supported_version = Some(text()?);
            }
            "remote_file_id" if descriptor.remote_file_id.is_none() => {
                descriptor.remote_file_id = Some(text()?);
            }
            "version" if descriptor.version.is_none() => {
                descriptor.version = Some(text()?);
            }
            _ => {}
        }
    }
    Ok(())
}

fn locate(descriptor: &ModDescriptor, game: &Path, relative: &str) -> PathBuf {
    let path = Path::new(relative);
    if path.has_root() || relative.as_bytes().get(1) == Some(&b':') {
        return path.into();
    }
    let parent = descriptor.descriptor_path.parent().unwrap_or(Path::new(""));
    let roots: &[&Path] = match descriptor.origin {
        ModOrigin::Profile => &[parent.parent().unwrap_or(parent), game, parent],
        ModOrigin::GameDir => &[game, parent],
        ModOrigin::Explicit => &[parent, game],
    };
    roots
        .iter()
        .map(|root| root.join(path))
        .find(|p| p.exists())
        .unwrap_or_else(|| roots[0].join(path))
}

fn read_file(path: &Path) -> Result<Vec<u8>, Error> {
    fs::read(path).map_err(|source| Error::Read {
        path: path.into(),
        source,
    })
}

fn load(
    game: &Path,
    path: &Path,
    id: String,
    origin: ModOrigin,
    warnings: &mut Vec<ModWarning>,
) -> Result<ModDescriptor, Error> {
    let mut d = ModDescriptor {
        id,
        descriptor_path: path.into(),
        origin,
        name: String::new(),
        path: None,
        archive: None,
        replace_paths: vec![],
        dependencies: vec![],
        supported_version: None,
        remote_file_id: None,
        version: None,
        source: None,
    };
    parse(path, &read_file(path)?, &mut d, false, warnings)?;
    if d.name.trim().is_empty() {
        return Err(Error::invalid(path, "missing mod name"));
    }
    if d.path.is_some() && d.archive.is_some() {
        warnings.push(ModWarning::DualSourcePreferPath {
            mod_id: d.id.clone(),
        });
    }
    let relative = d
        .path
        .as_ref()
        .or(d.archive.as_ref())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| Error::invalid(path, "missing path or archive"))?;
    let target = locate(&d, game, relative);
    let inner = target.join("descriptor.mod");
    let bytes = if d.path.is_some() && target.is_dir() {
        d.source = Some(ModSource::Directory(target));
        inner.is_file().then(|| read_file(&inner)).transpose()?
    } else if d.path.is_none() && target.is_file() {
        let zip = ZipLayer::open(&target)?;
        d.source = Some(ModSource::Archive(target));
        match zip.read_entry("descriptor.mod") {
            Ok(bytes) => Some(bytes),
            Err(e) if e.is_not_found() => None,
            Err(e) => return Err(e.into()),
        }
    } else {
        warnings.push(ModWarning::MissingContent {
            mod_id: d.id.clone(),
            target,
        });
        None
    };
    if let Some(bytes) = bytes {
        parse(&inner, &bytes, &mut d, true, warnings)?;
    }
    Ok(d)
}

pub fn discover_mods(game_dir: &Path, profile_dir: Option<&Path>) -> ModCatalog {
    let mut catalog = ModCatalog::default();
    let mut seen = BTreeSet::new();
    for (root, origin) in [
        (profile_dir, ModOrigin::Profile),
        (Some(game_dir), ModOrigin::GameDir),
    ] {
        let Some(root) = root else { continue };
        let Ok(files) = fs::read_dir(root.join("mod")) else {
            continue;
        };
        let mut paths = files
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("mod")) && p.is_file())
            .collect::<Vec<_>>();
        paths.sort();
        for path in paths {
            let id = key_for(&format!(
                "mod/{}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ));
            if seen.contains(&id) {
                continue;
            }
            match load(game_dir, &path, id, origin, &mut catalog.warnings) {
                Ok(d) => {
                    seen.insert(d.id.clone());
                    catalog.entries.push(d);
                }
                Err(e) => catalog.warnings.push(ModWarning::BrokenDescriptor {
                    path,
                    message: e.to_string(),
                }),
            }
        }
    }
    catalog
}

pub fn load_explicit_mod(
    game_dir: &Path,
    path: &Path,
    warnings: &mut Vec<ModWarning>,
) -> Result<ModDescriptor, Error> {
    let absolute = path.canonicalize().map_err(|source| Error::Read {
        path: path.into(),
        source,
    })?;
    let id = absolute.to_string_lossy().replace('\\', "/");
    load(game_dir, path, id, ModOrigin::Explicit, warnings)
}

/// Only selected, installed mods can satisfy dependencies. Later layers override earlier ones.
pub fn resolve_selected_mods(
    catalog: &ModCatalog,
    ids: &[String],
    warnings: &mut Vec<ModWarning>,
) -> Vec<ResolvedMod> {
    let entries = catalog
        .entries
        .iter()
        .map(|m| (&m.id, m))
        .collect::<BTreeMap<_, _>>();
    let mut names = BTreeMap::new();
    let mut selected = Vec::new();
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            continue;
        }
        let Some(m) = entries.get(id) else {
            warnings.push(ModWarning::UnknownModId { mod_id: id.clone() });
            continue;
        };
        if let Some(source) = &m.source {
            names
                .entry(m.name.trim().to_ascii_lowercase())
                .or_insert(selected.len());
            selected.push((*m, source));
        }
    }
    let mut degree = vec![0; selected.len()];
    let mut edges = vec![Vec::new(); selected.len()];
    for (i, (m, _)) in selected.iter().enumerate() {
        for dep in &m.dependencies {
            match names.get(&dep.trim().to_ascii_lowercase()) {
                Some(&j) if j != i => {
                    edges[j].push(i);
                    degree[i] += 1;
                }
                None => warnings.push(ModWarning::MissingDependency {
                    mod_id: m.id.clone(),
                    dependency_name: dep.clone(),
                }),
                _ => {}
            }
        }
    }
    let mut ready = (0..selected.len())
        .filter(|&i| degree[i] == 0)
        .map(Reverse)
        .collect::<BinaryHeap<_>>();
    let mut order = Vec::new();
    while let Some(Reverse(i)) = ready.pop() {
        order.push(i);
        for &j in &edges[i] {
            degree[j] -= 1;
            if degree[j] == 0 {
                ready.push(Reverse(j));
            }
        }
    }
    if order.len() != selected.len() {
        let remaining = (0..selected.len()).filter(|&i| degree[i] > 0);
        warnings.push(ModWarning::CyclicDependency {
            cycle_mod_ids: remaining
                .clone()
                .map(|i| selected[i].0.id.clone())
                .collect(),
        });
        order.extend(remaining);
    }
    order
        .into_iter()
        .map(|i| {
            let (m, source) = selected[i];
            ResolvedMod {
                id: m.id.clone(),
                source: source.clone(),
                replace_paths: m.replace_paths.clone(),
            }
        })
        .collect()
}

pub fn build_mod_layers(
    resolved: &[ResolvedMod],
    warnings: &mut Vec<ModWarning>,
) -> Vec<ContentLayer> {
    resolved
        .iter()
        .filter_map(|m| {
            let source = match &m.source {
                ModSource::Directory(p) if p.is_dir() => MountSource::Directory(p.clone()),
                ModSource::Archive(p) if p.is_file() => match ZipLayer::open(p) {
                    Ok(zip) => MountSource::Zip(Arc::new(zip)),
                    Err(e) => {
                        warnings.push(ModWarning::BrokenDescriptor {
                            path: p.clone(),
                            message: e.to_string(),
                        });
                        return None;
                    }
                },
                ModSource::Directory(p) | ModSource::Archive(p) => {
                    warnings.push(ModWarning::MissingContent {
                        mod_id: m.id.clone(),
                        target: p.clone(),
                    });
                    return None;
                }
            };
            Some(ContentLayer {
                id: format!("mod:{}", m.id),
                kind: LayerKind::Mod,
                source,
                replace_paths: m.replace_paths.clone(),
            })
        })
        .collect()
}
