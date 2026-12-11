// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::ops::BitOr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirtyDomains(u32);

impl DirtyDomains {
    pub const EMPTY: Self = Self(0);
    pub const CLOCK: Self = Self(1 << 0);
    pub const TREASURY: Self = Self(1 << 1);
    pub const MONARCH_PWR: Self = Self(1 << 2);
    pub const MANPOWER: Self = Self(1 << 3);
    pub const PROVINCE_ECO: Self = Self(1 << 4);
    pub const CONSTRUCTION: Self = Self(1 << 5);
    pub const MILITARY: Self = Self(1 << 6);
    pub const DIPLOMACY: Self = Self(1 << 7);
    pub const MODIFIERS: Self = Self(1 << 8);
    pub const MAP_CONTROL: Self = Self(1 << 9);
    pub const TRADE: Self = Self(1 << 10);
    pub const ALL: Self = Self((1 << 11) - 1);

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

    /// 返回用于跨语言传输的变化域位掩码。
    pub const fn bits(self) -> u32 {
        self.0
    }
}

impl BitOr for DirtyDomains {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// Transient changes collected since the last drain. The revision survives a drain.
#[derive(Debug, Clone, Default)]
pub struct WorldChangeLog {
    pub revision: u64,
    pub domains: DirtyDomains,
    pub countries: BTreeSet<String>,
    pub provinces: BTreeSet<u32>,
    pub armies: BTreeSet<u32>,
    pub month_ticked: bool,
}

impl WorldChangeLog {
    pub(crate) fn mark(&mut self, domains: DirtyDomains) {
        self.domains.insert(domains);
        self.revision += 1;
    }

    pub(crate) fn country(&mut self, domains: DirtyDomains, tag: &str) {
        self.mark(domains);
        if !self.countries.contains(tag) {
            self.countries.insert(tag.to_owned());
        }
    }

    pub(crate) fn province(&mut self, domains: DirtyDomains, id: u32, owner: Option<&str>) {
        if let Some(tag) = owner {
            self.country(domains, tag);
        } else {
            self.mark(domains);
        }
        self.provinces.insert(id);
    }

    pub(crate) fn army(&mut self, domains: DirtyDomains, id: u32, country: &str) {
        self.country(domains, country);
        self.armies.insert(id);
    }
}
