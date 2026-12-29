// SPDX-License-Identifier: GPL-3.0-only

mod audit;
mod scan;

use augustus_eu4::assets::{
    dlc::{RulesPreset, assemble_rules},
    mods::{ModCatalog, load_explicit_mod},
};
use std::{env, error::Error, fs::File, io::BufWriter, path::PathBuf};

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    // Windows 调试构建装配完整开局所需栈空间超过主线程默认值。
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(export)?
        .join()
        .unwrap()
}

fn export() -> Result<(), Box<dyn Error + Send + Sync>> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let root = args.next().ok_or("expected game directory")?;
    let output = args.next().ok_or("expected new report file")?;
    let mut selection = RulesPreset::for_installation(&root).selection();
    let mut catalog = ModCatalog::default();
    for path in args {
        if path.as_os_str() == "--pure" {
            selection.dlcs.clear();
        } else if let Some(id) = path.to_str().and_then(|s| s.strip_prefix("--dlc=")) {
            selection.dlcs.push(id.into());
        } else {
            let entry = load_explicit_mod(&root, &path, &mut catalog.warnings)?;
            selection.mods.push(entry.id.clone());
            catalog.entries.push(entry);
        }
    }
    for warning in &catalog.warnings {
        eprintln!("{warning:?}");
    }
    let rules = assemble_rules(&root, &catalog, selection)?;
    let blocks = scan::scan(&rules.stack)?;
    let opening = rules.opening(None, None, None);
    let error = opening.as_ref().err().map(ToString::to_string);
    let records = audit::report(&blocks, opening.as_ref().ok().map(|o| o.state()));
    let mut report = BufWriter::new(File::create_new(output)?);
    serde_json::to_writer_pretty(
        &mut report,
        &serde_json::json!({
            "selection": rules.selection,
            "date": opening.as_ref().ok().map(|game| game.start_date().to_string()),
            "opening_error": error,
            "blocks": records,
        }),
    )?;
    std::io::Write::flush(&mut report)?;
    opening?;
    Ok(())
}
