// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Country, Development, DiplomacyRules, DiplomacyState, GameDate, LibertyRules, Money, Province,
    ProvinceKind, SubjectTypeRules, SubjectUpgradeRules, World,
};

fn subject_type(id: &str, class: i32) -> SubjectTypeRules {
    SubjectTypeRules {
        type_id: id.into(),
        relative_power_class: class,
        pays_overlord: Money::ONE,
        ..Default::default()
    }
}

fn opening(
    members: &[(&str, u32, u32)],
    diplomacy: DiplomacyState,
    rules: DiplomacyRules,
) -> World {
    let provinces = members.iter().map(|&(tag, id, development)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = province.owner.clone();
        province.cores.insert(tag.into());
        province.development = Development {
            tax: Some(development - 2),
            production: Some(1),
            manpower: Some(1),
        };
        (id, province)
    });
    let countries = members.iter().map(|&(tag, id, _)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.dip_tech = Some(if id == 1 { 3 } else { 5 });
        if id == 1 {
            country.war_exhaustion_milli = 4_000;
            country.prestige_milli = -3_000;
        }
        country
    });
    let mut military = common::military_rules();
    military.base_land_forcelimit = Money::ZERO;
    military.development_land_forcelimit = Money::ONE;
    military.starting_army_size = Money::ONE;
    World::new(
        countries,
        provinces.collect(),
        members.iter().map(|&(_, id, _)| id),
        [],
        military,
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_diplomacy_rules(rules)
}

#[test]
fn relative_power_classes_agree_in_liberty_desire_and_subject_payments() {
    let mut diplomacy = DiplomacyState::default();
    let mut rules = DiplomacyRules {
        liberty: LibertyRules {
            relative_power: Money::from(90),
            positive_opinion: Money::ZERO,
            ..Default::default()
        },
        ..Default::default()
    };
    for (tag, id, class) in [
        ("BBB", "cohort_one", 2),
        ("CCC", "cohort_two", 2),
        ("DDD", "solo", 1),
        ("EEE", "no_power", 0),
    ] {
        let kind = subject_type(id, class);
        diplomacy.add_subject_type_since("AAA", tag, &kind, None);
        rules.subject_types.insert(id.into(), kind);
    }
    let mut world = opening(
        &[
            ("AAA", 1, 20),
            ("BBB", 2, 4),
            ("CCC", 3, 8),
            ("DDD", 4, 6),
            ("EEE", 5, 12),
        ],
        diplomacy,
        rules,
    );
    world.spawn_starting_armies();

    assert_eq!(world.liberty_desire("AAA"), None);
    for (tag, desire, pays) in [
        ("BBB", 54, false),
        ("CCC", 54, false),
        ("DDD", 27, true),
        ("EEE", 0, true),
    ] {
        assert_eq!(world.liberty_desire(tag), Some(desire), "{tag}");
        let budget = world.country_monthly_budget(tag).unwrap();
        assert!(budget.tax > Money::ZERO, "{tag}");
        assert_eq!(budget.vassal_fee > Money::ZERO, pays, "{tag}");
    }
}

#[test]
fn liberty_desire_uses_exact_subject_rules_and_active_upgrades() {
    let kind = SubjectTypeRules {
        base_liberty_desire: Money::from(20),
        liberty_desire_development_ratio: Money::new(15, 1),
        liberty_desire_negative_prestige: Money::from(2),
        ..subject_type("river_ward", 0)
    };
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject_type_since("AAA", "BBB", &kind, None);
    diplomacy.add_historical_friend("BBB", "AAA");
    let rules = DiplomacyRules {
        liberty: LibertyRules {
            positive_opinion: Money::new(-2, 1),
            historical_friend: Money::from(-7),
            diplomatic_technology: Money::from(3),
            war_exhaustion: Money::from(2),
            ..Default::default()
        },
        subject_types: [(kind.type_id.clone(), kind)].into(),
        subject_upgrades: [(
            "compact".into(),
            SubjectUpgradeRules {
                liberty_desire_subject: Money::from(-9),
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    };
    let mut world = opening(&[("AAA", 1, 20), ("BBB", 2, 8)], diplomacy, rules);
    let day = GameDate::new(1444, 11, 11).unwrap();
    assert_eq!(world.liberty_desire("BBB"), Some(30));
    world
        .apply_subject_upgrade("AAA", "BBB", "compact", day, None, None)
        .unwrap();
    assert_eq!(world.liberty_desire("BBB"), Some(21));
}
