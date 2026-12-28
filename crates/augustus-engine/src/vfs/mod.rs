// SPDX-License-Identifier: GPL-3.0-only

//! Layered virtual paths backed by directories and read-only archives.

mod archive;
mod path;
mod stack;
#[cfg(test)]
#[path = "../../tests/unit/vfs.rs"]
mod tests;

pub use archive::{MAX_ENTRY_BYTES, ZipLayer};
pub use path::{content_suffix, validate_virtual_path};
pub use stack::{
    AssetOrigin, ContentFile, ContentLayer, ContentSource, ContentStack, LayerKind, MountSource,
    ResolvedAsset,
};

use std::{io, path::PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum VfsError {
    #[error("{}: {source}", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{}: {message}", path.display())]
    InvalidData { path: PathBuf, message: String },
    #[error("{}: {source}", path.display())]
    Archive {
        path: PathBuf,
        #[source]
        source: zip::result::ZipError,
    },
    #[error("{}: unsupported compression method {method}", path.display())]
    UnsupportedCompression {
        path: PathBuf,
        method: zip::CompressionMethod,
    },
}

impl VfsError {
    fn invalid(path: impl Into<PathBuf>, message: impl Into<String>) -> Self {
        Self::InvalidData {
            path: path.into(),
            message: message.into(),
        }
    }

    fn read(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Read {
            path: path.into(),
            source,
        }
    }

    fn missing(path: impl Into<PathBuf>) -> Self {
        Self::read(
            path,
            io::Error::new(io::ErrorKind::NotFound, "content file not found"),
        )
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Read { source, .. } if source.kind() == io::ErrorKind::NotFound)
    }
}
