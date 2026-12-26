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
mod f11_land {
    use super::super::examples::*;
    #[test]
    fn uncored_states_and_territorial_cores_follow_both_owners_after_cession() {
        let mut w = world();
        w.set_revolution_in_province(2, true, None);
        w.set_revolution_in_province(3, true, None);
        let before = w.revolution_coverage("FRA");
        assert_eq!(
            (
                before.states.completed,
                before.states.eligible,
                before.nationwide.completed
            ),
            (30, 60, 60)
        );
        w.provinces.get_mut(&3).unwrap().owner = Some("BBB".into());
        w.reindex_owned_land();
        assert_eq!(w.revolution_coverage("FRA").nationwide.completed, 30);
        assert_eq!(w.revolution_coverage("BBB").states.completed, 30);
    }
}
