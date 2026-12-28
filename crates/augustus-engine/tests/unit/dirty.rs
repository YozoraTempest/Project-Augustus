// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
#[should_panic(expected = "bit 63")]
fn wide_dirty_rejects_sign_bit() {
    DirtyBits::from_bits(1 << 63);
}
