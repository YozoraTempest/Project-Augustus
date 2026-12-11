// SPDX-License-Identifier: GPL-3.0-only

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::*;

fn write_zip(path: &Path, entries: &[(&str, &[u8], CompressionMethod)]) {
    let mut writer = ZipWriter::new(fs::File::create(path).unwrap());
    for &(name, bytes, method) in entries {
        writer
            .start_file(
                name,
                SimpleFileOptions::default().compression_method(method),
            )
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
}

fn directory(root: &Path, name: &str, kind: LayerKind, files: &[(&str, &[u8])]) -> ContentLayer {
    let path = root.join(name);
    for &(name, bytes) in files {
        let file = path.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    ContentLayer {
        id: name.into(),
        kind,
        source: MountSource::Directory(path),
        replace_paths: vec![],
    }
}

fn archived(
    root: &Path,
    name: &str,
    kind: LayerKind,
    entries: &[(&str, &[u8], CompressionMethod)],
) -> ContentLayer {
    let path = root.join(format!("{name}.zip"));
    write_zip(&path, entries);
    ContentLayer {
        id: name.into(),
        kind,
        source: MountSource::Zip(Arc::new(ZipLayer::open(path).unwrap())),
        replace_paths: vec![],
    }
}

use CompressionMethod::{Deflated, Stored};
use LayerKind::{Base, Dlc, Mod};

#[test]
fn mixes_directory_and_zip_mounts_in_stable_priority_order() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let base = directory(
        root,
        "base",
        Base,
        &[("data/a.txt", b"base"), ("data/base.txt", b"base")],
    );
    let dlc = archived(root, "dlc", Dlc, &[("data/a.txt", b"dlc", Stored)]);
    let later = archived(root, "later", Dlc, &[("data/a.txt", b"later", Deflated)]);
    let overlay = directory(root, "overlay", Mod, &[("data/b.txt", b"mod")]);
    let stack = ContentStack::from_layers(vec![dlc, overlay, base, later]);
    assert_eq!(stack.read("data/a.txt").unwrap().bytes, b"later");
    assert_eq!(stack.read("data/base.txt").unwrap().bytes, b"base");
    assert_eq!(stack.read("data/b.txt").unwrap().bytes, b"mod");
    let candidates = ["data/a.txt".into(), "data/b.txt".into()];
    assert_eq!(
        stack.resolve_first(&candidates).unwrap().layer_id,
        "overlay"
    );
}

#[test]
fn replacements_and_file_directory_collisions_apply_across_sources() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let base = directory(
        root,
        "base",
        Base,
        &[
            ("data/old/base.txt", b"base"),
            ("data/cut/base.txt", b"base"),
            ("data/branch.txt/base.txt", b"base"),
            ("data/tree.txt", b"base"),
            ("data/merge/sibling.txt", b"base"),
        ],
    );
    let mut dlc = archived(
        root,
        "dlc",
        Dlc,
        &[
            ("data/old/new.txt", b"dlc", Deflated),
            ("data/cut/dlc.txt", b"dlc", Stored),
            ("data/branch.txt", b"dlc", Stored),
            ("data/tree.txt/dlc.txt", b"dlc", Deflated),
            ("data/merge/dlc.txt", b"dlc", Stored),
        ],
    );
    dlc.replace_paths.push(r"DATA\old".into());
    let mut overlay = directory(root, "overlay", Mod, &[("data/cut/mod.txt", b"mod")]);
    overlay.replace_paths.push("data/cut".into());
    let stack = ContentStack::from_layers(vec![base, dlc, overlay]);
    for path in [
        "data/old/base.txt",
        "data/cut/dlc.txt",
        "data/cut/base.txt",
        "data/branch.txt/base.txt",
        "data/tree.txt",
    ] {
        assert!(stack.read(path).unwrap_err().is_not_found(), "{path}");
        assert!(stack.resolve(path).unwrap_err().is_not_found(), "{path}");
    }
    assert_eq!(stack.read("data/old/new.txt").unwrap().bytes, b"dlc");
    assert_eq!(
        stack.list_files("data", ".TXT", true).unwrap(),
        [
            "data/branch.txt",
            "data/cut/mod.txt",
            "data/merge/dlc.txt",
            "data/merge/sibling.txt",
            "data/old/new.txt",
            "data/tree.txt/dlc.txt",
        ]
        .map(PathBuf::from)
    );
    assert_eq!(
        stack.list_files("DATA", "txt", false).unwrap(),
        [PathBuf::from("data/branch.txt")]
    );
    assert!(
        stack
            .list_files("data/branch.txt", "txt", true)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn normalizes_case_and_rejects_unsafe_paths_and_corrupt_entries() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let zip = archived(
        root,
        "mixed",
        Dlc,
        &[(r"Assets\./Tower.BIN", b"good", Stored)],
    );
    let base = directory(root, "base", Base, &[("Data/Mixed.txt", b"base")]);
    let stack = ContentStack::from_layers(vec![zip, base]);
    let asset = stack.read_resolved(r"assets\TOwer.bin").unwrap();
    assert_eq!(asset.origin.virtual_path, "Assets/Tower.BIN");
    assert_eq!(asset.bytes, b"good");
    assert_eq!(stack.read("data/mixed.TXT").unwrap().bytes, b"base");
    assert_eq!(
        content_suffix(
            Path::new(r"Assets\./Models/Tower.BIN"),
            Path::new("assets/models")
        ),
        Some(Path::new("Tower.BIN")),
    );
    for (index, name) in [r"data\..\bad.txt", "/bad.txt", r"C:\bad.txt"]
        .into_iter()
        .enumerate()
    {
        let path = root.join(format!("unsafe-{index}.zip"));
        write_zip(&path, &[(name, b"bad", Stored)]);
        assert!(matches!(
            ZipLayer::open(path),
            Err(VfsError::InvalidData { .. })
        ));
        assert!(matches!(
            stack.read(name),
            Err(VfsError::InvalidData { .. })
        ));
    }

    let corrupt = root.join("corrupt.zip");
    write_zip(&corrupt, &[("data/a.txt", b"good", Stored)]);
    let mut bytes = fs::read(&corrupt).unwrap();
    let mut archive = ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let offset = archive.by_index_raw(0).unwrap().data_start() as usize;
    bytes[offset] ^= 1;
    fs::write(&corrupt, bytes).unwrap();
    let layer = ZipLayer::open(corrupt).unwrap();
    assert!(
        layer
            .read_entry("data/a.txt")
            .unwrap_err()
            .to_string()
            .contains("CRC32")
    );
}

#[test]
fn relative_reads_try_strictly_higher_layers_then_preferred_then_fallbacks() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let preferred = archived(
        root,
        "preferred",
        Dlc,
        &[
            ("data/main.txt", b"preferred", Stored),
            ("data/local.txt", b"preferred", Stored),
            ("data/blocked/item.txt", b"preferred", Stored),
        ],
    );
    let sibling = archived(
        root,
        "sibling",
        Dlc,
        &[
            ("data/main.txt", b"sibling", Stored),
            ("data/local.txt", b"sibling", Stored),
        ],
    );
    let base = directory(root, "base", Base, &[("data/fallback.txt", b"fallback")]);
    let mut overlay = directory(
        root,
        "overlay",
        Mod,
        &[("data/main.txt", b"mod"), ("data/late.txt", b"late")],
    );
    overlay.replace_paths.push("data/blocked".into());
    let stack = ContentStack::from_layers(vec![preferred, sibling, base, overlay]);
    assert_eq!(
        stack
            .read_in_layer_or_stack(Some("preferred"), "data/main.txt")
            .unwrap()
            .bytes,
        b"mod"
    );
    assert_eq!(
        stack
            .read_in_layer_or_stack(Some("preferred"), "data/local.txt")
            .unwrap()
            .bytes,
        b"preferred"
    );
    assert_eq!(
        stack
            .read_in_layer_or_stack(None, "data/local.txt")
            .unwrap()
            .bytes,
        b"sibling"
    );
    assert_eq!(
        stack
            .read_relative(
                Some("preferred"),
                "data/blocked/item.txt",
                &["data/fallback.txt", "data/late.txt"],
            )
            .unwrap()
            .bytes,
        b"fallback"
    );
}

#[test]
fn eight_threads_read_stored_and_deflated_entries_from_one_archive() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("parallel.zip");
    let stored = b"plain data".repeat(4096);
    let deflated = b"compressed data".repeat(4096);
    write_zip(
        &path,
        &[
            ("data/plain.bin", &stored, Stored),
            ("data/packed.bin", &deflated, Deflated),
        ],
    );
    let archive = Arc::new(ZipLayer::open(path).unwrap());
    let barrier = std::sync::Barrier::new(8);
    thread::scope(|scope| {
        for _ in 0..8 {
            let archive = Arc::clone(&archive);
            let (stored, deflated, barrier) = (&stored, &deflated, &barrier);
            scope.spawn(move || {
                barrier.wait();
                for _ in 0..16 {
                    assert_eq!(&archive.read_entry("data/plain.bin").unwrap(), stored);
                    assert_eq!(&archive.read_entry("data/packed.bin").unwrap(), deflated);
                }
            });
        }
    });
}
