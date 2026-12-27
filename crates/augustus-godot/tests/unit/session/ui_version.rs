// SPDX-License-Identifier: GPL-3.0-only

use super::*;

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
        super::super::runtime::merge_dirty(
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
