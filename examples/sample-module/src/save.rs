// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, path::Path};

use augustus_engine::{
    dirty::{ChangeRevision, DirtyBits},
    save::{
        SaveEnvelope, decode_envelope_with_migration, encode_json_pretty, read_bytes,
        write_encoded_atomic,
    },
    time::{GameClock, GameDate},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Result, module_descriptor,
    state::{Faction, SampleDirty, Sector, World},
};

pub const SCHEMA_VERSION: u32 = 2;
pub const MIN_SUPPORTED: u32 = 1;

// The simulation steps whole days, so there is no wall-clock remainder.
#[derive(Serialize, Deserialize)]
pub struct SampleSave {
    date: GameDate,
    sectors: BTreeMap<String, Sector>,
    factions: BTreeMap<String, Faction>,
    revision: u64,
    flags: u32,
}

pub fn encode(world: World) -> Result<Vec<u8>> {
    let module = module_descriptor();
    let save = SaveEnvelope {
        schema_version: SCHEMA_VERSION,
        module_id: module.id.into(),
        content_root: module.schema_namespace.into(),
        opening_date: module.default_start_date,
        debug_tainted: false,
        game: SampleSave {
            date: world.clock.date(),
            sectors: world.sectors,
            factions: world.factions,
            revision: world.dirty.revision.0,
            flags: u32::try_from(world.dirty.flags.bits())
                .map_err(|_| "sample save flags exceed u32")?,
        },
    };
    let bytes = encode_json_pretty(&save)?;
    assert!(!std::str::from_utf8(&bytes)?.contains("\"debug_tainted\""));
    Ok(bytes)
}

fn migrate(version: u32, mut envelope: Value) -> Value {
    if version == 1 {
        if let Some(factions) = envelope["game"]["factions"].as_object_mut() {
            for faction in factions.values_mut().filter_map(Value::as_object_mut) {
                if let Some(energy) = faction.remove("treasury") {
                    faction.insert("resources".into(), json!({"energy": energy}));
                }
            }
        }
        envelope["schema_version"] = SCHEMA_VERSION.into();
    }
    envelope
}

fn decode(bytes: &[u8]) -> Result<SaveEnvelope<SampleSave>> {
    let save = decode_envelope_with_migration(bytes, SCHEMA_VERSION, MIN_SUPPORTED, migrate)?;
    assert!(!save.debug_tainted);
    assert_eq!(save.schema_version, SCHEMA_VERSION);
    assert_eq!(save.module_id, module_descriptor().id);
    Ok(save)
}

pub fn round_trip(path: &Path, world: World) -> Result<World> {
    write_encoded_atomic(path, &encode(world)?)?;
    let game = decode(&read_bytes(path)?)?.game;
    Ok(World {
        clock: GameClock::new(game.date),
        factions: game.factions,
        sectors: game.sectors,
        dirty: SampleDirty {
            revision: ChangeRevision(game.revision),
            flags: DirtyBits::from_bits(u64::from(game.flags)),
        },
    })
}

pub fn verify_migration(current: &[u8]) -> Result<()> {
    let mut old: Value = serde_json::from_slice(current)?;
    old["schema_version"] = 1.into();
    for faction in old["game"]["factions"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        let resources = faction
            .as_object_mut()
            .unwrap()
            .remove("resources")
            .unwrap();
        faction["treasury"] = resources["energy"].clone();
    }
    let migrated = decode(&serde_json::to_vec(&old)?)?;
    assert!(
        encode_json_pretty(&migrated)? == current,
        "migration changed state"
    );
    Ok(())
}

#[test]
fn wide_dirty_save_refuses_truncation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut world = World::load(&crate::content::mount(dir.path())?)?;
    world.dirty.flags = DirtyBits::from_bits(u64::from(u32::MAX));
    let mut loaded = round_trip(&dir.path().join("flags.json"), world)?;
    assert_eq!(loaded.dirty.flags.bits(), u64::from(u32::MAX));
    loaded.dirty.flags |= DirtyBits::from_bits(1 << 32);
    assert!(encode(loaded).is_err());
    Ok(())
}
