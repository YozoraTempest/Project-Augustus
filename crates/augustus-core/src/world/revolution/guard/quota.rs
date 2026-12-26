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
mod f42_quota {
    use super::*;
    use crate::world::revolution::examples::country;
    use RegimentClass::{Regular, RevolutionaryGuard as Guard};

    #[test]
    fn limit_keeps_fractional_sources_until_final_floor() {
        let mut shares = Shares {
            max_ratio: Money::ONE,
            sum_fraction: Money::new(5, 1),
            special_unit_forcelimit: Money::ZERO,
        };
        assert_eq!(shares.cap(50.into()), 25);
        shares.sum_fraction = Money::new(3334, 4);
        shares.special_unit_forcelimit = Money::new(5, 1);
        assert_eq!(shares.cap(2.into()), 1);
        assert_eq!(shares.cap(10_000.into()), 5001);
        shares.sum_fraction = Money::ONE;
        assert_eq!(shares.cap(3.into()), 3);
        shares.sum_fraction = -Money::ONE;
        assert_eq!(shares.cap(3.into()), 0);
    }

    #[test]
    fn negative_land_limit_or_max_ratio_grants_no_slots() {
        let mut shares = Shares {
            max_ratio: Money::ONE,
            sum_fraction: Money::ONE,
            special_unit_forcelimit: Money::ZERO,
        };
        assert_eq!(shares.cap(Money::ONE), 1);
        assert_eq!(shares.cap(-Money::ONE), 0);
        shares.max_ratio = -Money::ONE;
        assert_eq!(shares.cap(Money::ONE), 0);
        assert_eq!(shares.cap(-Money::ONE), 0);
    }

    #[test]
    fn transferring_surviving_regiments_preserves_only_this_generation_slots() {
        let owner = country("AAA");
        let old = CountryInstance {
            generation: 0,
            ..owner.clone()
        };
        let mut land = vec![
            (&owner, Regular),
            (&old, Guard),
            (&owner, Guard),
            (&owner, Guard),
        ];
        let mut cargo = land.split_off(3);
        assert_eq!(
            serving(&owner, land.iter().copied(), cargo.iter().copied()),
            2
        );
        land.append(&mut cargo);
        assert_eq!(serving(&owner, land, cargo), 2);
        for (class, key) in [(Regular, "regular"), (Guard, "revolutionary_guard")] {
            let value = serde_json::to_value(class).unwrap();
            assert_eq!(value, key);
            assert_eq!(
                serde_json::from_value::<RegimentClass>(value).unwrap(),
                class
            );
        }
    }
}
