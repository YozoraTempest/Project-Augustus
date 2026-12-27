// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Country, Development, DiplomacyRules, DiplomacyState, Money, NavalRules, Province,
    ProvinceKind, SubjectKind, SubjectTypeRules, World,
};

#[test]
fn force_limits_use_owned_development_goods_and_only_direct_subjects() {
    let countries = [("AAA", 1), ("BBB", 4), ("CCC", 5)].map(|(tag, capital)| {
        let mut country = Country::new(tag);
        country.capital = Some(capital);
        country
    });
    let mut provinces = [
        (1, "AAA", 10, 0),
        (2, "AAA", 20, 50_000),
        (3, "AAA", 10, 50_000),
        (4, "BBB", 20, 0),
        (5, "CCC", 80, 0),
    ]
    .into_iter()
    .map(|(id, tag, development, autonomy)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.cores.insert(tag.into());
        province.development = Development {
            tax: Some(development - 2),
            production: Some(1),
            manpower: Some(1),
        };
        province.local_autonomy_milli = autonomy;
        province.terrain_supply = 30;
        if id == 2 {
            province.trade_good = Some("rope".into());
        }
        (id, province)
    })
    .collect::<std::collections::BTreeMap<_, _>>();
    provinces.insert(6, Province::new(ProvinceKind::Sea));

    let mut military = common::military_rules();
    military.base_land_forcelimit = Money::from(6);
    military.base_naval_forcelimit = Money::from(12);
    military.development_land_forcelimit = Money::new(1, 1);
    military.development_naval_forcelimit = Money::new(1, 1);
    military.starting_army_size = Money::ONE;
    military
        .goods_land_forcelimit
        .insert("rope".into(), Money::new(5, 1));
    let mut world = World::new(countries, provinces, 1..=6, [], military, [])
        .unwrap()
        .with_naval_rules(NavalRules {
            ports: [(1, 6), (2, 6), (4, 6), (5, 6)].into(),
            goods_naval_forcelimit: [("rope".into(), Money::new(75, 2))].into(),
            ..Default::default()
        })
        .with_diplomacy_rules(DiplomacyRules {
            subject_types: [(
                "vassal".into(),
                SubjectTypeRules {
                    forcelimit_to_overlord: Money::new(2, 1),
                    naval_forcelimit_to_overlord: Money::new(3, 2),
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        });

    assert_eq!(world.local_land_force_limit(2), Some(Money::new(15, 1)));
    assert_eq!(world.country_land_force_limit("AAA"), Some(9));
    assert_eq!(world.country_naval_force_limit("AAA"), Some(14));

    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("BBB", "CCC", SubjectKind::Vassal);
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    world = world.with_diplomacy(diplomacy);
    assert_eq!(world.country_land_force_limit("BBB"), Some(10));
    assert_eq!(world.country_land_force_limit("AAA"), Some(10));
    assert_eq!(world.country_naval_force_limit("AAA"), Some(15));

    world.spawn_scenario_armies(Money::ZERO, Money::ZERO, Money::ZERO, None);
    let regiments = world
        .armies()
        .values()
        .filter(|army| army.country == "AAA")
        .map(|army| army.regiments.len())
        .sum::<usize>();
    assert_eq!(regiments, 10);
}
