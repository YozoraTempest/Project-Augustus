// SPDX-License-Identifier: GPL-3.0-only

use super::coverage::{CountryCoverage, Coverage};
use crate::{World, revolution_types::Progress, world::prosperity::administration::LandStatus};

impl World {
    pub fn revolution_progress(&self, id: u32) -> Progress {
        self.revolution.history.spread.progress(id)
    }

    // Read the committed LandChangeSet projection. Reindexing replaces both ownership
    // rows and reconciles capital states before any downstream query can run.
    pub fn revolution_coverage(&self, tag: &str) -> CountryCoverage {
        let mut totals = CountryCoverage::default();
        for id in self.owned_land_provinces(tag) {
            let dev = u128::from(self.provinces[&id].development.total().unwrap_or_default());
            let add = |row: &mut Coverage| {
                row.eligible += dev;
                if self.revolution_progress(id) == Progress::COMPLETE {
                    row.completed += dev;
                }
            };
            add(&mut totals.nationwide);
            if self.land_status(tag, id) == LandStatus::State {
                add(&mut totals.states);
            }
        }
        totals
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/revolution/land/f11_land.rs"]
mod f11_land;
