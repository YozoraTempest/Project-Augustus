// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use augustus_engine::{
    dirty::{ChangeRevision, DirtyBits},
    modifier::{ModifierAccumulator, ModifierEntry, ModifierValue},
    time::GameClock,
    vfs::ContentStack,
};
use serde::{Deserialize, Serialize};

use crate::{Result, module_descriptor};

#[derive(Clone, Serialize, Deserialize)]
pub struct Sector {
    pub owner: String,
    pub output: i64,
    pub guard: i64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Faction {
    pub resources: BTreeMap<String, i64>,
    #[serde(default)]
    pub territory: BTreeSet<String>,
    #[serde(default)]
    pub ledger: Vec<i64>,
}

#[derive(Clone, Default)]
pub struct SampleDirty {
    pub flags: DirtyBits,
    pub revision: ChangeRevision,
}

impl SampleDirty {
    pub const CLOCK: DirtyBits = DirtyBits::from_bits(1u64);
    pub const ECONOMY: DirtyBits = DirtyBits::from_bits(1u64 << 1);
    pub const TERRITORY: DirtyBits = DirtyBits::from_bits(1u64 << 2);
    pub const UI: DirtyBits = DirtyBits::from_bits(1u64 << 3);

    fn mark(&mut self, flags: DirtyBits) {
        self.flags |= flags | Self::UI;
        self.revision.0 += 1;
    }
}

pub enum SampleOrder<'a> {
    TransferSector { sector: &'a str, to: &'a str },
    InvestSector { sector: &'a str },
}

#[derive(Clone)]
pub struct World {
    pub clock: GameClock,
    pub sectors: BTreeMap<String, Sector>,
    pub factions: BTreeMap<String, Faction>,
    pub dirty: SampleDirty,
}

impl World {
    pub fn load(stack: &ContentStack) -> Result<Self> {
        let mut world = Self {
            clock: GameClock::new(module_descriptor().default_start_date),
            sectors: serde_json::from_slice(&stack.read("rules/sectors.json")?.bytes)?,
            factions: serde_json::from_slice(&stack.read("rules/factions.json")?.bytes)?,
            dirty: SampleDirty::default(),
        };
        for (name, sector) in &world.sectors {
            let owner = world
                .factions
                .get_mut(&sector.owner)
                .ok_or("unknown owner")?;
            owner.territory.insert(name.clone());
        }
        Ok(world)
    }

    pub fn apply(&mut self, order: SampleOrder<'_>) -> Result<()> {
        match order {
            SampleOrder::InvestSector { sector } => {
                let site = self.sectors.get_mut(sector).ok_or("unknown sector")?;
                let owner = self.factions.get_mut(&site.owner).unwrap();
                let energy = owner.resources.get_mut("energy").unwrap();
                if *energy < 10 {
                    return Err("insufficient energy".into());
                }
                *energy -= 10;
                site.output += 1;
                self.dirty.mark(SampleDirty::ECONOMY);
            }
            SampleOrder::TransferSector { sector, to } => {
                let site = self.sectors.get_mut(sector).ok_or("unknown sector")?;
                if !self.factions.contains_key(to) || site.owner == to {
                    return Err("invalid destination".into());
                }
                self.factions
                    .get_mut(&site.owner)
                    .unwrap()
                    .territory
                    .remove(sector);
                self.factions
                    .get_mut(to)
                    .unwrap()
                    .territory
                    .insert(sector.into());
                site.owner = to.into();
                self.dirty.mark(SampleDirty::TERRITORY);
            }
        }
        Ok(())
    }

    pub fn advance(&mut self, days: u32) -> Result<()> {
        let start = module_descriptor().default_start_date;
        for _ in 0..days {
            let before = self.dirty.clone();
            if !self.clock.step_calendar_day() {
                return Err("calendar exhausted".into());
            }
            let date = self.clock.date();
            match start.days_until(date) {
                30 => self.apply(SampleOrder::InvestSector { sector: "sol" })?,
                210 => self.apply(SampleOrder::TransferSector {
                    sector: "luna",
                    to: "dawn",
                })?,
                _ => {}
            }
            for faction in self.factions.values_mut() {
                let energy = faction.resources.get_mut("energy").unwrap();
                let mut income = ModifierAccumulator::<_, _, _, i64>::new("energy");
                for id in &faction.territory {
                    let site = &self.sectors[id];
                    income.push(ModifierEntry {
                        scope: id,
                        source: "production",
                        value: ModifierValue::Flat(site.output),
                    });
                    if date.day() == 1 {
                        income.push(ModifierEntry {
                            scope: id,
                            source: "upkeep",
                            value: ModifierValue::Flat(-site.guard),
                        });
                    }
                }
                *energy += income.finish().flat_total;
                if date.day() == 1 {
                    faction.ledger.push(*energy);
                }
            }
            self.dirty.mark(SampleDirty::CLOCK | SampleDirty::ECONOMY);
            assert!(self.dirty.revision > before.revision);
            assert!(self.dirty.flags.contains(before.flags));
        }
        Ok(())
    }
}
