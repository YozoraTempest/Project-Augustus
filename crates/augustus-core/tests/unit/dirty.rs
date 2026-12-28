// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn wide_dirty_frames() {
    use DirtyDomains as D;
    let mut log = WorldChangeLog::default();
    log.mark(D::GREAT_POWERS | D::RIVALRY);
    log.mark(D::IDENTITY | D::from_bits(1 << 62));
    log.mark(D::MERCENARIES | D::LEADERS | D::BLOCKADES | D::COURT | D::SUCCESSION);
    assert_eq!(
        std::mem::take(&mut log.domains).as_i64(),
        (255i64 << 30) | (1 << 62)
    );
    assert_eq!(log.domains.as_i64(), 0);
    assert!(D::ALL.contains(D::IDENTITY | D::RIVALRY));
}
