// SPDX-License-Identifier: GPL-3.0-only
use crate::common;
use augustus_core::{
    query::QueryRequest,
    script::{ScriptCatalog, TriggerExpr},
    sync::SeatSyncTarget,
    *,
};
use serde_json::json;

#[test]
fn strengthening_follows_the_controlled_government_and_rejects_equal_balance_swaps() {
    use StrengthenResource::*;
    let date = GameDate::new(1444, 11, 11).unwrap();
    let opening = |kind: &str| {
        let mut catalog = ScriptCatalog::default();
        let p = &mut catalog.celestial_rules.parameters;
        p.strengthen_government_cost = Some(17);
        p.strengthen_government_legitimacy = Some(7.into());
        p.strengthen_government_republican_tradition = Some(7.into());
        p.strengthen_government_devotion = Some(Money::new(125, 2));
        p.strengthen_government_horde_unity = Some(11.into());
        catalog.government_rules.governments.insert(
            kind.into(),
            GovernmentDef {
                id: kind.into(),
                basic_reform: (kind == "tribal").then(|| "steppe_horde".into()),
                ..Default::default()
            },
        );
        let mut country = Country::new("AAA");
        country.capital = Some(1);
        country.monarch_power.mil = 21;
        country.legitimacy_milli = 95_500;
        country.government = Some(GovernmentPublic {
            kind: kind.into(),
            base_rank: 1,
            slots: vec![],
            legacy: None,
        });
        let mut row = json!(country);
        row["government_balances"] = json!([[95500, 0], [67000, 0], [42000, 0]]);
        let country: Country = serde_json::from_value(row).unwrap();
        let mut land = Province::new(ProvinceKind::Land);
        land.owner = Some("AAA".into());
        land.controller = land.owner.clone();
        land.development.tax = Some(1);
        land.development.production = Some(1);
        land.development.manpower = Some(1);
        World::new(
            [country],
            [(1, land)].into(),
            [1],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_script_catalog(catalog)
    };
    let mut monarchy = opening("monarchy");
    let read = |world: &World, seat| {
        let query::QueryResponse::Celestial(view) = world.execute_query(
            &seat,
            &[1; 2],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::Celestial,
        ) else {
            panic!("missing government view");
        };
        view.private
    };
    let seat = SeatSyncTarget::Country("AAA".into());
    assert!(
        read(
            &monarchy,
            SeatSyncTarget::Observer {
                focus: Some("AAA".into())
            }
        )
        .is_none()
    );
    let quote = read(&monarchy, seat.clone()).unwrap().strengthen.unwrap();
    assert_eq!(
        (quote.resource, quote.gain),
        (Legitimacy, Money::new(45, 1))
    );
    let order = |expected| Command::StrengthenGovernment {
        country: "AAA".into(),
        expected,
    };
    let mut republic = opening("republic")
        .with_government_history([("AAA".into(), GovernmentHistory::default())].into());
    assert_eq!(
        republic.execute(order(quote.clone()), date),
        Err(CommandError::Celestial(CelestialBlock::StaleQuote))
    );
    let frame = |humans| sync::SeatFrame {
        date,
        humans,
        events: &[],
    };
    let (observer, _) = republic.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &[0, 2],
        frame(&["AAA"]),
    );
    assert!(observer.initial.own.unwrap().government_balances.is_none());
    let (base, mut cursor) = republic.extract_seat_baseline(seat.clone(), &[0, 2], frame(&["AAA"]));
    let mut shadow = republic.clone();
    shadow
        .apply_authoritative_baseline(&republic, &base)
        .unwrap();
    assert_eq!(shadow.active_government_balance("AAA").unwrap().1, 95_500);
    let delegated = republic.extract_seat_delta(&mut cursor, frame(&[]), &Default::default(), None);
    shadow
        .apply_authoritative_patch(&republic, &delegated)
        .unwrap();
    assert_eq!(delegated.own.unwrap().government_balances, Some(None));
    let resumed =
        republic.extract_seat_delta(&mut cursor, frame(&["AAA"]), &Default::default(), None);
    shadow
        .apply_authoritative_patch(&republic, &resumed)
        .unwrap();
    assert_eq!(shadow.active_government_balance("AAA").unwrap().1, 95_500);
    monarchy.execute(order(quote), date).unwrap();
    assert_eq!(monarchy.country("AAA").unwrap().legitimacy_milli, 100_000);
    assert_eq!(
        monarchy.quote_strengthen_government("AAA", date),
        Err(CelestialBlock::FullGovernmentResource(Legitimacy))
    );
    for (mut world, resource, after) in [
        (republic, RepublicanTradition, 100_000),
        (opening("theocracy"), Devotion, 68_250),
        (opening("tribal"), HordeUnity, 53_000),
    ] {
        let quote = world.quote_strengthen_government("AAA", date).unwrap();
        assert_eq!(quote.resource, resource);
        world.execute(order(quote), date).unwrap();
        assert_eq!(world.active_government_balance("AAA").unwrap().1, after);
        let country = world.country("AAA").unwrap();
        assert_eq!(
            (country.legitimacy_milli, country.monarch_power.mil),
            (95_500, 4)
        );
        if resource == RepublicanTradition {
            let delta =
                world.extract_seat_delta(&mut cursor, frame(&["AAA"]), world.change_log(), None);
            shadow.take_change_log();
            shadow.apply_authoritative_patch(&world, &delta).unwrap();
            assert!(shadow.change_log().domains.contains(
                DirtyDomains::GOVERNMENT | DirtyDomains::CELESTIAL | DirtyDomains::MONARCH_PWR
            ));
            assert_eq!(shadow.active_government_balance("AAA").unwrap().1, after);
            assert_eq!(shadow.country("AAA").unwrap().monarch_power.mil, 4);
        } else if resource == Devotion {
            let shortfall = read(&world, seat.clone()).unwrap().shortfall.unwrap();
            assert_eq!((shortfall.military_power, shortfall.cost), (4, 17));
        }
    }
}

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
