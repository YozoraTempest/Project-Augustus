// SPDX-License-Identifier: GPL-3.0-only

use augustus_engine::rng::RandomStream;
use augustus_sample_module::{
    Result, content, module_descriptor, save,
    state::{SampleDirty, World},
    ui,
};

fn main() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let stack = content::mount(dir.path())?;
    let mut continuous = World::load(&stack)?;
    assert_eq!(continuous.sectors["sol"].output, 4);
    let hud = ui::load(&stack)?;
    println!("VFS: directory + ZIP override, replace_paths, list_files, read_relative OK");
    println!(
        "HUD {}: child inserted, style overridden, 0 warnings",
        hud.id
    );

    let mut resumed = continuous.clone();
    continuous.advance(365)?;
    // Vary the first reload reproducibly without changing simulation rules.
    let mut rng = RandomStream::seeded(42);
    let checkpoint = 1 + rng.next_bounded(179) as u32;
    resumed.advance(checkpoint)?;
    let mut resumed = save::round_trip(&dir.path().join("early.json"), resumed)?;
    resumed.advance(180 - checkpoint)?;
    let mut resumed = save::round_trip(&dir.path().join("year.json"), resumed)?;
    resumed.advance(185)?;

    let start = module_descriptor().default_start_date;
    let end = continuous.clock.date();
    assert_eq!(start.days_until(end), 365);
    assert_eq!(continuous.factions["dawn"].ledger.len(), 12);
    // Opening reserves + production - investment - monthly upkeep.
    let energy = 20 + 365 * 4 + 336 + 156 * 2 - 10 - 12 - 6 * 2;
    assert_eq!(continuous.factions["dawn"].resources["energy"], energy);
    assert_eq!(continuous.sectors["sol"].output, 5);
    assert_eq!(continuous.sectors["luna"].owner, "dawn");
    let flags =
        SampleDirty::CLOCK | SampleDirty::ECONOMY | SampleDirty::TERRITORY | SampleDirty::UI;
    assert_eq!(continuous.dirty.flags, flags);
    println!(
        "{start} -> {end}: 365 days, 12 settlements, 2 orders, revision {}",
        continuous.dirty.revision.0
    );

    let expected = save::encode(continuous)?;
    assert!(expected == save::encode(resumed)?, "resumed save differs");
    println!(
        "Days {checkpoint} and 180 reload: clean final JSON byte-identical ({} bytes)",
        expected.len()
    );
    save::verify_migration(&expected)?;
    println!("Save migration v1 -> v2: OK");
    Ok(())
}
