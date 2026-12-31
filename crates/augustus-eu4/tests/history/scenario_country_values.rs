// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{MonarchPowerKind, Money, Simulation};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn country_values_replay_in_date_order_and_reset_between_openings() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/defines/01_history_values.lua",
            "NDefines.NCountry.ESTATE_MIN_DISTRIBUTED_CROWNLAND = 30
             NDefines.NCountry.BASE_POWER_INCREASE = 6
             NDefines.NCountry.NAT_FOCUS_INCREASE = 1000
             NDefines.NCountry.NAT_FOCUS_DECREASE = -2
             NDefines.NCountry.POWER_MAX = 1000",
        ),
        (
            "common/estates/01_history_values.txt",
            "estate_reedkeepers = { trigger = { always = yes } }",
        ),
        (
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt national_focus = ADM
             monarch = { name = Rowan adm = 1 dip = 1 mil = 1 }",
        ),
        (
            "history/countries/ENG - Marsh.txt",
            "capital = 5 technology_group = belt national_focus = DIP
             monarch = { name = Rowan adm = 1 dip = 1 mil = 1 }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2
             technology_group = belt
             national_focus = DIP
             add_prestige = 10
             add_army_tradition = 12.5
             add_army_professionalism = 0.12
             change_estate_land_share = { estate = estate_reedkeepers share = 10 }
             1453.5.29 = {
                 national_focus = DIP
                 add_prestige = 135
                 add_army_tradition = 4.5
                 add_army_professionalism = 0.3
                 change_estate_land_share = { estate = estate_reedkeepers share = -5 }
             }
             1444.11.11 = {
                 national_focus = ADM
                 add_prestige = 1.25
                 if = { limit = { NOT = { has_dlc = Missing } }
                        add_estate_loyalty = { estate = estate_reedkeepers loyalty = -10 } }
             }
             1453.5.29 = {
                 national_focus = MIL
                 add_prestige = -10.5
                 add_army_professionalism = -0.1
                 add_estate_loyalty = { estate = estate_reedkeepers loyalty = 7 }
             }
             1453.6.2 = {
                 national_focus = none
                 monarch = { name = Fern adm = 3 dip = 3 mil = 3 }
                 add_army_tradition = -2
                 add_navy_tradition = 1.25
             }",
        ),
    ] {
        let path = overlay.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "scenario-values-test".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    let open = |date| {
        OpeningWorld::load_requested(&stack, Some(date), None, None)
            .unwrap()
            .0
    };
    let values = |opening: &OpeningWorld| {
        let world = opening.state();
        let country = world.country("FRA").unwrap();
        let estate = &world.estates().countries["FRA"];
        (
            country.prestige_milli,
            Money::new(world.traditions("FRA").unwrap().army.balance_micro, 6),
            world.army_professionalism("FRA"),
            estate.crown_land_milli,
            estate.slots["estate_reedkeepers"].loyalty_milli,
        )
    };

    let later = open("1453.5.29");
    let earlier = open("1444.11.11");
    assert_eq!(
        values(&later),
        (89_500, Money::from(17), Money::new(32, 2), 25_000, 47_000)
    );
    assert_eq!(
        values(&earlier),
        (
            11_250,
            Money::new(125, 1),
            Money::new(12, 2),
            20_000,
            40_000
        )
    );

    let world = earlier.state();
    assert_eq!(
        world.country("FRA").unwrap().national_focus,
        Some(MonarchPowerKind::Adm)
    );
    assert_eq!(world.monthly_monarch_power("FRA"), Some([1009, 7, 7]));
    let country = world.country("FRA").unwrap();
    let power = &country.monarch_power;
    assert_eq!((power.adm, power.dip, power.mil), (1000, 98, 98));
    let taxes: Money = world
        .owned_land_provinces("FRA")
        .map(|p| world.province_annual_tax(p).unwrap())
        .sum();
    assert_eq!(
        country.finances.treasury(),
        (taxes * Money::from(2)).max(Money::from(50))
    );
    assert!(earlier.country_history_has_conflicts("ENG"));
    assert_eq!(world.country("ENG").unwrap().national_focus, None);
    assert_eq!(world.monthly_monarch_power("ENG"), Some([7, 7, 7]));

    let world = open("1453.6.2").into_world();
    assert_eq!(world.country("FRA").unwrap().national_focus, None);
    assert_eq!(world.monthly_monarch_power("FRA"), Some([9, 9, 9]));
    let traditions = world.traditions("FRA").unwrap();
    assert_eq!(traditions.army.balance_micro, 26_000_000);
    assert_eq!(traditions.navy.balance_micro, 1_250_000);

    let mut simulation = Simulation::new(later.start_date());
    let mut world = later.into_world();
    assert_eq!(
        world.country("FRA").unwrap().national_focus,
        Some(MonarchPowerKind::Mil)
    );
    assert_eq!(world.monthly_monarch_power("FRA"), Some([7, 7, 1009]));
    let before = world.country("FRA").unwrap().monarch_power.clone();
    assert_eq!(before.cap, 1000);
    assert_eq!((before.adm, before.dip, before.mil), (98, 98, 1000));
    simulation.advance_days(&mut world, 3, None);
    let after = &world.country("FRA").unwrap().monarch_power;
    assert_eq!(after.mil, 1000);
    assert_eq!(after.adm, (before.adm + 7).min(1000));
    assert_eq!(after.dip, (before.dip + 7).min(1000));
}
