// SPDX-License-Identifier: GPL-3.0-only

use super::RegimentClass;
use crate::{Money, revolution_types::CountryInstance};

#[derive(Debug, Clone, Copy)]
pub struct Shares {
    pub max_ratio: Money,
    /// 包括改革、按实际热忱折算的贡献及其他已生效来源。
    pub sum_fraction: Money,
    pub special_unit_forcelimit: Money,
}

impl Shares {
    pub fn cap(self, land_limit: Money) -> u64 {
        let land_limit = land_limit.max(Money::ZERO);
        let ratio = (self.sum_fraction * (Money::ONE + self.special_unit_forcelimit))
            .max(Money::ZERO)
            .min(self.max_ratio.max(Money::ZERO));
        u64::try_from((land_limit * ratio).floor()).expect("invalid guard limit")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    pub cap: u64,
    pub serving: u64,
    pub queued: u64,
}

impl Quota {
    pub fn free(self) -> u64 {
        self.cap
            .saturating_sub(self.serving)
            .saturating_sub(self.queued)
    }
}

/// 军事域和运输域各交互斥的团行。团未移除前不按兵力、溃退或所在编组打折。
pub fn serving<'a>(
    country: &CountryInstance,
    armies: impl IntoIterator<Item = (&'a CountryInstance, RegimentClass)>,
    cargo: impl IntoIterator<Item = (&'a CountryInstance, RegimentClass)>,
) -> u64 {
    armies
        .into_iter()
        .chain(cargo)
        .filter(|&(owner, class)| owner == country && class == RegimentClass::RevolutionaryGuard)
        .count() as u64
}

#[cfg(test)]
#[path = "../../../../tests/unit/world/revolution/guard/quota/f42_quota.rs"]
mod f42_quota;
