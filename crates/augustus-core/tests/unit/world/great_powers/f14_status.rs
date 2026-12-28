// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    Country, Development, GameDate, InstitutionDef, InstitutionOrigin, ModifierKey, ModifierValue,
    Money, Province, ProvinceKind, SubjectKind, TechnologyLevel, TechnologyRules, World,
    query::{LedgerPolicy, QueryRequest, QueryResponse, great_powers::Field},
    revolution_types::GreatPowerRules,
    script::TriggerExpr,
    sync::SeatSyncTarget,
    world::trade::test_fixtures::military_rules,
};

#[test]
fn embracing_institution_displaces_leader_until_return_or_five_year_expiry() {
    let date = GameDate::new(1500, 3, 4).unwrap();
    let expiry = GameDate::new(1505, 3, 4).unwrap();
    let mut a = Country::new("AAA");
    a.adm_tech = Some(0);
    a.finances.refund(Money::from(100));
    let land = |tag: &str, tax| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.development = Development {
            tax: Some(tax),
            production: Some(1),
            manpower: Some(1),
        };
        p
    };
    let mut w = World::new(
        [a, Country::new("BBB"), Country::new("CCC")],
        [
            (1, land("AAA", 98)),
            (2, land("BBB", 88)),
            (3, land("CCC", 19)),
        ]
        .into(),
        1..=3,
        [],
        military_rules(),
        [],
    )
    .unwrap();
    let level = TechnologyLevel {
        year: 1500,
        idea_slots: 0,
        colonial_range: 0,
        modifiers: Default::default(),
        expects_institution: [("print".into(), Money::new(25, 2))].into(),
    };
    let mut tech = TechnologyRules::default();
    tech.levels[0] = vec![level.clone(), level];
    w = w.with_technology_rules(tech);
    w.institution_rules.definitions.push(InstitutionDef {
        id: "print".into(),
        historical_start_year: 1475,
        historical_start_province: Some(1),
        trade_company_efficiency: None,
        bonus: vec![],
        history_trigger: TriggerExpr::Always(false),
        can_start: TriggerExpr::Always(true),
        can_embrace: TriggerExpr::Always(true),
        spread_rules: vec![],
    });
    w.institutions.origins.insert(
        "print".into(),
        InstitutionOrigin {
            province: 1,
            date: GameDate::new(1475, 1, 1).unwrap(),
        },
    );
    w.institutions
        .province_progress
        .insert(1, [("print".into(), 100_000)].into());
    w = w.with_great_powers(
        GreatPowerRules {
            seats: 1,
            ..Default::default()
        },
        vec![(
            ModifierKey::MaxAbsolutism,
            ModifierValue::Flat(Money::from(5)),
        )],
        date,
    );
    let bonus = |w: &World| w.country_flat("BBB", ModifierKey::MaxAbsolutism);
    assert_eq!(w.great_power_rank("BBB"), Some(1));
    assert_eq!(
        w.great_powers
            .standings
            .score("AAA")
            .unwrap()
            .rounded_score(),
        80
    );
    w.embrace_institution("AAA", "print".into(), date).unwrap();
    assert_eq!(w.great_power_rank("AAA"), Some(1));
    assert_eq!(w.great_power_rank("BBB"), None);
    assert_eq!(bonus(&w), Money::from(5));
    assert_eq!(w.great_power_expiry("BBB"), Some(expiry));
    let envelope = crate::SaveEnvelope {
        schema_version: crate::SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: String::new(),
        opening_date: date,
        rules_selection: Default::default(),
        debug_tainted: false,
        game: crate::SavedGame::capture(&w, &crate::Simulation::new(date), "AAA"),
    };
    let bytes = crate::SaveCodec::encode_json(&envelope).unwrap();
    assert!(crate::SaveCodec::decode_current_json(&bytes).is_ok());
    let mut old: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    old["game"]["great_powers"] = serde_json::json!({});
    assert!(crate::SaveCodec::decode_current_json(&serde_json::to_vec(&old).unwrap()).is_err());
    let history = w.capture_great_powers();
    w.restore_great_powers(date, history).unwrap();
    let mut returned = w.clone();
    let mut ties = returned.diplomacy().clone();
    ties.add_subject("BBB", "CCC", SubjectKind::Vassal);
    returned = returned.with_diplomacy(ties);
    assert_eq!(returned.great_power_rank("BBB"), Some(1));
    assert_eq!(
        returned
            .great_powers
            .standings
            .score("BBB")
            .unwrap()
            .numerator(),
        100_500
    );
    returned.tick_great_powers(expiry);
    assert_eq!(bonus(&returned), Money::from(5));
    w.tick_great_powers(expiry.previous_day().unwrap());
    assert_eq!(bonus(&w), Money::from(5));
    let query =
        |target, req| w.execute_query(&target, &[0, 2, 0, 0], LedgerPolicy::Limited, date, &req);
    let seat = SeatSyncTarget::Country("AAA".into());
    let QueryResponse::GreatPowersPage(page) = query(
        seat.clone(),
        QueryRequest::GreatPowersPage {
            offset: 0,
            limit: 8,
        },
    ) else {
        panic!()
    };
    assert_eq!(page.visible_count, 1);
    assert_eq!(page.rows[0].country.tag, "AAA");
    assert_eq!(page.rows[0].rank, Field::Hidden);
    assert!(matches!(
        query(seat, QueryRequest::OwnGreatPower),
        QueryResponse::OwnGreatPower(_)
    ));
    assert!(matches!(
        query(
            SeatSyncTarget::Observer {
                focus: Some("AAA".into())
            },
            QueryRequest::OwnGreatPower
        ),
        QueryResponse::Error(_)
    ));
    w.tick_great_powers(expiry);
    assert_eq!(w.is_great_power("BBB"), Some(false));
    assert_eq!(bonus(&w), Money::ZERO);
}
