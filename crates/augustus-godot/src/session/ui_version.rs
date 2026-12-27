// SPDX-License-Identifier: GPL-3.0-only

use std::cell::Cell;

use augustus_core::GameDate;

#[derive(Clone, Copy)]
pub(super) struct UiReadVersion {
    pub(super) epoch: u64,
    pub(super) revision: u64,
}

#[derive(Default)]
pub(super) struct ReadVersion {
    epoch: u64,
    observed: Cell<Option<(u64, Option<GameDate>, u64)>>,
    reset_pending: bool,
}

impl ReadVersion {
    pub(super) fn bump(&self) {
        if let Some((core, date, v)) = self.observed.get() {
            self.observed.set(Some((core, date, v + 1)));
        }
    }
    pub(super) fn reset(&mut self) {
        self.epoch += 1;
        self.observed.set(None);
        self.reset_pending = true;
    }

    pub(super) fn take_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset_pending)
    }

    pub(super) fn observe(&self, core_revision: u64, date: Option<GameDate>) -> UiReadVersion {
        let revision = self.observed.get().map_or(0, |(core, old_date, revision)| {
            revision + u64::from(core != core_revision || old_date != date)
        });
        self.observed.set(Some((core_revision, date, revision)));
        UiReadVersion {
            epoch: self.epoch,
            revision,
        }
    }
}

#[test]
fn wide_dirty_frames_merge_until_reset() {
    use augustus_core::{DirtyDomains as D, WorldChangeLog};
    let mut version = ReadVersion::default();
    let mut pending = WorldChangeLog::default();
    for domains in [
        D::GREAT_POWERS | D::RIVALRY,
        D::IDENTITY,
        D::from_bits(1 << 62),
    ] {
        super::runtime::merge_dirty(
            &mut pending,
            WorldChangeLog {
                domains,
                ..Default::default()
            },
        );
    }
    assert_eq!(pending.domains.as_i64(), (7i64 << 30) | (1 << 62));
    version.reset();
    assert!(version.take_reset());
    assert!(!version.take_reset());
}
