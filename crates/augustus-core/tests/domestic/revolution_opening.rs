// SPDX-License-Identifier: GPL-3.0-only

use crate::common;

use std::collections::BTreeSet;

use augustus_core::{
    CelestialBlock, Command, Country, GameDate, GovernmentDef, GovernmentHistoryOp, LedgerPolicy,
    Money, Province, ProvinceKind, ReformDef, ReformTier, SavedGame, Simulation, World,
    query::{QueryRequest, QueryResponse},
    replay_government_history,
    revolution_types::{MilliPoints, Progress, RevolutionRules},
    script::{DecisionDef, EffectStmt, ScriptCatalog, TriggerExpr},
    sync::SeatSyncTarget,
};

fn day(year: i16, month: u8, day: u8) -> GameDate {
    GameDate::new(year, month, day).unwrap()
}

fn opening(kind: &str, reform: &str, at: GameDate, emperor: bool) -> World {
    let mut catalog = ScriptCatalog::default();
    for (kind, reforms) in [
        ("republic", &["assembly"][..]),
        ("monarchy", &["empire", "restored_crown"][..]),
    ] {
        for &id in reforms {
            let revolutionary = id != "restored_crown";
            let reform: ReformDef = serde_json::from_value(serde_json::json!({
                "id": id,
                "flags": {
                    "revolutionary": revolutionary,
                    "uses_revolutionary_zeal": revolutionary,
                }
            }))
            .unwrap();
            catalog.government_rules.reforms.insert(id.into(), reform);
        }
        catalog.government_rules.governments.insert(
            kind.into(),
            GovernmentDef {
                id: kind.into(),
                tiers: vec![ReformTier {
                    name: "constitution".into(),
                    reforms: reforms.iter().map(|&id| id.into()).collect(),
                }],
                reform_tiers: reforms.iter().map(|&id| (id.into(), 0)).collect(),
                ..Default::default()
            },
        );
    }
    catalog.decisions.insert(
        "restore_crown".into(),
        DecisionDef {
            id: "restore_crown".into(),
            title_key: "restore_crown".into(),
            desc_key: "restore_crown".into(),
            major: false,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            effect: vec![EffectStmt::AddGovernmentReform("restored_crown".into())],
            ai_will_do: Default::default(),
        },
    );
    if emperor {
        catalog.enabled_dlcs.insert("Emperor".into());
        catalog
            .celestial_rules
            .parameters
            .strengthen_government_cost = Some(37);
    }
    let replay = replay_government_history(
        &catalog.government_rules,
        &[
            GovernmentHistoryOp::SetGovernment(kind.into()),
            GovernmentHistoryOp::AddReform(reform.into()),
        ],
    );
    assert!(replay.issues.is_empty(), "{:?}", replay.issues);

    let mut france = Country::new("FRA");
    france.government = replay.government;
    france.capital = Some(1);
    france.monarch_power.mil = 51;
    france.monarch_power.dip = 100;
    let mut land = Province::new(ProvinceKind::Land);
    land.owner = Some("FRA".into());
    land.controller = land.owner.clone();
    land.development.tax = Some(1);
    land.development.production = Some(1);
    land.development.manpower = Some(1);
    let mut neighbor = Country::new("NBR");
    neighbor.capital = Some(2);
    let mut occupied = land.clone();
    occupied.owner = Some("NBR".into());
    occupied.controller = occupied.owner.clone();
    occupied.development.tax = Some(7);
    let mut world = World::new(
        [france, neighbor],
        [(1, land), (2, occupied.clone()), (3, occupied)].into(),
        [1, 2, 3],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_script_catalog(catalog)
    .with_government_history([("FRA".into(), replay.history.unwrap())].into())
    .with_age_rules(common::age_rules(), at);
    if emperor {
        world = world.with_revolution(
            RevolutionRules {
                spread_slots: 1,
                daily_spread: MilliPoints::ONE,
                embrace_min_spread: Progress::COMPLETE,
                embrace_min_development: 1,
                zeal_per_spread_development: MilliPoints(0),
                zeal_per_strengthening: MilliPoints(3250),
                zeal_per_lost_war: MilliPoints(0),
                zeal_per_wartime_rebel_development: MilliPoints(0),
                zeal_per_rebel_development: MilliPoints(0),
                claim_min_zeal: MilliPoints(1),
                claim_cooldown_months: 1,
            },
            Default::default(),
            1,
        );
    }
    world
}

#[test]
fn revolutionary_government_quotes_zeal_only_to_its_controller() {
    let date = day(1792, 9, 21);
    let mut world = opening("republic", "assembly", date, true);
    let read = |world: &World, seat: SeatSyncTarget, humans: &[&str]| {
        let QueryResponse::Celestial(view) = world.execute_query_with_humans(
            &seat,
            &[1; 2],
            LedgerPolicy::Standard,
            date,
            Some(humans),
            &QueryRequest::Celestial,
        ) else {
            panic!("expected a government view");
        };
        view.private
    };
    let country = SeatSyncTarget::Country("FRA".into());
    let observer = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    assert!(read(&world, observer, &["FRA"]).is_none());
    assert!(read(&world, country.clone(), &["BBB"]).is_none());
    let offer = read(&world, country.clone(), &["FRA"]).unwrap();
    assert!(offer.meritocracy.is_none() && offer.decrees.is_empty() && offer.reforms.is_empty());
    assert_eq!(offer.revolutionary_zeal, Some(MilliPoints(0)));
    let expected = offer.strengthen.unwrap();
    assert_eq!((expected.cost, expected.gain), (37, Money::new(325, 2)));
    world
        .execute(
            Command::StrengthenRevolutionaryZeal {
                country: "FRA".into(),
                expected,
            },
            date,
        )
        .unwrap();
    let paid = read(&world, country, &["FRA"]).unwrap();
    assert_eq!(paid.revolutionary_zeal, Some(MilliPoints(3250)));
    assert_eq!(
        paid.strengthen,
        Err(CelestialBlock::InsufficientMilitaryPower)
    );
    let shortfall = paid.shortfall.unwrap();
    assert_eq!((shortfall.military_power, shortfall.cost), (14, 37));
}

#[test]
fn explicit_opening_target_requires_a_revolutionary_government() {
    let declared = BTreeSet::from(["AAA".into(), "FRA".into()]);
    for emperor in [false, true] {
        for (kind, reform, date, target) in [
            ("republic", "assembly", day(1792, 9, 21), true),
            ("monarchy", "empire", day(1804, 5, 18), true),
            ("monarchy", "restored_crown", day(1814, 4, 11), false),
        ] {
            let mut world = opening(kind, reform, date, emperor);
            world.install_opening_revolution_target(&BTreeSet::new(), date);
            assert!(world.revolution_target().is_none());

            world.install_opening_revolution_target(&declared, date);
            assert_eq!(world.is_revolution_target("FRA"), target);
            assert_eq!(world.uses_revolutionary_zeal("FRA"), emperor && target);
            let history = world.capture_revolution();
            assert_eq!(history.target.last_change(), target.then_some(date));
            assert!(history.center.first_revolution_date().is_none());
            assert_eq!(world.revolution_progress(1), Progress::ZERO);
        }
    }
}

#[test]
fn restored_save_uses_saved_target_instead_of_the_opening_declaration() {
    let date = day(1804, 5, 18);
    for emperor in [false, true] {
        let mut content = opening("monarchy", "empire", date, emperor);
        content.install_opening_revolution_target(&BTreeSet::from(["FRA".into()]), date);
        let simulation = Simulation::new(date);
        let mut loaded = SavedGame::capture(&content, &simulation, "FRA")
            .restore(&content)
            .unwrap()
            .world;
        assert!(loaded.is_revolution_target("FRA"));

        loaded
            .execute(
                Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: "restore_crown".into(),
                },
                date,
            )
            .unwrap();
        assert!(!loaded.is_revolution_target("FRA"));
        let restored = SavedGame::capture(&loaded, &simulation, "FRA")
            .restore(&content)
            .unwrap()
            .world;
        assert!(restored.revolution_target().is_none());
    }
}

#[test]
fn age_overview_keeps_zeal_private_and_returns_to_absolutism_after_restoration() {
    let date = day(1804, 5, 18);
    let mut ages = common::age_rules();
    ages.base_max_absolutism = 75;
    ages.definitions[0]
        .absolutism_actions
        .insert(augustus_core::AbsolutismAction::Stability, 1);
    let mut world = opening("monarchy", "empire", date, true).with_age_rules(ages, date);
    let read = |world: &World, seat: &SeatSyncTarget| {
        let QueryResponse::AgesOverview(view) = world.execute_query(
            seat,
            &[1; 2],
            LedgerPolicy::Limited,
            date,
            &QueryRequest::AgesOverview,
        ) else {
            panic!("expected age overview");
        };
        view
    };
    let owner = SeatSyncTarget::Country("FRA".into());
    let observer = SeatSyncTarget::Observer {
        focus: Some("FRA".into()),
    };
    world
        .add_revolutionary_zeal("FRA", MilliPoints(3250))
        .unwrap();
    let age = read(&world, &owner);
    assert!(!age.absolutism_active);
    assert_eq!((age.absolutism_milli, age.max_absolutism), (0, 0));
    assert_eq!(
        age.revolutionary_zeal,
        Some((MilliPoints(3250), MilliPoints(50_000)))
    );
    assert!(read(&world, &observer).revolutionary_zeal.is_none());

    world
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "restore_crown".into(),
            },
            date,
        )
        .unwrap();
    let restored = read(&world, &owner);
    assert!(restored.absolutism_active && restored.revolutionary_zeal.is_none());
    assert_eq!(restored.max_absolutism, 75);
}

#[test]
fn revolution_discounts_unjustified_land_until_the_target_is_removed() {
    use augustus_core::{
        CasusBelli, DiplomacyRules, DiplomacyState, ModifierKey, ModifierValue, OpeningWarSpec,
        PeaceRules,
    };
    let date = day(1804, 5, 18);
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_claim("FRA", 2);
    for (rate, cost) in [(0, 27), (-500, 13), (-1000, 0), (250, 33)] {
        let mut content = opening("monarchy", "empire", date, true)
            .with_diplomacy_rules(DiplomacyRules {
                peace: PeaceRules {
                    non_goal_power_permille: 3000,
                    ..Default::default()
                },
                ..Default::default()
            })
            .with_diplomacy(diplomacy.clone())
            .with_revolution_modifiers(
                vec![(
                    ModifierKey::UnjustifiedDemands,
                    ModifierValue::Permille(rate),
                )],
                vec![],
                MilliPoints(0),
                0,
            )
            .with_opening_wars(
                vec![OpeningWarSpec {
                    started_on: date,
                    casus_belli: CasusBelli::Conquest { province: 2 },
                    attackers: vec![("FRA".into(), date)],
                    defenders: vec![("NBR".into(), date)],
                }],
                vec![],
            );
        let quote = |w: &World| w.quote_peace("FRA", "NBR", &[2, 3], date).unwrap();
        assert_eq!(quote(&content).diplomatic_power, 27);
        content.install_opening_revolution_target(&BTreeSet::from(["FRA".into()]), date);
        let simulation = Simulation::new(date);
        let mut loaded = SavedGame::capture(&content, &simulation, "FRA")
            .restore(&content)
            .unwrap()
            .world;
        let price = quote(&loaded);
        assert_eq!(price.diplomatic_power, cost);
        assert_eq!(price.demands[0].diplomatic_power, 0);
        assert_eq!(price.demands[1].diplomatic_power, cost);
        loaded
            .execute(
                Command::EnactDecision {
                    country: "FRA".into(),
                    decision_id: "restore_crown".into(),
                },
                date,
            )
            .unwrap();
        assert_eq!(quote(&loaded).diplomatic_power, 27);
    }
}
