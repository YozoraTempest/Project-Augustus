// SPDX-License-Identifier: GPL-3.0-only

mod common;
use augustus_core::{
    script::{EffectStmt, TriggerExpr as T},
    *,
};

fn date(y: i16, m: u8, d: u8) -> GameDate {
    GameDate::new(y, m, d).unwrap()
}

fn realm(ia: i32, occupied: &[u32]) -> World {
    let mut countries = vec![];
    let mut land = std::collections::BTreeMap::new();
    for (id, t) in [(1, "AAA"), (2, "BBB"), (3, "CCC"), (4, "OUT"), (5, "PAP")] {
        let mut c = Country::new(t);
        c.capital = Some(id);
        if t == "AAA" {
            c.finances.inflation = Money::new(25, 1);
        }
        c.religion = Some("catholic".into());
        if matches!(t, "AAA" | "PAP") {
            c.monarch = Some(CourtPerson {
                name: "Rex".into(),
                adm: 3,
                dip: 3,
                mil: 3,
                dynasty: None,
                birth_date: Some(date(1400, 1, 1)),
                female: false,
                culture: None,
                religion: None,
            });
        }
        if t == "BBB" {
            c.legitimacy_milli = 100_000;
            c.prestige_milli = 100_000;
        } else {
            c.legitimacy_milli = 0;
        }
        let mut p = Province::new(ProvinceKind::Land);
        p.hre = id <= 3;
        p.owner = Some(t.into());
        p.controller = Some(if occupied.contains(&id) { "OUT" } else { t }.into());
        p.religion = c.religion.clone();
        p.development.tax = Some(if t == "OUT" { 11 } else { 10 });
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        p.cores.insert(t.into());
        countries.push(c);
        land.insert(id, p);
    }
    let mut rules = HreRules {
        desired_electors: 2,
        min_num_electors_for_remove_electorate: 1,
        max_free_cities: 1,
        max_provinces_free_city: 1,
        grant_electorate_influence: Money::new(15, 1),
        grant_freecity_influence: Money::from(2),
        reform_cost_milli: 50_000,
        reform_ia_acceptance: 1,
        ..Default::default()
    };
    rules.nodlc_reforms.push(HreReformDef {
        id: "peace".into(),
        disables_internal_wars: Some(true),
        emperor_modifiers: vec![(
            ModifierKey::GlobalTaxIncome,
            ModifierValue::Flat(Money::TEN),
        )],
        ..Default::default()
    });
    rules.nodlc_reforms.push(HreReformDef {
        id: "rival".into(),
        disabled_by: Some("peace".into()),
        ..Default::default()
    });
    let h = HreState {
        emperor: Some("AAA".into()),
        dominant_religion: "catholic".into(),
        electors: ["CCC".into()].into(),
        authority_milli: ia,
        ..Default::default()
    };
    World::new(
        countries,
        land,
        1..=5,
        [],
        common::military_rules(),
        [
            LandConnection {
                from: 4,
                to: 1,
                distance: 11,
            },
            LandConnection {
                from: 4,
                to: 2,
                distance: 10,
            },
        ],
    )
    .unwrap()
    .with_hre(rules, h)
}
fn reform(t: &str, id: &str) -> Command {
    Command::EnactImperialReform {
        country: t.into(),
        reform_id: id.into(),
    }
}

#[test]
fn emperor_death_triggers_elector_reelection_and_foreign_attack_calls_emperor() {
    let rules = PapacyRules {
        papal_tag: "PAP".into(),
        religion: "catholic".into(),
        invest_step: 10,
        max_papal_influence_milli: 200_000,
        ..Default::default()
    };
    let mut state = PapacyState::default();
    state.papal_tag = "PAP".into();
    state.controller = Some("PAP".into());
    state.active_golden_bull = Some("former".into());
    state
        .countries
        .entry("CCC".into())
        .or_default()
        .influence_milli = 10_000;
    let mut w = realm(90_000, &[]).with_papacy(rules, state);
    w.execute(
        Command::InvestPapalInfluence {
            country: "CCC".into(),
        },
        date(1500, 1, 31),
    )
    .unwrap();
    assert_eq!(w.papacy().countries["CCC"].invested_influence, 10);
    assert_eq!(w.papacy().countries["CCC"].influence_milli, 0);
    let mut events = EventSink::for_commit();
    let mut sim = Simulation::new(date(1500, 1, 31));
    sim.advance_days_with_events(&mut w, 1, None, Some(&mut events));
    assert!(
        events
            .drain()
            .any(|e| matches!(e.kind,EventKind::MonarchDied{country,..} if country=="AAA"))
    );
    assert_eq!(w.hre().emperor.as_deref(), Some("BBB"));
    assert_eq!(w.papacy().controller.as_deref(), Some("CCC"));
    assert_eq!(w.papacy().countries["CCC"].invested_influence, 0);
    assert!(w.papacy().active_golden_bull.is_none());
    let now = sim.clock().date();
    assert!(w.clone().declare_war("AAA", "CCC", now).is_ok());
    w.execute(reform("BBB", "peace"), now).unwrap();
    assert_eq!(
        w.declare_war("AAA", "CCC", now),
        Err(WarError::ImperialInternalPeace)
    );
    let war = w.declare_war("OUT", "CCC", now).unwrap();
    assert_eq!(
        w.war(war).unwrap().defenders()["BBB"].role,
        WarRole::CoBelligerent
    );
}

#[test]
fn imperial_reform_and_dismantle_enforce_prerequisites_and_clear_empire() {
    let now = date(1499, 1, 1);
    assert!(matches!(
        realm(49_999, &[]).execute(reform("AAA", "peace"), now),
        Err(CommandError::Hre(HreError::InsufficientAuthority))
    ));
    let mut w = realm(100_000, &[1]);
    w.execute(reform("AAA", "peace"), now).unwrap();
    assert_eq!(w.hre().authority_milli, 50_000);
    assert_eq!(
        w.country_modifier_breakdown("AAA", ModifierKey::GlobalTaxIncome)
            .unwrap()
            .flat_total,
        Money::TEN
    );
    assert!(matches!(
        w.execute(reform("AAA", "rival"), now),
        Err(CommandError::Hre(HreError::ReformBranchLocked))
    ));
    let cmd = Command::DismantleHre {
        country: "OUT".into(),
    };
    w.declare_war("OUT", "CCC", now).unwrap();
    assert!(matches!(
        w.execute(cmd.clone(), now),
        Err(CommandError::Hre(HreError::CannotDismantle))
    ));
    assert!(w.province(3).unwrap().hre);
    let mut occupied = realm(100_000, &[1, 3]);
    occupied.declare_war("OUT", "CCC", now).unwrap();
    occupied.execute(cmd, now).unwrap();
    assert!(occupied.hre().dissolved && occupied.hre().emperor.is_none());
    assert!(occupied.province_entries().all(|(_, p)| !p.hre));
}

#[test]
fn reform_desire_enables_protestant_dynamically_and_scales_papal_influence_by_age() {
    let opening = date(1517, 10, 30);
    let mut religions = ReligionRules::default();
    religions.faiths.insert(
        "protestant".into(),
        Faith {
            enable_date: Some(date(1517, 10, 31)),
            ..Default::default()
        },
    );
    let mut ages = common::age_rules();
    ages.usher_in_months = 120;
    let mut next = ages.definitions[0].clone();
    next.id = "age_of_reformation".into();
    next.can_start = T::IsReligionEnabled("protestant".into());
    next.papacy_factor_permille = 500;
    ages.definitions.push(next);
    let mut rules = PapacyRules {
        papal_tag: "PAP".into(),
        religion: "catholic".into(),
        min_cardinal_dev: 10,
        yearly_influence_base_milli: 11_875,
        max_papal_influence_milli: 200_000,
        ..Default::default()
    };
    rules.actions.push(PapalActionDef {
        id: "investigate_heresy".into(),
        influence_cost: 0,
        curia_treasury_cost: 500,
        potential: T::IsPapalController,
        allow: T::Always(true),
        effect: vec![EffectStmt::AddReformDesire(-5000)],
        ai_will_do: Default::default(),
    });
    let mut w = realm(0, &[])
        .with_religion_rules(religions)
        .with_age_rules(ages, opening);
    let mut state = PapacyState::default();
    state.papal_tag = "PAP".into();
    state.controller = Some("PAP".into());
    state.curia_treasury = Money::from(500);
    state.reform_desire_milli = 99_999;
    w = w.with_papacy(rules, state);
    let mut sim = Simulation::new(opening);
    sim.advance_days(&mut w, 1, None);
    assert!(!w.enabled_religions().contains("protestant"));
    sim.advance_days(&mut w, 1, None);
    assert!(w.enabled_religions().contains("protestant"));
    assert_eq!(w.ages().transition_started_on, Some(date(1517, 11, 1)));
    let (&origin, faith) = w.papacy().reformation_centers.first_key_value().unwrap();
    assert_eq!(faith, "protestant");
    assert_eq!(w.province(origin).unwrap().religion.as_ref(), Some(faith));
    let influence = |w: &World| w.papacy().countries["BBB"].influence_milli;
    let first = influence(&w);
    assert!(first > 0);
    let desire = w.papacy().reform_desire_milli;
    w.execute(
        Command::TriggerPapalAction {
            country: "PAP".into(),
            action_id: "investigate_heresy".into(),
        },
        sim.clock().date(),
    )
    .unwrap();
    assert_eq!(w.papacy().curia_treasury, Money::ZERO);
    assert_eq!(w.papacy().reform_desire_milli, desire - 5000);
    let end = date(1527, 11, 1);
    sim.advance_days(&mut w, sim.clock().date().days_until(end) as u32, None);
    assert_eq!(w.ages().current_age, "age_of_reformation");
    let before = influence(&w);
    sim.advance_days(&mut w, 30, None);
    assert_eq!(influence(&w) - before, first / 2);
}

#[test]
fn imperial_offices_reward_grants_and_preserve_the_last_elector() {
    let mut w = realm(0, &[]);
    let now = date(1444, 11, 11);
    w.execute(
        Command::GrantElectorate {
            country: "AAA".into(),
            target: "BBB".into(),
        },
        now,
    )
    .unwrap();
    assert_eq!(w.hre().authority_milli, 1500);
    let revoke = |t: &str| Command::RevokeElectorate {
        country: "AAA".into(),
        target: t.into(),
    };
    w.execute(revoke("BBB"), now).unwrap();
    assert!(matches!(
        w.execute(revoke("CCC"), now),
        Err(CommandError::Hre(HreError::NotElector))
    ));
    assert!(w.hre().electors.contains("CCC"));
    w.execute(
        Command::GrantFreeCity {
            country: "AAA".into(),
            target: "BBB".into(),
        },
        now,
    )
    .unwrap();
    assert_eq!(w.hre().authority_milli, 3500);
}

#[test]
fn restored_imperial_and_curia_income_reaches_the_opening_ledger_and_settlement() {
    let now = date(1444, 11, 30);
    let rules = PapacyRules {
        papal_tag: "PAP".into(),
        religion: "catholic".into(),
        curia_controller_modifiers: vec![(
            ModifierKey::GlobalTaxIncome,
            ModifierValue::Flat(Money::from(2)),
        )],
        ..Default::default()
    };
    let mut state = PapacyState::default();
    state.papal_tag = "PAP".into();
    state.controller = Some("AAA".into());
    let content = realm(100_000, &[]).with_papacy(rules, state);
    let mut w = content.clone();
    w.execute(reform("AAA", "peace"), now).unwrap();
    let restored = SavedGame::capture(&w, &Simulation::new(now), "AAA")
        .restore(&content)
        .unwrap();
    let mut w = restored.world;
    let mut sim = restored.simulation;
    let ledger = |world: &World, date| {
        let viewer = sync::SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        };
        let QueryResponse::LedgerPage(query::LedgerPage::Economy(rows)) = world.execute_query(
            &viewer,
            &[],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::LedgerPage {
                page: LedgerPageKind::Economy,
            },
        ) else {
            panic!("missing economy ledger")
        };
        rows.into_iter()
            .find(|r| r.tag == "AAA")
            .unwrap()
            .stats
            .unwrap()
    };
    let base = w.province_monthly_tax(1).unwrap();
    assert_eq!(
        w.country_modifier_breakdown("AAA", ModifierKey::GlobalTaxIncome)
            .unwrap()
            .flat_total,
        Money::from(12)
    );
    let forecast = ledger(&w, now);
    assert_eq!(forecast.inflation, Some(Money::new(25, 1)));
    assert_eq!(forecast.tax, base + Money::ONE);
    assert_eq!(
        forecast.income,
        forecast.tax + forecast.production + forecast.trade
    );
    assert_eq!(w.country_monthly_budget("AAA").unwrap().tax, forecast.tax);
    sim.advance_days(&mut w, 1, None);
    assert_eq!(ledger(&w, sim.clock().date()).tax, forecast.tax.round_dp(3));
}

#[test]
fn reformation_retries_empty_origin_pool_and_spreads_only_within_range() {
    let mut catalog = script::ScriptCatalog::default();
    catalog.faith_rules.centers.insert(
        "protestant".into(),
        CenterRule {
            distance: 10,
            speed_micro: 50_000_000,
            base: 2_000_000,
            weights: vec![],
        },
    );
    let rules = PapacyRules {
        papal_tag: "PAP".into(),
        religion: "catholic".into(),
        min_cardinal_dev: 13,
        ..Default::default()
    };
    let mut state = PapacyState::default();
    state.papal_tag = "PAP".into();
    state.controller = Some("PAP".into());
    state.reform_desire_milli = 100_000;
    // From province 4, province 2 is exactly ten pixels away and province 1 is eleven.
    let positions = [
        (1, [31, 20]),
        (2, [26, 28]),
        (3, [50, 20]),
        (4, [20, 20]),
        (5, [70, 20]),
    ];
    let mut w = realm(0, &[])
        .with_script_catalog(catalog)
        .with_state_maintenance(Default::default(), 100, positions.into())
        .unwrap()
        .with_papacy(rules, state);
    let mut sim = Simulation::new(date(1450, 1, 31));
    sim.advance_days(&mut w, 1, None);
    assert!(w.enabled_religions().contains("protestant"));
    assert!(w.papacy().reformation_centers.is_empty());
    w.execute(
        Command::JoinHre {
            country: "OUT".into(),
        },
        sim.clock().date(),
    )
    .unwrap();
    sim.advance_days(&mut w, 28, None);
    assert_eq!(
        w.papacy().reformation_centers.get(&4).map(String::as_str),
        Some("protestant")
    );
    sim.advance_days(&mut w, 31, None);
    assert_eq!(
        w.faith_interactions_sync_snapshot("OUT").centers[&4],
        (2, 5)
    );
    assert_eq!(w.province(2).unwrap().religion.as_deref(), Some("catholic"));
    sim.advance_days(&mut w, 30, None);
    assert_eq!(w.province(1).unwrap().religion.as_deref(), Some("catholic"));
    assert_eq!(
        w.province(2).unwrap().religion.as_deref(),
        Some("protestant")
    );
}

#[test]
fn reformation_center_trigger_and_enabled_religion_switch_follow_state() {
    use augustus_core::script::{
        DecisionDef, Evaluator, ScopeContext, ScopeTarget, ScriptCatalog, TriBool, WeightSpec,
    };
    use augustus_core::{
        Country, Faith, FaithFeatures, FaithResourceRules, FaithSupportStatus, FaithSwitchState,
        Province, ProvinceKind, ReligionRules,
    };

    let rules = PapacyRules {
        papal_tag: "PAP".into(),
        religion: "catholic".into(),
        ..Default::default()
    };
    let mut state = PapacyState::default();
    state.papal_tag = "PAP".into();
    state.reformation_centers.insert(1, "protestant".into());
    let world = realm(90_000, &[]).with_papacy(rules, state);
    let eval = Evaluator::new(&world, date(1500, 1, 1), None);
    let center = ScopeContext::new(ScopeTarget::Province(1));
    let non_center = ScopeContext::new(ScopeTarget::Province(2));
    assert_eq!(
        eval.eval_tri(&center, &T::IsReformationCenter),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&non_center, &T::IsReformationCenter),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(&ScopeContext::country("AAA"), &T::IsReformationCenter),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(&non_center, &T::Not(Box::new(T::IsReformationCenter))),
        TriBool::True
    );

    let mut religions = ReligionRules::default();
    religions.faiths.insert("sunni".into(), Faith::default());
    religions.faiths.insert("catholic".into(), Faith::default());
    let mut features = FaithFeatures {
        religion: "sunni".into(),
        group: "muslim".into(),
        ..Default::default()
    };
    features.switches.insert(
        augustus_core::FaithResourceKind::Piety,
        FaithSwitchState::Yes,
    );
    assert_ne!(features.support.status, FaithSupportStatus::Blocked);
    let mut faith_rules = FaithResourceRules::default();
    faith_rules.features.insert("sunni".into(), features);
    let decision = |id: &str, effect| DecisionDef {
        id: id.into(),
        title_key: id.into(),
        desc_key: id.into(),
        major: false,
        potential: T::Always(true),
        allow: T::Always(true),
        effect,
        ai_will_do: WeightSpec::default(),
    };
    let catalog = ScriptCatalog {
        faith_rules,
        decisions: [(
            ("enable_sunni".to_owned()),
            decision(
                "enable_sunni",
                vec![EffectStmt::EnableReligion("sunni".into())],
            ),
        )]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    country.religion = Some("sunni".into());
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = Some("AAA".into());
    province.religion = Some("sunni".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    let mut world = World::new(
        [country],
        [(1, province)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religions)
    .with_script_catalog(catalog);
    let date = date(1500, 1, 1);
    let eval = Evaluator::new(&world, date, None);
    let scope = ScopeContext::country("AAA");
    let uses = T::UsesFaithResource(augustus_core::FaithResourceKind::Piety);
    assert_eq!(eval.eval_tri(&scope, &uses), TriBool::False);
    assert!(!eval.eval_bool(&scope, &T::IsReligionEnabled("sunni".into())));
    assert_eq!(
        world.faith_resource("AAA", augustus_core::FaithResourceKind::Piety),
        Err(FaithBlock::Inactive)
    );
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "enable_sunni".into(),
            },
            date,
        )
        .unwrap();
    let eval = Evaluator::new(&world, date, None);
    assert_eq!(eval.eval_tri(&scope, &uses), TriBool::True);
    assert!(eval.eval_bool(&scope, &T::IsReligionEnabled("sunni".into())));
    assert_eq!(
        world
            .faith_resource("AAA", augustus_core::FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        0
    );
}

#[path = "hre_papacy_reformation/benefits.rs"]
mod benefits;

use augustus_core as game;
#[path = "common/economic_policy.rs"]
mod economic_policy;
