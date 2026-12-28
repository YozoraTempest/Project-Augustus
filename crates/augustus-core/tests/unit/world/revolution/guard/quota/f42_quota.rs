// SPDX-License-Identifier: GPL-3.0-only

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
