// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use std::collections::BTreeMap;

use augustus_core::{CasusBelli, Country, DiplomacyState, HreState, Province, ProvinceKind, World};

#[test]
fn territorial_reasons_group_explored_goals_without_revealing_an_unknown_owner() {
    let countries = [("AAA", 1), ("BBB", 2), ("CCC", 4)].map(|(tag, id)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country
    });
    let provinces = [(1, "AAA"), (2, "BBB"), (3, "BBB"), (4, "CCC")].map(|(id, owner)| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(owner.into());
        p.controller = p.owner.clone();
        p.development.tax = Some(1);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        p.hre = id == 3;
        if id != 3 {
            p.cores.insert("AAA".into());
        }
        (id, p)
    });
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_claim("AAA", 3);
    let hre = HreState {
        emperor: Some("AAA".into()),
        imperial_ban_allowed: true,
        ..Default::default()
    };
    let world = World::new(
        countries,
        provinces.into(),
        1..=4,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_hre(Default::default(), hre)
    .with_visibility_map([], [("AAA".into(), vec![2, 3])].into());

    let mut goals = vec![
        CasusBelli::Reconquest { province: 2 },
        CasusBelli::Conquest { province: 3 },
        CasusBelli::ImperialBan { province: 3 },
    ];
    assert_eq!(
        world.territorial_casus_belli("AAA"),
        BTreeMap::from([("BBB".into(), goals.clone())])
    );
    goals.push(CasusBelli::NoCb);
    assert_eq!(world.available_casus_belli("AAA", "BBB"), goals);
    assert!(
        world
            .available_casus_belli("AAA", "CCC")
            .contains(&CasusBelli::Reconquest { province: 4 })
    );
}
