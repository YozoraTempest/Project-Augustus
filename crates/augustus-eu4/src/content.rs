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

impl Deref for ContentStack {
    type Target = EngineContentStack;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl ContentStack {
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

    pub fn text_files(&self, relative: &str) -> Result<Vec<PathBuf>, Error> {
        self.files(relative, "txt")
    }

    pub fn files(&self, relative: &str, extension: &str) -> Result<Vec<PathBuf>, Error> {
        self.stack.list_files(relative, extension, false)
    }
}
