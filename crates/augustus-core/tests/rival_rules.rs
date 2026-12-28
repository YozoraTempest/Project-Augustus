// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Country, DiplomacyRules, DiplomacyState, EconomyRules, GameDate, InstitutionRules,
    LandConnection, ModifierKey, ModifierValue, Province, ProvinceKind, RivalRules, World,
};

fn date(year: i16) -> GameDate {
    GameDate::new(year, 11, 11).unwrap()
}

fn scenario() -> World {
    let countries = ["AAA", "BBB", "CCC", "DDD", "EEE", "FFF"];
    let ids = 1..=countries.len() as u32;
    let provinces = ids.clone().zip(countries).map(|(id, tag)| {
        let mut land = Province::new(ProvinceKind::Land);
        land.owner = Some(tag.into());
        land.controller = Some(tag.into());
        land.development.tax = Some(if tag == "FFF" { 100 } else { 3 });
        land.development.production = Some(2);
        land.development.manpower = Some(2);
        (id, land)
    });
    let states = ids.clone().zip(countries).map(|(id, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.monarch_power.dip = 60;
        country
    });
    let borders = (2..=6).map(|to| LandConnection {
        from: 1,
        to,
        distance: 1,
    });
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_historical_rival("AAA", "BBB");
    World::new(
        states,
        provinces.collect(),
        ids,
        [],
        common::military_rules(),
        borders,
    )
    .unwrap()
    .with_visibility_map(
        [],
        [("AAA".into(), vec![2, 3, 4, 6]), ("BBB".into(), vec![1])].into(),
    )
    .with_diplomacy(diplomacy)
    .with_diplomacy_rules(DiplomacyRules {
        rivals: RivalRules {
            slots: 1,
            change_years: 2,
            change_cost: 80,
            forced_end_years: 4,
            tech_threshold_permille: 100,
            tech_group_cost_permille: [("local".into(), 0), ("remote".into(), 101)].into(),
        },
        ..Default::default()
    })
    .with_institution_rules(
        InstitutionRules {
            technology_groups: [
                ("AAA".into(), "local".into()),
                ("DDD".into(), "remote".into()),
            ]
            .into(),
            ..Default::default()
        },
        date(1444),
    )
    .with_economy_rules(EconomyRules {
        base_modifiers: [(ModifierKey::RivalChangeCost, ModifierValue::Permille(-500))].into(),
        ..Default::default()
    })
}

#[test]
fn selection_quotes_apply_slot_lock_and_diplomatic_cost() {
    let mut world = scenario();
    let opening = date(1444);
    assert!(world.diplomacy().historical_rival("AAA", "BBB"));
    assert!(!world.diplomacy().rival("AAA", "BBB"));
    assert_eq!(world.rival_candidates("AAA", opening), ["BBB", "CCC"]);
    assert_eq!(world.quote_rival_change("AAA", "", "BBB", opening), Ok(0));
    world.change_rival("AAA", "", "BBB", opening).unwrap();
    assert!(world.quote_rival_change("AAA", "", "CCC", opening).is_err());
    assert!(world.change_rival("AAA", "BBB", "CCC", date(1445)).is_err());
    assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 60);
    assert_eq!(world.rival_lock_until("AAA", "BBB"), Some(date(1446)));
    assert_eq!(
        world.quote_rival_change("AAA", "BBB", "CCC", date(1446)),
        Ok(40)
    );
    world.change_rival("AAA", "BBB", "CCC", date(1446)).unwrap();
    assert!(world.diplomacy().historical_rival("AAA", "BBB"));
    assert!(!world.diplomacy().rival("AAA", "BBB"));
    assert!(world.change_rival("AAA", "CCC", "", date(1448)).is_err());
    assert!(world.diplomacy().rival("AAA", "CCC"));
    assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 20);
}

#[test]
fn wartime_selection_is_blocked_and_forced_end_only_bans_the_loser() {
    let mut world = scenario();
    let opening = date(1444);
    world.change_rival("AAA", "", "BBB", opening).unwrap();
    world.change_rival("BBB", "", "AAA", opening).unwrap();
    world.force_end_rivalry("AAA", "BBB", date(1445));
    assert!(world.diplomacy().rival("BBB", "AAA"));
    assert!(!world.diplomacy().rival("AAA", "BBB"));
    assert_eq!(
        world.diplomacy().rival_banned_until("AAA", "BBB"),
        Some(date(1449))
    );
    assert!(
        world
            .quote_rival_change("AAA", "", "BBB", date(1448))
            .is_err()
    );
    assert_eq!(
        world.quote_rival_change("AAA", "", "BBB", date(1449)),
        Ok(0)
    );
    world.declare_war("AAA", "FFF", date(1449)).unwrap();
    assert!(world.rival_candidates("AAA", date(1449)).is_empty());
    assert!(world.change_rival("AAA", "", "BBB", date(1449)).is_err());
}
