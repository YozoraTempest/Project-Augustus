// SPDX-License-Identifier: GPL-3.0-only

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use augustus_engine::vfs::{ContentLayer, ContentStack, LayerKind, MountSource, ZipLayer};
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::Result;

pub fn mount(root: &Path) -> Result<ContentStack> {
    let base = root.join("base");
    fs::create_dir_all(base.join("rules"))?;
    fs::create_dir_all(base.join("ui/obsolete"))?;
    fs::write(
        base.join("rules/sectors.json"),
        r#"{"sol":{"owner":"dawn","output":1,"guard":1}}"#,
    )?;
    fs::write(
        base.join("rules/factions.json"),
        r#"{
        "dawn":{"resources":{"energy":20}},
        "dusk":{"resources":{"energy":10}}
    }"#,
    )?;
    fs::write(
        base.join("ui/hud.json"),
        r#"{"id":"bridge","bar":"power","label":"Energy","row":"sector"}"#,
    )?;
    fs::write(base.join("ui/obsolete/legacy.json"), "{}")?;

    let archive = root.join("stars.zip");
    let mut zip = ZipWriter::new(fs::File::create(&archive)?);
    for (path, data) in [
        (
            "rules/sectors.json",
            r#"{
            "sol":{"owner":"dawn","output":4,"guard":1},
            "luna":{"owner":"dusk","output":2,"guard":2}
        }"#,
        ),
        (
            "ui/hud_patch.json",
            r#"{
            "document":"bridge","target":"power","title":"Grid energy",
            "child":"reserve","caption":"ui/reserve.txt"
        }"#,
        ),
        ("ui/reserve.txt", "Reserve"),
    ] {
        zip.start_file(path, SimpleFileOptions::default())?;
        zip.write_all(data.as_bytes())?;
    }
    zip.finish()?;

    let stack = ContentStack::from_layers(vec![
        ContentLayer {
            id: "base".into(),
            kind: LayerKind::Base,
            source: MountSource::Directory(base),
            replace_paths: vec![],
        },
        ContentLayer {
            id: "stars".into(),
            kind: LayerKind::Mod,
            source: MountSource::Zip(ZipLayer::open(archive)?.into()),
            replace_paths: vec!["ui/obsolete".into()],
        },
    ]);
    assert_eq!(stack.read("rules/sectors.json")?.layer_id, "stars");
    assert_eq!(stack.read("rules/factions.json")?.layer_id, "base");
    assert!(
        stack
            .read("ui/obsolete/legacy.json")
            .unwrap_err()
            .is_not_found()
    );
    assert_eq!(
        stack.list_files("ui", "json", true)?,
        ["ui/hud.json", "ui/hud_patch.json"].map(PathBuf::from)
    );
    Ok(stack)
}
