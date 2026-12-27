// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    CasusBelli, Command, Country, DiplomacyRules, DiplomacyState, GameDate, Province, ProvinceKind,
    SubjectKind, SubjectTargetPermissions, SubjectTypeRules, WarActionError, WarSide, World,
};

fn scenario() -> (World, GameDate) {
    let tags = ["AAA", "BBB", "CCC", "DDD", "EEE", "FFF", "GGG"];
    let ids = 1..=tags.len() as u32;
    let states = ids.clone().zip(tags).map(|(id, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country
    });
    let provinces = ids.clone().zip(tags).map(|(id, tag)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (id, province)
    });
    let permissions = SubjectTargetPermissions {
        same_overlord: ["regional".into()].into(),
        other_overlord: ["outer".into(), "remote".into()].into(),
        ..Default::default()
    };
    let regional = SubjectTypeRules {
        type_id: "regional".into(),
        can_fight: permissions.clone(),
        can_ally: permissions,
        ..Default::default()
    };
    let outer = SubjectTypeRules {
        type_id: "outer".into(),
        joins_overlords_wars: false,
        ..Default::default()
    };
    let tributary = SubjectTypeRules {
        type_id: "tributary_state".into(),
        joins_overlords_wars: false,
        ..Default::default()
    };
    let mut relations = DiplomacyState::default();
    relations.add_subject_type_since("AAA", "BBB", &regional, None);
    relations.add_subject_type_since("AAA", "CCC", &regional, None);
    relations.add_subject_type_since("DDD", "EEE", &outer, None);
    assert!(relations.add_opening_tributary("DDD", "FFF"));
    relations.add_subject("DDD", "GGG", SubjectKind::Vassal);
    let rules = DiplomacyRules {
        subject_types: [regional, outer, tributary]
            .into_iter()
            .map(|rule| (rule.type_id.clone(), rule))
            .collect(),
        ..Default::default()
    };
    let world = World::new(
        states,
        provinces.collect(),
        ids,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(relations)
    .with_diplomacy_rules(rules);
    (world, GameDate::new(1450, 1, 1).unwrap())
}

#[test]
fn trade_league_protects_its_members_without_becoming_an_offensive_alliance() {
    let (world, date) = scenario();
    let mut relations = DiplomacyState::default();
    assert!(relations.add_opening_trade_league_member("CCC", "BBB"));
    assert!(relations.add_opening_trade_league_member("CCC", "EEE"));
    let mut world = world.with_diplomacy(relations);
    assert!(world.declare_war("EEE", "BBB", date).is_err());
    let mut offensive = world.clone();
    offensive.declare_war("BBB", "AAA", date).unwrap();
    assert!(!offensive.at_war("CCC", "AAA"));
    assert!(!offensive.at_war("EEE", "AAA"));
    let id = world.declare_war("AAA", "BBB", date).unwrap();
    assert_eq!(world.war_leader(id, WarSide::Defender), Some("BBB"));
    assert!(world.at_war("CCC", "AAA"));
    assert!(world.at_war("EEE", "AAA"));
}

#[test]
fn subject_permissions_allow_only_declared_targets() {
    let (mut world, date) = scenario();
    assert!(world.subject_can_ally("BBB", "CCC"));
    assert!(world.subject_can_fight("BBB", "EEE"));
    assert!(!world.subject_can_ally("EEE", "BBB"));
    assert!(!world.subject_can_marry("BBB", "CCC"));
    assert!(!world.subject_can_rival("BBB", "CCC"));
    assert!(!world.subject_can_fight("GGG", "AAA"));
    assert!(!world.subject_can_fight("FFF", "AAA"));
    assert!(matches!(
        world.check_player_declaration("BBB", "DDD"),
        Err(WarActionError::SubjectRestricted)
    ));
    let preview = world
        .quote_declaration("BBB", "CCC", Some(CasusBelli::NoCb), &[], date)
        .unwrap();
    assert_eq!(preview.war.leader(WarSide::Defender), "CCC");
    world
        .execute(
            Command::DeclareWarQuoted {
                attacker: "BBB".into(),
                defender: "CCC".into(),
                cb: CasusBelli::NoCb,
                call_allies: vec![],
                expected: preview.cost,
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world.war_between("BBB", "CCC").unwrap().side_of("AAA"),
        None
    );
}

#[test]
fn overlord_war_joins_only_permitted_subjects() {
    let (mut world, date) = scenario();
    let id = world.declare_war("DDD", "AAA", date).unwrap();
    let war = world.war(id).unwrap();
    assert_eq!(war.side_of("GGG"), Some(WarSide::Attacker));
    assert_eq!(war.side_of("BBB"), Some(WarSide::Defender));
    assert_eq!(war.side_of("EEE"), None);
    assert_eq!(war.side_of("FFF"), None);
}
