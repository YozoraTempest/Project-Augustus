// SPDX-License-Identifier: GPL-3.0-only

//! EU4 content virtual filesystem and layered override rules.

use std::path::{Component, Path, PathBuf};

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
    #[cfg(not(test))]
    pub virtual_path: PathBuf,
    #[cfg(not(test))]
    pub source_path: PathBuf,
    #[cfg(not(test))]
    pub layer_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentStack {
    pub mounts: Vec<ContentLayer>,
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
        Self { mounts: layers }
    }

    pub fn layers(&self) -> &[ContentLayer] {
        &self.mounts
    }

    pub fn read(&self, relative: impl AsRef<Path>) -> Result<ContentFile, Error> {
        let relative = validate_virtual_path(relative.as_ref())?;
        let mut last_error = None;
        for layer in self.mounts.iter().rev() {
            let source_path = layer.root.join(&relative);
            match std::fs::read(&source_path) {
                Ok(bytes) => {
                    return Ok(ContentFile {
                        path: source_path.clone(),
                        bytes,
                        #[cfg(not(test))]
                        virtual_path: relative.clone(),
                        #[cfg(not(test))]
                        source_path,
                        #[cfg(not(test))]
                        layer_id: layer.id.clone(),
                    });
                }
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                    last_error = Some(Error::Read {
                        path: source_path,
                        source,
                    });
                }
                Err(source) => {
                    return Err(Error::Read {
                        path: source_path,
                        source,
                    });
                }
            }
        }
        Err(last_error.unwrap_or_else(|| Error::invalid(relative, "content stack has no layers")))
    }

    pub fn list_files(
        &self,
        relative: impl AsRef<Path>,
        extension: &str,
        recursive: bool,
    ) -> Result<Vec<PathBuf>, Error> {
        let relative = validate_virtual_path(relative.as_ref())?;
        let extension = extension.trim_start_matches('.');
        let mut files = std::collections::BTreeMap::<PathBuf, usize>::new();
        let mut blocked = Vec::<PathBuf>::new();
        for (index, layer) in self.mounts.iter().enumerate().rev() {
            let directory = layer.root.join(&relative);
            let mut layer_files = Vec::new();
            collect_files(
                &directory,
                &relative,
                extension,
                recursive,
                &mut layer_files,
            )?;
            for path in layer_files {
                if blocked.iter().any(|prefix| path_prefix(prefix, &path)) {
                    continue;
                }
                files.entry(path).or_insert(index);
            }
            for replace_path in &layer.replace_paths {
                let Ok(replace_path) = validate_virtual_path(replace_path) else {
                    continue;
                };
                if path_prefix(&relative, &replace_path) || path_prefix(&replace_path, &relative) {
                    blocked.push(replace_path);
                }
            }
        }
        let mut result = files.into_keys().collect::<Vec<_>>();
        result.sort();
        Ok(result)
    }

    pub fn resolve_existing_texture(&self, relative: impl AsRef<Path>) -> Result<PathBuf, Error> {
        Ok(self.read(relative)?.path)
    }

    pub fn validate_module_root(root: &Path) -> Result<InstallValidation, Error> {
        Ok(crate::assets::install::validate_eu4_install(root))
    }
}

fn validate_virtual_path(path: &Path) -> Result<PathBuf, Error> {
    if path.is_absolute()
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
    Ok(path.to_path_buf())
}

fn path_prefix(prefix: &Path, path: &Path) -> bool {
    let mut prefix_components = prefix.components();
    let mut path_components = path.components();
    loop {
        match prefix_components.next() {
            Some(expected) => {
                if path_components.next() != Some(expected) {
                    return false;
                }
            }
            None => return true,
        }
    }
}

fn collect_files(
    directory: &Path,
    relative: &Path,
    extension: &str,
    recursive: bool,
    files: &mut Vec<PathBuf>,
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
        let file_type = entry.file_type().map_err(|source| Error::Read {
            path: entry.path(),
            source,
        })?;
        let next = relative.join(entry.file_name());
        if file_type.is_dir() && recursive {
            collect_files(&entry.path(), &next, extension, recursive, files)?;
        } else if file_type.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|candidate| candidate.eq_ignore_ascii_case(extension))
        {
            files.push(next);
        }
    }
    Ok(())
}

pub(crate) struct ContentRoot {
    stack: ContentStack,
}

impl ContentRoot {
    #[allow(dead_code)]
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self::from_stack(ContentStack::single_base(root.as_ref().to_path_buf()))
    }

    pub fn from_stack(stack: ContentStack) -> Self {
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

#[cfg(test)]
mod tests {
    use super::{ContentLayer, ContentStack, LayerKind};
    use std::path::Path;

    #[test]
    fn reads_and_overlays_files_by_layer_priority() {
        let base = tempfile::tempdir().expect("base");
        let mod_dir = tempfile::tempdir().expect("mod");
        std::fs::create_dir_all(base.path().join("interface")).expect("base dir");
        std::fs::create_dir_all(mod_dir.path().join("interface")).expect("mod dir");
        std::fs::write(base.path().join("interface/a.txt"), b"base").expect("base file");
        std::fs::write(mod_dir.path().join("interface/a.txt"), b"mod").expect("mod file");
        let stack = ContentStack::from_layers(vec![
            ContentLayer {
                id: "mod".into(),
                kind: LayerKind::Mod,
                root: mod_dir.path().into(),
                replace_paths: vec![],
            },
            ContentLayer {
                id: "base".into(),
                kind: LayerKind::Base,
                root: base.path().into(),
                replace_paths: vec![],
            },
        ]);
        let file = stack.read("interface/a.txt").expect("read");

        assert_eq!(file.bytes, b"mod");
        assert_eq!(
            stack.list_files("interface", "txt", false).expect("list"),
            vec![Path::new("interface/a.txt")]
        );
    }

    #[test]
    fn replace_path_cuts_off_lower_directory_and_rejects_traversal() {
        let base = tempfile::tempdir().expect("base");
        let mod_dir = tempfile::tempdir().expect("mod");
        std::fs::create_dir_all(base.path().join("interface")).expect("base dir");
        std::fs::create_dir_all(mod_dir.path().join("interface")).expect("mod dir");
        std::fs::write(base.path().join("interface/base.txt"), b"base").expect("base file");
        std::fs::write(mod_dir.path().join("interface/mod.txt"), b"mod").expect("mod file");
        let stack = ContentStack::from_layers(vec![
            ContentLayer {
                id: "base".into(),
                kind: LayerKind::Base,
                root: base.path().into(),
                replace_paths: vec![],
            },
            ContentLayer {
                id: "mod".into(),
                kind: LayerKind::Mod,
                root: mod_dir.path().into(),
                replace_paths: vec!["interface".into()],
            },
        ]);
        let files = stack.list_files("interface", "txt", false).expect("list");
        assert_eq!(files, vec![Path::new("interface/mod.txt")]);
        assert!(stack.read("../secret.txt").is_err());
        assert!(stack.read(Path::new("/secret.txt")).is_err());
    }
}
