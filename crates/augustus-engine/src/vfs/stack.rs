// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{
    VfsError, ZipLayer,
    path::{under, virtual_path},
    validate_virtual_path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LayerKind {
    Base,
    Dlc,
    Mod,
}

#[derive(Debug, Clone)]
pub enum MountSource {
    Directory(PathBuf),
    Zip(Arc<ZipLayer>),
}

impl MountSource {
    pub fn path(&self) -> &Path {
        match self {
            Self::Directory(path) => path,
            Self::Zip(archive) => archive.path(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ContentLayer {
    pub id: String,
    pub kind: LayerKind,
    pub source: MountSource,
    pub replace_paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetOrigin {
    pub layer_id: String,
    pub virtual_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAsset {
    pub origin: AssetOrigin,
    pub bytes: Vec<u8>,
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
    /// Native path for directory mounts, archive path joined with entry name for diagnostics.
    pub source_path: PathBuf,
    pub layer_id: String,
    pub layer_root: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ContentStack {
    mounts: Vec<ContentLayer>,
    replacement_keys: Vec<Vec<String>>,
}

impl ContentStack {
    pub fn single_base(root: impl Into<PathBuf>) -> Self {
        Self::from_layers(vec![ContentLayer {
            id: "base".into(),
            kind: LayerKind::Base,
            source: MountSource::Directory(root.into()),
            replace_paths: Vec::new(),
        }])
    }

    pub fn from_layers(mut layers: Vec<ContentLayer>) -> Self {
        layers.sort_by_key(|layer| layer.kind);
        let replacement_keys = layers
            .iter_mut()
            .map(|layer| {
                let paths: Vec<_> = layer
                    .replace_paths
                    .iter()
                    .filter_map(|path| validate_virtual_path(path).ok())
                    .filter(|path| !path.is_empty())
                    .collect();
                layer.replace_paths = paths.iter().map(PathBuf::from).collect();
                paths
                    .into_iter()
                    .map(|path| path.to_ascii_lowercase())
                    .collect()
            })
            .collect();
        Self {
            mounts: layers,
            replacement_keys,
        }
    }

    pub fn layers(&self) -> &[ContentLayer] {
        &self.mounts
    }

    pub fn read(&self, relative: impl AsRef<Path>) -> Result<ContentFile, VfsError> {
        let source = self.lookup(&[relative.as_ref().to_path_buf()])?;
        Ok(ContentFile {
            path: source.source_path.clone(),
            bytes: source.read()?,
            virtual_path: source.virtual_path.into(),
            source_path: source.source_path,
            layer_id: source.layer.id.clone(),
        })
    }

    pub fn read_resolved(&self, relative: impl AsRef<Path>) -> Result<ResolvedAsset, VfsError> {
        self.lookup(&[relative.as_ref().to_path_buf()])?
            .read_resolved()
    }

    pub fn resolve(&self, relative: impl AsRef<Path>) -> Result<ContentSource, VfsError> {
        self.resolve_first(&[relative.as_ref().to_path_buf()])
    }

    /// Try equivalent names within each layer before descending to a lower layer.
    pub fn resolve_first(&self, paths: &[PathBuf]) -> Result<ContentSource, VfsError> {
        let source = self.lookup(paths)?;
        if matches!(source.layer.source, MountSource::Directory(_)) {
            fs::File::open(&source.source_path)
                .map_err(|error| VfsError::read(&source.source_path, error))?;
        }
        Ok(ContentSource {
            virtual_path: source.virtual_path.into(),
            source_path: source.source_path,
            layer_id: source.layer.id.clone(),
            layer_root: source.layer.source.path().to_owned(),
        })
    }

    fn lookup(&self, paths: &[PathBuf]) -> Result<Located<'_>, VfsError> {
        let mut candidates = paths
            .iter()
            .map(|path| validate_virtual_path(path).map(Candidate::new))
            .collect::<Result<Vec<_>, _>>()?;
        if self.mounts.is_empty() || candidates.is_empty() {
            return Err(VfsError::invalid(
                paths.first().map_or(Path::new(""), PathBuf::as_path),
                "content lookup has no layers or paths",
            ));
        }
        // Build the diagnostic path only on failure, not for every missed layer and suffix.
        let mut missing = (self.mounts.last().unwrap().source.path(), 0);
        for (layer, replacements) in self.layers_descending() {
            let mut remaining = false;
            for (i, candidate) in candidates.iter_mut().enumerate() {
                if candidate.shadowed {
                    continue;
                }
                match layer.probe(candidate)? {
                    Probe::File(source) => return Ok(source),
                    Probe::Shadowed => candidate.shadowed = true,
                    Probe::Missing => {
                        missing = (layer.source.path(), i);
                        candidate.shadowed = replaced(&candidate.key, replacements);
                        remaining |= !candidate.shadowed;
                    }
                }
            }
            if !remaining {
                break;
            }
        }
        Err(VfsError::missing(
            missing.0.join(&candidates[missing.1].path),
        ))
    }

    fn layers_descending(&self) -> impl Iterator<Item = (&ContentLayer, &[String])> {
        self.mounts
            .iter()
            .zip(self.replacement_keys.iter().map(Vec::as_slice))
            .rev()
    }

    pub fn read_in_layer_or_stack(
        &self,
        preferred_layer: Option<&str>,
        relative: &str,
    ) -> Result<ResolvedAsset, VfsError> {
        self.read_relative(preferred_layer, relative, &[])
    }

    pub fn read_relative(
        &self,
        preferred_layer: Option<&str>,
        primary: &str,
        fallbacks: &[&str],
    ) -> Result<ResolvedAsset, VfsError> {
        let candidate = Candidate::new(validate_virtual_path(Path::new(primary))?);
        if let Some(preferred) = self
            .mounts
            .iter()
            .rev()
            .find(|layer| Some(layer.id.as_str()) == preferred_layer)
        {
            let mut blocked = false;
            for (layer, replacements) in self
                .layers_descending()
                .take_while(|(layer, _)| layer.kind > preferred.kind)
            {
                match layer.probe(&candidate)? {
                    Probe::File(source) => return source.read_resolved(),
                    Probe::Shadowed => blocked = true,
                    Probe::Missing => {}
                }
                if blocked || replaced(&candidate.key, replacements) {
                    blocked = true;
                    break;
                }
            }
            if !blocked && let Probe::File(source) = preferred.probe(&candidate)? {
                return source.read_resolved();
            }
        }
        let mut result = self.read_resolved(primary);
        for fallback in fallbacks {
            if !matches!(&result, Err(error) if error.is_not_found()) {
                break;
            }
            result = self.read_resolved(fallback);
        }
        result
    }

    pub fn list_files(
        &self,
        relative: impl AsRef<Path>,
        extension: &str,
        recursive: bool,
    ) -> Result<Vec<PathBuf>, VfsError> {
        let directory = Candidate::new(validate_virtual_path(relative.as_ref())?);
        let mut listing = Listing {
            extension: extension.trim_start_matches('.'),
            blocked: Vec::new(),
            seen: BTreeMap::new(),
            files: BTreeSet::new(),
        };
        for (layer, replacements) in self.layers_descending() {
            if listing.hidden(&directory.key) {
                break;
            }
            if !directory.key.is_empty() {
                for (prefix, _) in directory
                    .path
                    .match_indices('/')
                    .chain(std::iter::once((directory.path.len(), "")))
                {
                    let path = &directory.path[..prefix];
                    let candidate = Candidate::new(path.to_owned());
                    match layer.node(&candidate)? {
                        Node::Directory(_) => {
                            listing.seen.entry(candidate.key).or_insert(true);
                        }
                        Node::File(_) => {
                            listing.seen.entry(candidate.key).or_insert(false);
                        }
                        Node::Missing | Node::Blocked => break,
                    }
                }
            }
            if listing.hidden(&directory.key) {
                break;
            }
            match &layer.source {
                MountSource::Directory(root) => {
                    if let Node::Directory(path) = directory_node(root, &directory.path)? {
                        listing.collect_directory(root, &path, recursive)?;
                    }
                }
                MountSource::Zip(archive) => {
                    let prefix_len = directory.key.len() + usize::from(!directory.key.is_empty());
                    for (path, is_directory) in archive.descendants(&directory.key) {
                        if recursive || !path[prefix_len..].contains('/') {
                            listing.record(path.to_owned(), is_directory);
                        }
                    }
                }
            }
            listing.blocked.extend(replacements);
        }
        Ok(listing.files.into_iter().collect())
    }
}

struct Candidate {
    path: String,
    key: String,
    shadowed: bool,
}

impl Candidate {
    fn new(path: String) -> Self {
        let key = path.to_ascii_lowercase();
        Self {
            path,
            key,
            shadowed: false,
        }
    }
}

struct Located<'a> {
    layer: &'a ContentLayer,
    virtual_path: String,
    source_path: PathBuf,
    key: String,
}

impl Located<'_> {
    fn read(&self) -> Result<Vec<u8>, VfsError> {
        match &self.layer.source {
            MountSource::Directory(_) => fs::read(&self.source_path)
                .map_err(|error| VfsError::read(&self.source_path, error)),
            MountSource::Zip(archive) => archive.read_entry(&self.key),
        }
    }

    fn read_resolved(self) -> Result<ResolvedAsset, VfsError> {
        Ok(ResolvedAsset {
            bytes: self.read()?,
            origin: AssetOrigin {
                layer_id: self.layer.id.clone(),
                virtual_path: self.virtual_path,
            },
        })
    }
}

enum Probe<'a> {
    File(Located<'a>),
    Shadowed,
    Missing,
}

enum Node {
    Directory(PathBuf),
    File(PathBuf),
    Blocked,
    Missing,
}

impl ContentLayer {
    fn node(&self, candidate: &Candidate) -> Result<Node, VfsError> {
        Ok(match &self.source {
            MountSource::Directory(root) => directory_node(root, &candidate.path)?,
            MountSource::Zip(archive) => {
                if let Some(path) = archive.entry_path(&candidate.key) {
                    Node::File(archive.path().join(path))
                } else if archive.is_directory(&candidate.key) {
                    Node::Directory(archive.path().join(&candidate.path))
                } else if candidate
                    .key
                    .match_indices('/')
                    .any(|(index, _)| archive.entry_path(&candidate.key[..index]).is_some())
                {
                    Node::Blocked
                } else {
                    Node::Missing
                }
            }
        })
    }

    fn probe(&self, candidate: &Candidate) -> Result<Probe<'_>, VfsError> {
        Ok(match self.node(candidate)? {
            Node::File(source_path) => Probe::File(Located {
                layer: self,
                virtual_path: virtual_path(self.source.path(), &source_path)?,
                source_path,
                key: candidate.key.clone(),
            }),
            Node::Directory(_) | Node::Blocked => Probe::Shadowed,
            Node::Missing => Probe::Missing,
        })
    }
}

fn replaced(key: &str, prefixes: &[String]) -> bool {
    prefixes.iter().any(|prefix| under(key, prefix))
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>, VfsError> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(VfsError::read(path, error)),
    }
}

fn directory_node(root: &Path, relative: &str) -> Result<Node, VfsError> {
    // The normal case uses a single native lookup.
    let direct = root.join(relative);
    if let Some(metadata) = match metadata(&direct) {
        Err(VfsError::Read { source, .. }) if source.kind() == io::ErrorKind::NotADirectory => {
            return Ok(Node::Blocked);
        }
        result => result?,
    } {
        return Ok(if metadata.is_dir() {
            Node::Directory(direct)
        } else if metadata.is_file() {
            Node::File(direct)
        } else {
            Node::Blocked
        });
    }
    let mut path = root.to_path_buf();
    let mut parts = relative.split_terminator('/').peekable();
    while let Some(part) = parts.next() {
        let direct = path.join(part);
        if metadata(&direct)?.is_some() {
            path = direct;
        } else {
            let Some(name) = directory_entries(&path)?
                .into_iter()
                .find(|entry| entry.file_name().eq_ignore_ascii_case(part))
                .map(|entry| entry.file_name())
            else {
                return Ok(Node::Missing);
            };
            path.push(name);
        }
        let Some(info) = metadata(&path)? else {
            return Ok(Node::Missing);
        };
        if !info.is_dir() {
            return Ok(if info.is_file() && parts.peek().is_none() {
                Node::File(path)
            } else {
                Node::Blocked
            });
        }
    }
    Ok(if metadata(&path)?.is_some() {
        Node::Directory(path)
    } else {
        Node::Missing
    })
}

fn directory_entries(path: &Path) -> Result<Vec<fs::DirEntry>, VfsError> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(VfsError::read(path, error)),
    };
    let mut entries = entries
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| VfsError::read(path, error))?;
    entries.sort_by_key(fs::DirEntry::file_name);
    Ok(entries)
}

struct Listing<'a> {
    extension: &'a str,
    blocked: Vec<&'a String>,
    seen: BTreeMap<String, bool>,
    files: BTreeSet<PathBuf>,
}

impl Listing<'_> {
    fn hidden(&self, key: &str) -> bool {
        self.blocked.iter().any(|prefix| under(key, prefix))
            || self.seen.get(key) == Some(&false)
            || key
                .match_indices('/')
                .any(|(index, _)| self.seen.get(&key[..index]) == Some(&false))
    }

    fn record(&mut self, path: String, directory: bool) -> bool {
        let key = path.to_ascii_lowercase();
        if self.hidden(&key) {
            return false;
        }
        let first = !self.seen.contains_key(&key);
        self.seen.entry(key).or_insert(directory);
        if first
            && !directory
            && Path::new(&path)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case(self.extension))
        {
            self.files.insert(path.into());
        }
        directory
    }

    fn collect_directory(
        &mut self,
        root: &Path,
        path: &Path,
        recursive: bool,
    ) -> Result<(), VfsError> {
        for entry in directory_entries(path)? {
            let path = entry.path();
            let relative = virtual_path(root, &path)?;
            if self.hidden(&relative.to_ascii_lowercase()) {
                continue;
            }
            let kind = entry
                .file_type()
                .map_err(|error| VfsError::read(&path, error))?;
            if (kind.is_dir() || kind.is_file())
                && self.record(relative, kind.is_dir())
                && recursive
            {
                self.collect_directory(root, &path, true)?;
            }
        }
        Ok(())
    }
}
