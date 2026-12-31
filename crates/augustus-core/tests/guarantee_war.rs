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

#[test]
fn declaration_reprices_the_attackers_live_stability_cost_before_spending() {
    use augustus_core::{
        ModifierKey, ModifierValue, Money,
        script::{ModifierDef, ScriptCatalog},
    };
    let date = GameDate::new(1450, 1, 1).unwrap();
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_claim("ATK", 2);
    for (extra, cb, nominal) in [
        (1, CasusBelli::Conquest { province: 2 }, 1),
        (2, CasusBelli::NoCb, 4),
        (-1, CasusBelli::NoCb, 1),
        (-4, CasusBelli::NoCb, 0),
        (0, CasusBelli::NoCb, 2),
    ] {
        let mut catalog = ScriptCatalog::default();
        let id = "border_policy";
        catalog.modifiers.insert(
            id.into(),
            ModifierDef {
                id: id.into(),
                values: [(
                    ModifierKey::StabilityCostToDeclareWar,
                    ModifierValue::Flat(Money::from(extra)),
                )]
                .into(),
                power_values: vec![],
                unsupported_keys: vec![],
                invalid_keys: vec![],
            },
        );
        let world = realm(&["ATK", "DEF"], diplomacy.clone()).with_script_catalog(catalog);
        let quote = |w: &World| {
            w.quote_declaration("ATK", "DEF", Some(cb), &[], date)
                .unwrap()
                .cost
        };
        let command = |expected| Command::DeclareWarQuoted {
            attacker: "ATK".into(),
            defender: "DEF".into(),
            cb,
            call_allies: vec![],
            expected,
        };
        let initial = quote(&world);
        let mut world =
            world.with_initial_country_modifiers([("ATK".into(), vec![(id.into(), None)])].into());
        let cost = quote(&world);
        assert_eq!(cost.stability_delta, -nominal.min(3));
        assert_eq!(cost.war_exhaustion_milli, nominal as u16 * 1000);
        assert_eq!(cost.aggressive_expansion_milli, i32::from(nominal) * 10000);
        if extra != 0 {
            assert!(world.execute(command(initial), date).is_err());
            assert!(!world.at_war("ATK", "DEF"));
        }
        world.execute(command(cost), date).unwrap();
        let attacker = world.country("ATK").unwrap();
        assert_eq!(attacker.stability, cost.stability_delta);
        assert_eq!(attacker.war_exhaustion_milli, cost.war_exhaustion_milli);
        assert_eq!(world.country("DEF").unwrap().stability, 0);
    }
}
