// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::ops::BitOr;

use augustus_engine::dirty::DirtyBits;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirtyDomains(DirtyBits);

impl DirtyDomains {
    pub const EMPTY: Self = Self(DirtyBits::EMPTY);
    pub const CLOCK: Self = Self(DirtyBits::from_bits(1u64 << 0));
    pub const TREASURY: Self = Self(DirtyBits::from_bits(1u64 << 1));
    pub const MONARCH_PWR: Self = Self(DirtyBits::from_bits(1u64 << 2));
    pub const MANPOWER: Self = Self(DirtyBits::from_bits(1u64 << 3));
    pub const PROVINCE_ECO: Self = Self(DirtyBits::from_bits(1u64 << 4));
    pub const CONSTRUCTION: Self = Self(DirtyBits::from_bits(1u64 << 5));
    pub const MILITARY: Self = Self(DirtyBits::from_bits(1u64 << 6));
    pub const DIPLOMACY: Self = Self(DirtyBits::from_bits(1u64 << 7));
    pub const MODIFIERS: Self = Self(DirtyBits::from_bits(1u64 << 8));
    pub const MAP_CONTROL: Self = Self(DirtyBits::from_bits(1u64 << 9));
    pub const TRADE: Self = Self(DirtyBits::from_bits(1u64 << 10));
    pub const SCRIPT: Self = Self(DirtyBits::from_bits(1u64 << 11));
    pub const REBELS: Self = Self(DirtyBits::from_bits(1u64 << 12));
    pub const INSTITUTIONS: Self = Self(DirtyBits::from_bits(1u64 << 13));
    pub const MISSIONS: Self = Self(DirtyBits::from_bits(1u64 << 14));
    pub const COLONIES: Self = Self(DirtyBits::from_bits(1u64 << 15));
    pub const AGES: Self = Self(DirtyBits::from_bits(1u64 << 16));
    pub const DISASTERS: Self = Self(DirtyBits::from_bits(1u64 << 17));
    pub const ESTATES: Self = Self(DirtyBits::from_bits(1u64 << 18));
    pub const HRE: Self = Self(DirtyBits::from_bits(1u64 << 19));
    pub const PAPACY: Self = Self(DirtyBits::from_bits(1u64 << 20));
    pub const DYNAMIC_COUNTRIES: Self = Self(DirtyBits::from_bits(1u64 << 21));
    /// 政府进度、政体、槽位或私有政府履历发生变化。
    pub const GOVERNMENT: Self = Self(DirtyBits::from_bits(1u64 << 22));
    /// 政府机制私有资源、冻结、冷却或交互序号发生变化。
    pub const GOVERNMENT_MECHANICS: Self = Self(DirtyBits::from_bits(1u64 << 23));
    /// 信仰资源私有余额、焦点集合或修订号发生变化。
    pub const FAITH: Self = Self(DirtyBits::from_bits(1u64 << 24));
    /// 国家政策私有启用集合或修订号发生变化。
    pub const POLICIES: Self = Self(DirtyBits::from_bits(1u64 << 25));
    pub const PARLIAMENT: Self = Self(DirtyBits::from_bits(1u64 << 26));
    pub const TRADE_COMPANIES: Self = Self(DirtyBits::from_bits(1u64 << 29));
    pub const CELESTIAL: Self = Self(DirtyBits::from_bits(1u64 << 27));
    pub const REVOLUTION: Self = Self(DirtyBits::from_bits(1u64 << 28));
    pub const GREAT_POWERS: Self = Self(DirtyBits::from_bits(1u64 << 30));
    pub const RIVALRY: Self = Self(DirtyBits::from_bits(1u64 << 31));
    pub const IDENTITY: Self = Self(DirtyBits::from_bits(1u64 << 32));
    pub const MERCENARIES: Self = Self(DirtyBits::from_bits(1u64 << 33));
    pub const LEADERS: Self = Self(DirtyBits::from_bits(1u64 << 34));
    pub const COURT: Self = Self(DirtyBits::from_bits(1u64 << 36));
    pub const SUCCESSION: Self = Self(DirtyBits::from_bits(1u64 << 37));
    pub const BLOCKADES: Self = Self(DirtyBits::from_bits(1u64 << 35));
    pub const ALL: Self = Self(DirtyBits::from_bits(
        Self::CLOCK.bits()
            | Self::TREASURY.bits()
            | Self::MONARCH_PWR.bits()
            | Self::MANPOWER.bits()
            | Self::PROVINCE_ECO.bits()
            | Self::CONSTRUCTION.bits()
            | Self::MILITARY.bits()
            | Self::DIPLOMACY.bits()
            | Self::MODIFIERS.bits()
            | Self::MAP_CONTROL.bits()
            | Self::TRADE.bits()
            | Self::SCRIPT.bits()
            | Self::REBELS.bits()
            | Self::INSTITUTIONS.bits()
            | Self::MISSIONS.bits()
            | Self::COLONIES.bits()
            | Self::AGES.bits()
            | Self::ESTATES.bits()
            | Self::HRE.bits()
            | Self::PAPACY.bits()
            | Self::DYNAMIC_COUNTRIES.bits()
            | Self::GOVERNMENT.bits()
            | Self::GOVERNMENT_MECHANICS.bits()
            | Self::FAITH.bits()
            | Self::POLICIES.bits()
            | Self::PARLIAMENT.bits()
            | Self::CELESTIAL.bits()
            | Self::TRADE_COMPANIES.bits()
            | Self::REVOLUTION.bits()
            | Self::GREAT_POWERS.bits()
            | Self::RIVALRY.bits()
            | Self::MERCENARIES.bits()
            | Self::LEADERS.bits()
            | Self::BLOCKADES.bits()
            | Self::COURT.bits()
            | Self::SUCCESSION.bits()
            | Self::IDENTITY.bits()
            | Self::DISASTERS.bits(),
    ));

    pub fn contains(self, other: Self) -> bool {
        self.0.contains(other.0)
    }

    pub fn intersects(self, other: Self) -> bool {
        self.0.intersects(other.0)
    }

    pub fn insert(&mut self, other: Self) {
        self.0.insert(other.0);
    }

    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    pub const fn from_bits(bits: u64) -> Self {
        Self(DirtyBits::from_bits(bits))
    }

    pub const fn as_i64(self) -> i64 {
        assert!(self.bits() <= i64::MAX as u64);
        self.bits() as i64
    }

    pub const fn bits(self) -> u64 {
        self.0.bits()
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
    /// Only owner/controller mutations affect the political palette.
    pub map_control_provinces: BTreeSet<u32>,
    pub map_ownership_changed: bool,
    pub armies: BTreeSet<u32>,
    pub month_ticked: bool,
}

impl WorldChangeLog {
    pub fn take_map_control_changes(&mut self) -> (BTreeSet<u32>, bool) {
        (
            std::mem::take(&mut self.map_control_provinces),
            std::mem::take(&mut self.map_ownership_changed),
        )
    }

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

const _: () = assert!(DirtyDomains::ALL.bits() & (1u64 << 63) == 0);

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
