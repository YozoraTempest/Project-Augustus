// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use flate2::read::DeflateDecoder;
use zip::{CompressionMethod, ZipArchive};

use super::{VfsError, validate_virtual_path};

pub const MAX_ENTRY_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug)]
pub struct ZipLayer {
    path: PathBuf,
    file: File,
    entries: BTreeMap<String, ZipEntryMeta>,
    directories: BTreeMap<String, String>,
}

#[derive(Debug)]
struct ZipEntryMeta {
    original_path: String,
    normalized_path: String,
    compression: Compression,
    data_start: u64,
    compressed_size: u64,
    uncompressed_size: u64,
    crc32: u32,
}

#[derive(Debug)]
enum Compression {
    Stored,
    Deflate,
}

impl ZipLayer {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, VfsError> {
        let path = path.as_ref().to_path_buf();
        let archive_error = |source| VfsError::Archive {
            path: path.clone(),
            source,
        };
        let file = File::open(&path).map_err(|error| VfsError::read(&path, error))?;
        let length = file
            .metadata()
            .map_err(|error| VfsError::read(&path, error))?
            .len();
        let mut archive = ZipArchive::new(file).map_err(archive_error)?;
        let mut entries = BTreeMap::new();
        let mut directories = BTreeMap::new();

        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index).map_err(archive_error)?;
            let original_path = entry.name().to_owned();
            let normalized = validate_virtual_path(Path::new(&original_path))?;
            let key = normalized.to_ascii_lowercase();
            let diagnostic = path.join(&normalized);
            let compression = match entry.compression() {
                CompressionMethod::Stored => Compression::Stored,
                CompressionMethod::Deflated => Compression::Deflate,
                method => {
                    return Err(VfsError::UnsupportedCompression {
                        path: diagnostic,
                        method,
                    });
                }
            };
            if entry.encrypted() {
                return Err(VfsError::invalid(diagnostic, "encrypted archive entry"));
            }
            if entry
                .data_start()
                .checked_add(entry.compressed_size())
                .is_none_or(|end| end > length)
            {
                return Err(VfsError::invalid(
                    diagnostic,
                    "archive entry extends beyond the file",
                ));
            }
            if key.is_empty() && !entry.is_dir() {
                return Err(VfsError::invalid(
                    diagnostic,
                    "archive file has an empty path",
                ));
            }
            let mut parent = normalized.as_str();
            while let Some((prefix, _)) = parent.rsplit_once('/') {
                directories
                    .entry(prefix.to_ascii_lowercase())
                    .or_insert_with(|| prefix.to_owned());
                parent = prefix;
            }
            if entry.is_dir() {
                if key.is_empty() {
                    continue;
                }
                directories.insert(key, normalized);
                continue;
            }
            entries.insert(
                key,
                ZipEntryMeta {
                    original_path,
                    normalized_path: normalized,
                    compression,
                    data_start: entry.data_start(),
                    compressed_size: entry.compressed_size(),
                    uncompressed_size: entry.size(),
                    crc32: entry.crc32(),
                },
            );
        }
        if let Some(conflict) = entries.keys().find(|key| directories.contains_key(*key)) {
            return Err(VfsError::invalid(
                path.join(conflict),
                "archive path is both a file and a directory",
            ));
        }

        Ok(Self {
            path,
            file: archive.into_inner(),
            entries,
            directories,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn list_entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries
            .iter()
            .map(|(key, entry)| (key.as_str(), entry.original_path.as_str()))
    }

    pub(super) fn entry_path(&self, key: &str) -> Option<&str> {
        self.entries
            .get(key)
            .map(|entry| entry.normalized_path.as_str())
    }

    pub(super) fn is_directory(&self, key: &str) -> bool {
        key.is_empty() || self.directories.contains_key(key)
    }

    pub(super) fn descendants(&self, key: &str) -> impl Iterator<Item = (&str, bool)> {
        let prefix = if key.is_empty() {
            String::new()
        } else {
            format!("{key}/")
        };
        let file_prefix = prefix.clone();
        self.directories
            .range(prefix.clone()..)
            .take_while(move |(key, _)| key.starts_with(&prefix))
            .map(|(_, path)| (path.as_str(), true))
            .chain(
                self.entries
                    .range(file_prefix.clone()..)
                    .take_while(move |(key, _)| key.starts_with(&file_prefix))
                    .map(|(_, entry)| (entry.normalized_path.as_str(), false)),
            )
    }

    pub fn read_entry(&self, normalized_key: &str) -> Result<Vec<u8>, VfsError> {
        let entry = self
            .entries
            .get(normalized_key)
            .ok_or_else(|| VfsError::missing(self.path.join(normalized_key)))?;
        let path = self.path.join(&entry.original_path);
        // Allow overhead for incompressible deflate streams while bounding the input allocation.
        if entry.uncompressed_size > MAX_ENTRY_BYTES || entry.compressed_size > MAX_ENTRY_BYTES * 2
        {
            return Err(VfsError::invalid(
                &path,
                "archive entry exceeds the size limit",
            ));
        }
        if matches!(entry.compression, Compression::Stored)
            && entry.compressed_size != entry.uncompressed_size
        {
            return Err(VfsError::invalid(&path, "stored entry size mismatch"));
        }
        let mut compressed = vec![0; entry.compressed_size as usize];
        read_exact_at(&self.file, &mut compressed, entry.data_start)
            .map_err(|error| VfsError::read(&path, error))?;
        let bytes = match entry.compression {
            Compression::Stored => compressed,
            Compression::Deflate => {
                let mut bytes = Vec::new();
                DeflateDecoder::new(compressed.as_slice())
                    .take(entry.uncompressed_size + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|error| VfsError::read(&path, error))?;
                bytes
            }
        };
        if bytes.len() as u64 != entry.uncompressed_size {
            return Err(VfsError::invalid(&path, "archive entry size mismatch"));
        }
        if crc32fast::hash(&bytes) != entry.crc32 {
            return Err(VfsError::invalid(&path, "archive entry CRC32 mismatch"));
        }
        Ok(bytes)
    }
}

fn read_exact_at(file: &File, mut buffer: &mut [u8], mut offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::FileExt as _;
    #[cfg(windows)]
    use std::os::windows::fs::FileExt as _;

    while !buffer.is_empty() {
        #[cfg(unix)]
        let result = file.read_at(buffer, offset);
        #[cfg(windows)]
        let result = file.seek_read(buffer, offset);

        match result {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => {
                offset += count as u64;
                buffer = &mut buffer[count..];
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
