// SPDX-License-Identifier: GPL-3.0-only

//! Adapt the engine content stack to EU4's existing error and install APIs.

use std::{
    ops::Deref,
    path::{Path, PathBuf},
};

pub use augustus_engine::vfs::{
    AssetOrigin, ContentFile, ContentLayer, ContentSource, ContentStack as EngineContentStack,
    LayerKind, MountSource, ResolvedAsset, VfsError, ZipLayer, content_suffix,
    validate_virtual_path,
};

use crate::{Error, assets::install::InstallValidation};

impl From<VfsError> for Error {
    fn from(error: VfsError) -> Self {
        match error {
            VfsError::Read { path, source } => Self::Read { path, source },
            VfsError::InvalidData { path, message } => Self::invalid(path, message),
            VfsError::Archive { path, source } => Self::invalid(path, source.to_string()),
            VfsError::UnsupportedCompression { path, method } => {
                Self::invalid(path, format!("unsupported compression method {method}"))
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ContentStack(EngineContentStack);

/// VFS resolves file replacements. Apply remaining definitions from low to
/// high priority, preserving the VFS path order within each layer.
pub(crate) fn ordered_files(
    stack: &ContentStack,
    dir: &str,
    extension: &str,
    recursive: bool,
) -> Vec<Result<ContentFile, Error>> {
    let paths = match stack.list_files(dir, extension, recursive) {
        Ok(p) => p,
        Err(e) => return vec![Err(e)],
    };
    let mut files: Vec<_> = paths.into_iter().map(|p| stack.read(p)).collect();
    files.sort_by_cached_key(|file| {
        file.as_ref()
            .ok()
            .and_then(|f| stack.layers().iter().position(|l| l.id == f.layer_id))
    });
    files
}

impl Deref for ContentStack {
    type Target = EngineContentStack;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl ContentStack {
    /// Whether the stack declares this tree, even when a later layer hides
    /// every file. Effective definitions still come exclusively from the VFS.
    pub(crate) fn declares_tree(&self, dir: &str) -> bool {
        let dir = Path::new(dir);
        self.layers().iter().any(|layer| {
            layer.replace_paths.iter().any(|path| {
                let path = PathBuf::from(path.as_os_str().to_ascii_lowercase());
                dir.starts_with(&path) || path.starts_with(dir)
            }) || match &layer.source {
                MountSource::Directory(root) => root.join(dir).exists(),
                MountSource::Zip(archive) => archive
                    .list_entries()
                    .any(|(key, _)| Path::new(key).starts_with(dir)),
            }
        })
    }

    pub fn single_base(root: impl Into<PathBuf>) -> Self {
        Self(EngineContentStack::single_base(root))
    }

    pub fn from_layers(layers: Vec<ContentLayer>) -> Self {
        Self(EngineContentStack::from_layers(layers))
    }

    pub fn read(&self, relative: impl AsRef<Path>) -> Result<ContentFile, Error> {
        Ok(self.0.read(relative)?)
    }

    pub fn resolve(&self, relative: impl AsRef<Path>) -> Result<ContentSource, Error> {
        Ok(self.0.resolve(relative)?)
    }

    pub fn resolve_first(&self, paths: &[PathBuf]) -> Result<ContentSource, Error> {
        Ok(self.0.resolve_first(paths)?)
    }

    pub fn list_files(
        &self,
        relative: impl AsRef<Path>,
        extension: &str,
        recursive: bool,
    ) -> Result<Vec<PathBuf>, Error> {
        Ok(self.0.list_files(relative, extension, recursive)?)
    }

    pub fn resolve_existing_texture(&self, relative: impl AsRef<Path>) -> Result<PathBuf, Error> {
        Ok(self.resolve(relative)?.source_path)
    }

    pub fn validate_module_root(root: &Path) -> Result<InstallValidation, Error> {
        Ok(crate::assets::install::validate_eu4_install(root))
    }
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
            .map_or(Path::new(""), |layer| layer.source.path())
    }

    pub fn read(&self, relative: impl AsRef<Path>) -> Result<ContentFile, Error> {
        self.stack.read(relative)
    }

    pub fn ordered_text_files(&self, relative: &str) -> Vec<Result<ContentFile, Error>> {
        ordered_files(self.stack, relative, "txt", false)
    }

    pub fn text_files(&self, relative: &str) -> Result<Vec<PathBuf>, Error> {
        self.files(relative, "txt")
    }

    pub fn files(&self, relative: &str, extension: &str) -> Result<Vec<PathBuf>, Error> {
        self.stack.list_files(relative, extension, false)
    }
}
