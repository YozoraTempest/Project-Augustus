// SPDX-License-Identifier: GPL-3.0-only

use std::ops::{BitOr, BitOrAssign};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirtyBits(u64);

impl DirtyBits {
    pub const EMPTY: Self = Self(0);
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn is_empty(self) -> bool {
        self == Self::EMPTY
    }

    pub const fn from_bits(bits: u64) -> Self {
        assert!(bits <= i64::MAX as u64, "dirty bit 63 is reserved");
        Self(bits)
    }

    pub const fn bits(self) -> u64 {
        self.0
    }
}

impl BitOr for DirtyBits {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for DirtyBits {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ChangeRevision(pub u64);

#[test]
#[should_panic(expected = "bit 63")]
fn wide_dirty_rejects_sign_bit() {
    DirtyBits::from_bits(1 << 63);
}
