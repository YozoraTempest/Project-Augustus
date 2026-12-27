// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    Country, Development, Province, ProvinceKind, revolution_types::GreatPowerRules,
    world::trade::test_fixtures::military_rules,
};

pub fn date() -> GameDate {
    GameDate::new(1700, 1, 1).unwrap()
}

pub fn world() -> World {
    let tags = ["AAA", "BBB", "CCC", "DDD", "EEE", "FFF", "GGG"];
    let land = tags
        .into_iter()
        .enumerate()
        .map(|(i, tag)| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(tag.into());
            p.controller = p.owner.clone();
            p.development = Development {
                tax: Some(10 - i as u32),
                production: Some(1),
                manpower: Some(1),
            };
            (1 + i as u32, p)
        })
        .collect();
    let mut w = World::new(
        tags.map(Country::new),
        land,
        1..=7,
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_great_powers(
        GreatPowerRules {
            seats: 4,
            ..Default::default()
        },
        vec![],
        date(),
    );
    w.country_mut("AAA")
        .unwrap()
        .finances
        .refund(Money::from(200));
    w
}
