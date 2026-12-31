// SPDX-License-Identifier: GPL-3.0-only

use super::*;

mod fixtures {
    #![allow(dead_code)]
    use crate as augustus_core;
    include!("../../common/mod.rs");
}

#[test]
fn occupation_follows_stationary_armies_and_clears_abandoned_progress() {
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = province.owner.clone();
    province.development = crate::Development {
        tax: Some(1),
        production: Some(1),
        manpower: Some(1),
    };
    let provinces = (1..=3).map(|id| (id, province.clone())).collect();
    let mut world = World::new(
        [crate::Country::new("AAA"), crate::Country::new("BBB")],
        provinces,
        1..=3,
        [],
        fixtures::military_rules(),
        [],
    )
    .unwrap();
    let date = GameDate::new(1444, 11, 11).unwrap();
    world.war_state.insert(crate::War::new(
        1,
        "BBB",
        "AAA",
        date,
        crate::CasusBelli::NoCb,
    ));
    world.military.armies.insert(
        1,
        Army {
            id: 1,
            country: "BBB".into(),
            country_number: 1,
            home_province: 1,
            province: 1,
            regiments: vec![crate::Regiment::fresh(
                crate::UnitKind::Infantry,
                REGIMENT_STRENGTH,
            )],
            movement: None,
            battle_id: None,
            retreating: false,
            landing: None,
            retreat_shattered: None,
            exiled: false,
            retreat_previous: None,
            retreat_return: None,
            general: None,
        },
    );
    world.tick_occupations(date);
    assert_eq!(
        world.province(1).unwrap().occupation,
        Some(OccupationProgress {
            occupier: "BBB".into(),
            days: 1,
        }),
    );

    world.military.armies.get_mut(&1).unwrap().province = 2;
    world.rebels.besiegers.insert(3, 1);
    world.tick_occupations(date.checked_add_days(1).unwrap());
    assert!(world.province(1).unwrap().occupation.is_none());
    assert_eq!(
        world.province(2).unwrap().occupation.as_ref().unwrap().days,
        1,
    );
    assert!(!world.rebels.besiegers.contains_key(&3));
}
