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
fn advisor_pulses_distinguish_candidates_invalid_capacity_and_same_day_dismissal() {
    use augustus_core::script::{
        EffectStmt as E, Evaluator, EventDef, MtthSpec, ScopeContext, ScopeKind, TriBool,
        TriggerExpr as T,
    };
    let date = GameDate::new(1500, 1, 1).unwrap();
    let employed = T::Advisor("scribe".into(), true);
    let vacant = T::Not(Box::new(employed.clone()));
    let available = T::Advisor("scribe".into(), false);
    let base = advisor_world(date, Money::ZERO);
    let read = |w: &World, trigger: &T| {
        Evaluator::new(w, date, None).eval_tri(&ScopeContext::country("AAA"), trigger)
    };
    let pool = |w: &World, size| {
        let mut rules = w.economy_rules().clone();
        rules
            .base_modifiers
            .insert(ModifierKey::AdvisorPool, ModifierValue::Flat(size));
        w.clone().with_economy_rules(rules)
    };
    assert_eq!(read(&base, &available), TriBool::True);
    assert_eq!(read(&base, &employed), TriBool::False);
    assert_eq!(read(&pool(&base, Money::ZERO), &available), TriBool::False);
    let overflow = Money::from(i64::from(u32::MAX) + 1);
    assert_eq!(read(&pool(&base, overflow), &vacant), TriBool::Unknown);
    let mut hired = base.clone();
    hired
        .execute(
            Command::HireAdvisor {
                country: "AAA".into(),
                expected: offers(&base, date).remove(0),
            },
            date,
        )
        .unwrap();
    assert_eq!(read(&hired, &employed), TriBool::True);
    assert_eq!(read(&pool(&hired, overflow), &employed), TriBool::Unknown);
    // The generated candidate generation has advanced, but this read-only
    // view still has the original occupied slot. Occupancy alone is insufficient.
    let expired = date.checked_add_months(24).unwrap();
    assert_eq!(
        Evaluator::new(&hired, expired, None).eval_tri(&ScopeContext::country("AAA"), &employed),
        TriBool::False
    );
    let zero = pool(&hired, Money::ZERO);
    assert_eq!(read(&zero, &employed), TriBool::True);

    let mut catalog = ScriptCatalog::default();
    for (id, trigger, effect) in [
        (
            "a_candidate",
            available,
            E::SetCountryFlag("candidate".into()),
        ),
        (
            "b_too_high",
            T::AdvisorSkill("scribe".into(), 4),
            E::SetCountryFlag("wrong_skill".into()),
        ),
        (
            "c_remove",
            T::AdvisorSkill("scribe".into(), 1),
            E::RemoveAdvisor("scribe".into()),
        ),
        (
            "d_stale",
            employed.clone(),
            E::SetCountryFlag("stale".into()),
        ),
        ("e_vacant", vacant, E::SetCountryFlag("vacant".into())),
        (
            "f_alternative",
            T::Or(vec![employed.clone(), T::HasCountryFlag("vacant".into())]),
            E::SetCountryFlag("alternative".into()),
        ),
    ] {
        catalog.events.insert(
            id.into(),
            EventDef {
                id: id.into(),
                kind: ScopeKind::Country,
                title_key: id.into(),
                desc_key: id.into(),
                picture_key: None,
                trigger,
                mtth: Some(MtthSpec {
                    base_days_milli: 1,
                    modifiers: vec![],
                }),
                is_triggered_only: false,
                fire_only_once: false,
                hidden: true,
                immediate: vec![effect],
                options: vec![],
                after: vec![],
            },
        );
    }
    for w in [base, zero] {
        let mut w = w.with_script_catalog(catalog.clone());
        Simulation::new(date).advance_days(&mut w, 20, None);
        assert_eq!(read(&w, &employed), TriBool::False);
        let flags = w.script_state().country_flags.get("AAA").unwrap();
        assert!(
            flags.contains("candidate")
                && flags.contains("vacant")
                && flags.contains("alternative")
        );
        assert!(!flags.contains("wrong_skill") && !flags.contains("stale"));
    }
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
    let unrest = |w: &World| {
        w.country_modifier_breakdown("AAA", ModifierKey::GlobalUnrest)
            .unwrap()
    };
    let before = unrest(&world);
    let hire = |expected| Command::HireAdvisor {
        country: "AAA".into(),
        expected,
    };
    let mut forged = first.clone();
    forged.modifiers.clear();
    assert!(hired.execute(hire(forged), opening).is_err());
    assert_eq!(unrest(&hired), before);
    hired.execute(hire(first.clone()), opening).unwrap();
    let active = unrest(&hired);
    assert_eq!(active.flat_total, before.flat_total - Money::ONE);
    assert!(active.entries.iter().any(|entry| matches!(&entry.source,
        augustus_core::ModifierSource::Advisor { id } if id == "scribe")));
    let restored = SavedGame::capture(&hired, &Simulation::new(opening), "AAA")
        .restore(&world)
        .unwrap();
    assert_eq!(quote(&restored.world, opening), quote(&hired, opening));
    assert_eq!(unrest(&restored.world), active);
    let expected = quote(&hired, opening);
    hired
        .execute(
            Command::DismissAdvisor {
                country: "AAA".into(),
                expected,
            },
            opening,
        )
        .unwrap();
    assert_eq!(unrest(&hired), before);
    assert_eq!(unrest(&restored.world), active);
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
