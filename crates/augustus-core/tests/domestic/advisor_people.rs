// SPDX-License-Identifier: GPL-3.0-only

use crate::common;

use augustus_core::{
    AdvisorRules, AdvisorType, Command, Country, EconomyRules, GameDate, LedgerPolicy, ModifierKey,
    ModifierValue, MonarchPowerKind, Money, Province, ProvinceKind, QueryRequest, QueryResponse,
    ReligionRules, SavedGame, Simulation, World, script::ScriptCatalog, sync::SeatSyncTarget,
};

fn advisor_world(opening: GameDate, base: Money) -> World {
    let mut country = Country::new("AAA");
    country.capital = Some(7);
    country.primary_culture = Some("coast".into());
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = province.owner.clone();
    province.cores.insert("AAA".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    province.culture = Some("coast".into());
    province.religion = Some("sun".into());
    World::new(
        [country],
        [(7, province)].into(),
        [7],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(ReligionRules {
        faiths: [("sun".into(), Default::default())].into(),
        ..Default::default()
    })
    .with_age_rules(common::age_rules(), opening)
    .with_economy_rules(EconomyRules {
        base_modifiers: [(ModifierKey::AdvisorPool, ModifierValue::Flat(Money::TWO))].into(),
        min_loan_size: Money::from(200),
        ..Default::default()
    })
    .with_advisors(
        AdvisorRules {
            opening,
            start_year: 1500,
            base,
            yearly: Money::ZERO,
            discount: Money::ONE,
            max_skill: 3,
            types: [(
                "scribe".into(),
                AdvisorType {
                    power: MonarchPowerKind::Adm,
                    generate: true,
                    modifiers: [(ModifierKey::GlobalUnrest, ModifierValue::Flat(-Money::ONE))]
                        .into(),
                },
            )]
            .into(),
        },
        vec![],
    )
    .with_advisor_generation(
        40..=40,
        30,
        1,
        0,
        [("AAA".into(), [vec![], vec![], vec!["Vale".into()]])].into(),
        [("coast".into(), [vec!["Ivo".into()], vec![], vec![]])].into(),
    )
}

fn offers(world: &World, date: GameDate) -> Vec<augustus_core::AdvisorQuote> {
    let QueryResponse::Advisors(rows) = world.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &QueryRequest::Advisors,
    ) else {
        panic!("missing offers")
    };
    rows
}

#[test]
fn hired_advisor_keeps_birthplace_and_name_across_reload_then_yields_to_a_new_generation() {
    let opening = GameDate::new(1500, 1, 1).unwrap();
    let world = advisor_world(opening, Money::ZERO);
    let quote = |world: &World, date| offers(world, date).remove(0);
    let first = quote(&world, opening);
    assert!(!first.retirement_enabled);
    assert_eq!(first.name.as_deref(), Some("Ivo Vale"));
    assert_eq!((first.location, first.age), (7, 40));
    assert_eq!((&*first.culture, &*first.religion), ("coast", "sun"));
    let mut hired = world.clone();
    let hire = |expected| Command::HireAdvisor {
        country: "AAA".into(),
        expected,
    };
    let mut forged = first.clone();
    forged.modifiers.clear();
    assert!(hired.execute(hire(forged), opening).is_err());
    hired.execute(hire(first.clone()), opening).unwrap();
    let restored = SavedGame::capture(&hired, &Simulation::new(opening), "AAA")
        .restore(&world)
        .unwrap();
    assert_eq!(quote(&restored.world, opening), quote(&hired, opening));
    let later = opening.checked_add_months(24).unwrap();
    assert_ne!(quote(&world, later).id, first.id);
}

#[test]
fn retirement_leaves_the_promoted_incumbent_and_refills_only_next_month_after_reload() {
    let date = GameDate::new(1500, 1, 28).unwrap();
    let base = advisor_world(date, Money::ONE).with_advisor_promotion(Some(7.into()));
    let mut catalog = ScriptCatalog::default();
    catalog.enabled_dlcs.insert("The Cossacks".into());
    catalog.enabled_dlcs.insert("Cradle of Civilization".into());
    let opening = base.with_script_catalog(catalog);
    let mut world = opening.clone();
    let cash = |w: &World| w.country("AAA").unwrap().finances.treasury();
    assert!(!offers(&world, date)[0].can_retire);
    world.take_loan("AAA", date).unwrap();
    let hire = Command::HireAdvisor {
        country: "AAA".into(),
        expected: offers(&world, date).remove(0),
    };
    world.execute(hire, date).unwrap();
    let hired = offers(&world, date).remove(0);
    assert_eq!(hired.promotion_cost, Some(7.into()));
    let promote = || Command::PromoteAdvisor {
        country: "AAA".into(),
        expected: hired.clone(),
    };
    let adm = world.monthly_monarch_power("AAA").unwrap()[0];
    let before = cash(&world);
    world.execute(promote(), date).unwrap();
    assert!(world.execute(promote(), date).is_err());
    assert_eq!(before - cash(&world), Money::from(7));
    let candidate = offers(&world, date).remove(1);
    assert!(candidate.can_retire && !candidate.can_hire);
    let retire = || Command::RemoveAdvisorCandidate {
        country: "AAA".into(),
        expected: candidate.clone(),
    };
    let before = cash(&world);
    world.execute(retire(), date).unwrap();
    assert!(world.execute(retire(), date).is_err());
    assert_eq!(before - cash(&world), candidate.hiring);
    let saved = SavedGame::capture(&world, &Simulation::new(date), "AAA");
    let bytes = serde_json::to_vec(&saved).unwrap();
    let saved: SavedGame = serde_json::from_slice(&bytes).unwrap();
    let restored = saved.restore(&opening).unwrap().world;
    let rows = offers(&restored, date);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].id, rows[0].skill), (hired.id, 2));
    assert_eq!(restored.monthly_monarch_power("AAA").unwrap()[0], adm + 1);
    assert_eq!(
        restored
            .country_monthly_budget("AAA")
            .unwrap()
            .advisor_salaries,
        Money::from(4)
    );
    let next = offers(&restored, GameDate::new(1500, 2, 1).unwrap());
    assert_eq!(next.len(), 2);
    assert_ne!(next[1].id, candidate.id);
}
