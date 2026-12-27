// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    CasusBelli, Command, Country, DiplomacyRules, DiplomacyState, GameDate, Province, ProvinceKind,
    SubjectKind, SubjectTypeRules, WarSide, World,
};

fn realm(tags: &[&str], diplomacy: DiplomacyState) -> World {
    let ids = 1..=tags.len() as u32;
    let countries = ids.clone().zip(tags).map(|(id, &tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country
    });
    let provinces = ids.clone().zip(tags).map(|(id, &tag)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (id, province)
    });
    World::new(
        countries,
        provinces.collect(),
        ids,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
}

#[test]
fn only_direct_defensive_guarantees_join_the_quoted_and_committed_war() {
    let mut diplomacy = DiplomacyState::default();
    for (guarantor, protected) in [
        ("GUA", "DEF"),
        ("CHN", "GUA"),
        ("FRD", "ATK"),
        ("DEF", "REV"),
        ("ATK", "DEF"),
    ] {
        diplomacy.add_guarantee(guarantor, protected);
    }
    diplomacy.add_alliance("DEF", "ALY");
    diplomacy.add_subject("GUA", "SUB", SubjectKind::Vassal);
    let optional_subject = SubjectTypeRules {
        type_id: "optional_subject".into(),
        joins_overlords_wars: false,
        can_be_co_belligerented: true,
        ..Default::default()
    };
    diplomacy.add_subject_type_since("GUA", "OPT", &optional_subject, None);
    let mut world = realm(
        &[
            "ALY", "ATK", "CHN", "DEF", "FRD", "GUA", "OPT", "REV", "SUB",
        ],
        diplomacy,
    )
    .with_diplomacy_rules(DiplomacyRules {
        subject_types: [(optional_subject.type_id.clone(), optional_subject)].into(),
        ..Default::default()
    });
    let date = GameDate::new(1450, 1, 1).unwrap();
    let preview = world
        .quote_declaration("ATK", "DEF", Some(CasusBelli::NoCb), &[], date)
        .unwrap();
    assert_eq!(preview.war.leader(WarSide::Defender), "DEF");
    assert!(
        preview
            .war
            .attackers()
            .keys()
            .map(String::as_str)
            .eq(["ATK"])
    );
    assert!(
        preview
            .war
            .defenders()
            .keys()
            .map(String::as_str)
            .eq(["ALY", "DEF", "GUA", "SUB"])
    );
    world
        .execute(
            Command::DeclareWarQuoted {
                attacker: "ATK".into(),
                defender: "DEF".into(),
                cb: CasusBelli::NoCb,
                call_allies: vec![],
                expected: preview.cost,
            },
            date,
        )
        .unwrap();
    assert_eq!(world.war(preview.war.id()), Some(&preview.war));
}

#[test]
fn guarantor_with_a_truce_does_not_block_the_other_guarantor() {
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_guarantee("BLK", "DEF");
    diplomacy.add_guarantee("GUA", "DEF");
    let date = GameDate::new(1450, 1, 1).unwrap();
    let mut world = realm(&["ATK", "BLK", "DEF", "GUA"], diplomacy).with_opening_wars(
        vec![],
        vec![(
            "ATK".into(),
            "BLK".into(),
            GameDate::new(1451, 1, 1).unwrap(),
        )],
    );
    let id = world.declare_war("ATK", "DEF", date).unwrap();
    let war = world.war(id).unwrap();
    assert_eq!(war.side_of("GUA"), Some(WarSide::Defender));
    assert_eq!(war.side_of("BLK"), None);
}
