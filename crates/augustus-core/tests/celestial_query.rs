// SPDX-License-Identifier: GPL-3.0-only
mod common;
use augustus_core::{
    query::QueryRequest,
    script::{ScriptCatalog, TriggerExpr},
    sync::SeatSyncTarget,
    *,
};
use serde_json::json;

#[test]
fn celestial_observation_omits_orders_and_fog_hides_unknown_relationships() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut catalog = ScriptCatalog::default();
    let opening = &mut catalog.celestial_report.opening;
    opening.eligible = true;
    opening.candidate = Some("AAA".into());
    opening.as_of = Some(date);
    let rules = &mut catalog.celestial_rules;
    rules.enabled = true;
    rules.parameters.yearly_per_hundred_tributary_dev = Some(Money::from(12));
    rules.parameters.default_mandate = Some(Money::from(77));
    let decree = "proclaim_dynastic_name_decree";
    rules.decrees.push(CelestialDeclaration {
        id: decree.into(),
        cost: Some(Money::ONE),
        duration_days: Some(7),
        clauses: vec![CelestialClause::Modifier {
            scope: CelestialScope::Country,
            value: CelestialModifier::MonthlyMandate(Money::ONE),
        }],
        gaps: vec![],
        ai_gaps: vec![],
    });
    rules.parameters.strengthen_government_cost = Some(30);
    rules.parameters.strengthen_government_meritocracy = Some(Money::ONE);
    let flag = TriggerExpr::HasCountryFlag("private_unlock".into());
    for (id, gate) in [
        ("advanced", flag.clone()),
        ("ordinary", TriggerExpr::Not(Box::new(flag))),
    ] {
        let mut variant = rules.decrees[0].clone();
        variant.id = id.into();
        variant.clauses.push(CelestialClause::Potential(gate));
        rules.decrees.push(variant);
    }
    let reform: ReformDef =
        serde_json::from_value(json!({"id":"court","flags":{"has_meritocracy":true}})).unwrap();
    catalog
        .government_rules
        .reforms
        .insert("court".into(), reform);
    catalog.government_rules.governments.insert(
        "court".into(),
        GovernmentDef {
            id: "court".into(),
            basic_reform: Some("court".into()),
            ..Default::default()
        },
    );
    let mut countries = vec![];
    let mut land = std::collections::BTreeMap::new();
    for (id, tag) in [(1, "AAA"), (2, "BBB"), (3, "CCC")] {
        let mut c = Country::new(tag);
        c.capital = Some(id);
        c.monarch_power.mil = 7;
        if id == 1 {
            c.government = Some(GovernmentPublic {
                kind: "court".into(),
                base_rank: 1,
                slots: vec![],
                legacy: None,
            });
        }
        countries.push(c);
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.development.tax = Some(1);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        land.insert(id, p);
    }
    land.insert(4, land[&2].clone());
    let mut dip = DiplomacyState::default();
    assert!(dip.add_opening_tributary("AAA", "BBB"));
    let world = World::new(countries, land, 1..=4, [], common::military_rules(), [])
        .unwrap()
        .with_age_rules(common::age_rules(), date)
        .with_script_catalog(catalog)
        .with_government_history([("AAA".into(), GovernmentHistory::default())].into())
        .with_diplomacy(dip)
        .with_celestial_opening(date);
    let read = |seat, fog: &[u8]| {
        let reply = world.execute_query(
            &seat,
            fog,
            LedgerPolicy::Standard,
            date,
            &QueryRequest::Celestial,
        );
        serde_json::to_value(reply).unwrap()
    };
    let own = read(SeatSyncTarget::Country("AAA".into()), &[1; 5]);
    let incomplete = read(SeatSyncTarget::Country("AAA".into()), &[1; 4]);
    assert_eq!(own["Celestial"]["seat"], incomplete["Celestial"]["seat"]);
    assert!(own["Celestial"]["private"]["mandate_income"].is_object());
    let hidden_territory = &incomplete["Celestial"]["private"]["mandate_income"];
    let expected = world.quote_celestial_decree("AAA", decree, date).unwrap();
    assert_eq!(
        own["Celestial"]["private"]["decrees"][decree]["Ok"],
        json!(expected)
    );
    assert_eq!(
        own["Celestial"]["private"]["meritocracy"],
        json!(expected.meritocracy)
    );
    let offers = &own["Celestial"]["private"]["decrees"];
    assert!(
        offers.get("ordinary").is_some() && offers.get("advanced").is_none(),
        "{offers}"
    );
    assert!(!own.to_string().contains("private_unlock"));
    let observer = read(
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &[],
    );
    assert_eq!(observer["Celestial"]["seat"], own["Celestial"]["seat"]);
    assert!(observer["Celestial"].get("private").is_none(), "{observer}");
    assert!(
        read(SeatSyncTarget::Observer { focus: None }, &[])
            .get("Error")
            .is_some()
    );
    let third = |fog: &[u8]| read(SeatSyncTarget::Country("CCC".into()), fog);
    let hidden = third(&[0, 0, 1, 1]);
    assert_eq!(hidden["Celestial"]["seat"], "Unknown");
    let partial = third(&[0, 1, 0, 1]);
    assert!(partial["Celestial"].get("private").is_none());
    let held = &partial["Celestial"]["seat"]["Held"];
    assert_eq!(held["holder"], "AAA");
    assert_eq!(held["tributaries"], json!([]));
    assert!(!partial.to_string().contains("BBB"));
    assert_eq!(
        third(&[1; 4])["Celestial"]["seat"]["Held"]["tributaries"],
        json!(["BBB"])
    );

    // 月初结算后关系终止。即使当前没有朝贡国，旧账也可能含有隐藏领土。
    let mut settled = world;
    let mut sim = Simulation::new(date);
    settled
        .execute(
            Command::EnactCelestialDecree {
                country: "AAA".into(),
                expected: expected.clone(),
            },
            date,
        )
        .unwrap();
    let active = serde_json::to_value(settled.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[1; 5],
        LedgerPolicy::Standard,
        date,
        &QueryRequest::Celestial,
    ))
    .unwrap();
    assert_eq!(
        active["Celestial"]["seat"]["Held"]["decree"]["expires_on"],
        json!(expected.expires_on)
    );
    sim.advance_days(&mut settled, 20, None);
    let owner = |state: &World, fog: &[u8]| {
        serde_json::to_value(state.execute_query(
            &SeatSyncTarget::Country("AAA".into()),
            fog,
            LedgerPolicy::Standard,
            sim.clock().date(),
            &QueryRequest::Celestial,
        ))
        .unwrap()
    };
    let visible = owner(&settled, &[1; 5]);
    assert!(visible["Celestial"]["seat"]["Held"]["decree"].is_null());
    assert!(visible["Celestial"]["private"]["decrees"][decree]["Ok"].is_object());
    assert_eq!(
        active["Celestial"]["private"]["shortfall"],
        json!({"military_power":7,"cost":30})
    );
    let last = &visible["Celestial"]["private"]["mandate_income"]["last"];
    assert!(
        last["credited"].is_string() && !last["sources"].as_array().unwrap().is_empty(),
        "{visible}"
    );
    let ended = settled.with_diplomacy(DiplomacyState::default());
    let revised = owner(&ended, &[0, 1, 0, 0, 0]);
    let income = &revised["Celestial"]["private"]["mandate_income"];
    assert!(
        hidden_territory.is_null() && income["last"].is_null() && income["next"].is_object(),
        "partial={hidden_territory} ended={revised}"
    );
    assert_eq!(
        visible["Celestial"]["seat"]["Held"]["mandate"],
        revised["Celestial"]["seat"]["Held"]["mandate"]
    );
    assert_eq!(
        visible["Celestial"]["private"]["decrees"],
        revised["Celestial"]["private"]["decrees"]
    );
}
