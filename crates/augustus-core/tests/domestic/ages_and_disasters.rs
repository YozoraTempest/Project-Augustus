// SPDX-License-Identifier: GPL-3.0-only

use crate::common;
#[path = "../common/crisis.rs"]
mod crisis;
use ModifierKey as K;
use augustus_core::{
    lockstep::Host,
    script::{
        EffectStmt as Effect, EventDef, ScopeKind, ScriptCatalog, TriggerExpr as T, WeightSpec,
    },
    *,
};
use crisis::crisis;

fn date(month: u8, day: u8) -> GameDate {
    GameDate::new(1450, month, day).unwrap()
}

fn realm() -> World {
    let mut a = Country::new("AAA");
    a.monarch_power.adm = 500;
    a.monarch_power.dip = 100;
    a.capital = Some(1);
    let land = |tag: &str, dev, core| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.development.tax = Some(dev);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        if core {
            p.cores.insert(tag.into());
        }
        p
    };
    let mut holder = Country::new("CCC");
    holder.absolutism_milli = 25_000;
    let mut disputed = land("BBB", 4, true);
    disputed.cores.insert("CCC".into());
    World::new(
        [a, Country::new("BBB"), holder, Country::new(REBEL_TAG)],
        [
            (1, land("AAA", 200, true)),
            (2, land("AAA", 10, false)),
            (3, disputed),
        ]
        .into(),
        [1, 2, 3],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
}

fn ages() -> AgeRules {
    let mut rules = common::age_rules();
    rules.ability_cost = 5;
    rules.base_monthly_splendor = 10;
    rules.golden_era_years = 1;
    rules.usher_in_months = 2;
    rules.golden_era_modifiers = vec![(K::AllPowerCost, ModifierValue::Permille(-100))];
    let first = &mut rules.definitions[0];
    first.objectives = ["fields", "ports", "schools"]
        .map(|id| AgeObjectiveDef {
            id: id.into(),
            allow: T::Always(true),
            condition: T::Tag("AAA".into()),
        })
        .into();
    first.abilities = [("low", 100), ("winning", 300), ("tie", 300)]
        .map(|(id, base_milli)| AgeAbilityDef {
            id: id.into(),
            allow: T::Always(true),
            modifiers: vec![(K::Discipline, ModifierValue::Permille(50))],
            effects: vec![],
            ai_will_do: WeightSpec {
                base_milli,
                ..Default::default()
            },
        })
        .into();
    let mut next = first.clone();
    next.id = "noon".into();
    next.can_start = T::IsReligionEnabled("sun".into());
    next.abilities.clear();
    next.objectives.truncate(1);
    rules.definitions.push(next);
    rules
}

fn unlock(id: &str) -> Command {
    Command::UnlockAgeAbility {
        country: "AAA".into(),
        ability_id: id.into(),
    }
}
fn golden(tag: &str) -> Command {
    Command::StartGoldenAge {
        country: tag.into(),
    }
}
fn rate(w: &World, key: K) -> i64 {
    w.country_modifier_breakdown("AAA", key)
        .unwrap()
        .permille_total
}

#[test]
fn age_sources_share_a_key_and_follow_same_day_rule_replacement() {
    let now = date(1, 1);
    let key = K::GlobalTradePower;
    let effect = |value| vec![(key, ModifierValue::Permille(value))];
    let mut rules = ages();
    rules.ability_cost = 0;
    rules.golden_era_modifiers = effect(11);
    let first = &mut rules.definitions[0];
    let mut ability = first.abilities[0].clone();
    ability.modifiers = effect(5);
    first.abilities = vec![ability.clone()];
    ability.modifiers = effect(-2);
    first.abilities.push(ability);
    let mut other = first.clone();
    other.abilities[0].modifiers = effect(100);
    rules.definitions.push(other);

    // 同名时代取首个，已解锁能力的同名声明则逐条生效。
    let mut world = realm().with_age_rules(rules, now);
    let before = rate(&world, key);
    world.execute(unlock("low"), now).unwrap();
    assert_eq!(rate(&world, key), before + 3);
    let detail = world.country_modifier_breakdown("AAA", key).unwrap();
    let values: Vec<_> = detail
        .entries
        .iter()
        .filter(|e| matches!(&e.source, ModifierSource::AgeAbility { id } if id == "low"))
        .map(|e| e.value)
        .collect();
    assert_eq!(
        values,
        [ModifierValue::Permille(-2), ModifierValue::Permille(5)]
    );
    world.execute(golden("AAA"), now).unwrap();
    assert_eq!(rate(&world, key), before + 14);

    let mut storm = crisis();
    storm.modifiers = effect(-17);
    let mut duplicate = storm.clone();
    duplicate.modifiers = effect(200);
    let mut state = DisasterState::default();
    state.active.insert(
        "AAA".into(),
        ActiveDisaster {
            id: storm.id.clone(),
            started_on: now,
        },
    );
    let world = world.with_disasters(
        DisasterRules {
            definitions: vec![storm, duplicate],
        },
        state,
    );
    assert_eq!(rate(&world, key), before - 3);
    let world = world.with_age_rules(ages(), now);
    assert_eq!(rate(&world, key), before - 17);
    let world = world.with_disasters(DisasterRules::default(), DisasterState::default());
    assert_eq!(rate(&world, key), before);
}

#[test]
fn seat_age_overview_reports_live_objective_counts_and_thresholds() {
    use augustus_core::{
        query::{QueryError, QueryRequest, QueryResponse},
        script::{CompareOp, Metric, ProvinceGeography, ScopeRef},
        sync::SeatSyncTarget,
    };

    let mut rules = ages();
    rules.definitions[0].objectives = [
        (
            "fortified_core_provinces",
            T::CalcTrueIf {
                amount: 3,
                terms: vec![T::AllOwnedProvince(Box::new(T::IsCore(ScopeRef::Root)))],
            },
        ),
        (
            "frontier_city",
            T::AnyOwnedProvince(Box::new(T::And(vec![
                T::Not(Box::new(T::IsCore(ScopeRef::Root))),
                T::Compare(Metric::Development, CompareOp::Ge, 24),
            ]))),
        ),
        (
            "exploration",
            T::Compare(Metric::NumOfContinents, CompareOp::Ge, 4),
        ),
        ("recognition", T::Tag("AAA".into())),
    ]
    .into_iter()
    .map(|(id, condition)| AgeObjectiveDef {
        id: id.into(),
        allow: T::Always(true),
        condition,
    })
    .collect();
    let now = date(1, 1);
    let world = realm()
        .with_script_geography(
            [(
                1,
                ProvinceGeography {
                    continent: Some("islands".into()),
                    ..Default::default()
                },
            )]
            .into(),
        )
        .with_age_rules(rules, now);
    let query = |seat| {
        world.execute_query(
            &seat,
            &[],
            LedgerPolicy::Limited,
            now,
            &QueryRequest::AgesOverview,
        )
    };
    let rows = |tag: &str| {
        let QueryResponse::AgesOverview(view) = query(SeatSyncTarget::Country(tag.into())) else {
            panic!("expected age overview");
        };
        view.objectives
            .into_iter()
            .map(|r| (r.progress_current, r.progress_required, r.completed))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rows("AAA"),
        [(1, 3, false), (12, 24, false), (1, 4, false), (1, 1, true)]
    );
    assert_eq!(
        rows("BBB"),
        [(1, 3, false), (0, 24, false), (0, 4, false), (0, 1, false)]
    );
    assert_eq!(
        query(SeatSyncTarget::Observer { focus: None }),
        QueryResponse::Error(QueryError::NoCountry)
    );
}

#[test]
fn faith_enables_transition_and_golden_age_outlasts_rewards() {
    let mut religions = ReligionRules::default();
    religions.faiths.insert(
        "sun".into(),
        Faith {
            enable_date: Some(date(1, 31)),
            ..Default::default()
        },
    );
    let mut rules = ages();
    let opening = GameDate::new(1449, 12, 31).unwrap();
    rules.definitions[0].start_year = 1450;
    rules.definitions[1].start_year = 1500;
    rules.definitions[0].abilities[0].effects =
        vec![Effect::AddSplendor(1); script::MAX_EFFECT_STEPS + 1];
    let end = Effect::EndDisaster("storm".into());
    rules.definitions[0].abilities[0]
        .effects
        .insert(0, end.clone());
    rules.definitions[0].abilities[1].effects.push(end);
    let mut disasters = DisasterState::default();
    disasters.active.insert(
        "AAA".into(),
        ActiveDisaster {
            id: "storm".into(),
            started_on: opening,
        },
    );
    let mut w = realm()
        .with_disasters(Default::default(), disasters)
        .with_religion_rules(religions)
        .with_age_rules(rules, opening);
    let mut sim = Simulation::new(opening);
    assert!(w.ages().current_age.is_empty());
    let mut sink = EventSink::for_commit();
    sim.advance_days_with_events(&mut w, 1, None, Some(&mut sink));
    assert!(
        sink.drain()
            .any(|e| matches!(e.kind,EventKind::AgeChanged{age_id} if age_id=="dawn"))
    );
    assert_eq!(w.ages().current_age, "dawn");
    assert_eq!(w.ages().countries["AAA"].completed_objectives.len(), 3);
    assert_eq!(w.ages().countries["AAA"].splendor, 0);
    sim.advance_days(&mut w, 29, None);
    assert!(!w.enabled_religions().contains("sun"));
    sim.advance_days(&mut w, 1, None);
    assert!(w.enabled_religions().contains("sun"));
    sim.advance_days(&mut w, 1, None);
    assert_eq!(w.ages().transition_started_on, Some(date(2, 1)));
    let now = date(2, 1);
    assert!(
        w.execute_with_events(unlock("low"), now, Some(&mut sink))
            .is_err()
    );
    assert_eq!(sink.drain().count(), 0);
    assert_eq!(w.ages().countries["AAA"].splendor, 10);
    assert!(w.ages().countries["AAA"].abilities.is_empty());
    assert!(w.disasters().active.contains_key("AAA"));
    w.execute_with_events(unlock("winning"), now, Some(&mut sink))
        .unwrap();
    assert!(
        sink.drain()
            .any(|e| matches!(e.kind, EventKind::DisasterEnded { .. }))
    );
    assert!(w.disasters().active.is_empty());
    assert_eq!(w.ages().countries["AAA"].splendor, 5);
    assert_eq!(rate(&w, K::Discipline), 50);
    assert!(matches!(
        w.execute(unlock("winning"), now),
        Err(CommandError::Age(AgeError::AlreadyUnlocked))
    ));
    assert!(matches!(
        w.execute(golden("BBB"), now),
        Err(CommandError::Age(AgeError::InsufficientObjectives))
    ));
    w.execute(golden("AAA"), now).unwrap();
    let until = w.ages().countries["AAA"].golden_age_until.unwrap();
    sim.advance_days(&mut w, 58, None);
    assert_eq!(w.ages().current_age, "dawn");
    sim.advance_days(&mut w, 1, None);
    assert_eq!(w.ages().current_age, "noon");
    let s = &w.ages().countries["AAA"];
    assert!(s.abilities.is_empty() && s.splendor == 0 && s.completed_objectives.len() == 1);
    assert_eq!(s.golden_age_until, Some(until));
    assert_eq!(rate(&w, K::Discipline), 0);
    assert_eq!(rate(&w, K::AllPowerCost), -100);
    sim.advance_days(&mut w, date(4, 1).days_until(until) as u32, None);
    assert_eq!(rate(&w, K::AllPowerCost), 0);
    assert!(matches!(
        w.execute(golden("AAA"), until),
        Err(CommandError::Age(AgeError::GoldenAgeUsed))
    ));
}

#[test]
fn absolutism_changes_coring_and_peace_prices_while_golden_age_reduces_power_and_disloyalty() {
    let now = date(1, 1);
    let mut rules = ages();
    rules.base_max_absolutism = 50;
    rules
        .golden_era_modifiers
        .push((K::YearlyAbsolutism, ModifierValue::Flat(Money::from(2))));
    rules.absolutism_modifiers = vec![(K::AdministrativeEfficiency, ModifierValue::Permille(400))];
    rules.golden_era_modifiers.push((
        K::ReducedLibertyDesire,
        ModifierValue::Flat(Money::from(10)),
    ));
    let mut ties = DiplomacyState::default();
    ties.add_subject("AAA", "CCC", SubjectKind::Vassal);
    ties.add_opinion_modifier(
        "CCC",
        "AAA",
        OpinionModifier {
            kind: OpinionModifierKind::Insulted,
            value_milli: -150_000,
            yearly_decay_milli: 0,
            max_abs_milli: 150_000,
        },
    );
    let mut w = realm()
        .with_diplomacy(ties)
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: now,
                casus_belli: CasusBelli::NoCb,
                attackers: vec![("AAA".into(), now)],
                defenders: vec![("BBB".into(), now)],
            }],
            vec![],
        )
        .with_age_rules(rules.clone(), now);
    w.boost_stability("AAA").unwrap();
    assert_eq!(w.country("AAA").unwrap().absolutism_milli, 0);
    let core = |w: &World| w.quote_coring("AAA", 2, now).unwrap().paid_adm;
    let peace = |w: &World| w.quote_peace("AAA", "BBB", &[3], now).unwrap().cost_milli;
    let return_price = |w: &World| {
        let war = w.war_between("AAA", "BBB").unwrap();
        let sheet = w
            .peace_negotiation_sheet(war.id(), "AAA", "BBB", false, now)
            .unwrap();
        let quote = w
            .quote_peace_treaty(
                "AAA",
                "BBB",
                PeaceTerms {
                    return_cores: &[(3, "CCC".into())],
                    ..Default::default()
                },
                now,
            )
            .unwrap();
        assert!(quote.diplomatic_power > 0);
        assert_eq!(w.country("AAA").unwrap().monarch_power.dip, 100);
        assert_eq!(sheet.return_cores, [(3, "CCC".into(), quote.cost_milli)]);
        quote.cost_milli
    };
    let undiscounted = return_price(&w);
    let initial = (
        core(&w),
        peace(&w),
        w.country_overextension_permille("AAA").unwrap(),
    );
    rules.definitions[0].absolutism_actions = [
        (AbsolutismAction::Stability, 60),
        (AbsolutismAction::IncreaseAutonomy, -5),
    ]
    .into();
    let mut w = w.with_age_rules(rules, now);
    let discounted = return_price(&w);
    assert!(discounted < undiscounted);
    w.boost_stability("AAA").unwrap();
    assert_eq!(return_price(&w), discounted);
    assert_eq!(w.country("AAA").unwrap().absolutism_milli, 50_000);
    assert!(
        core(&w) < initial.0
            && peace(&w) < initial.1
            && w.country_overextension_permille("AAA").unwrap() < initial.2
    );
    w.change_autonomy("AAA", 2, AutonomyAction::Raise, now)
        .unwrap();
    assert_eq!(w.country("AAA").unwrap().absolutism_milli, 45_000);
    let cost = w.quote_stability("AAA").unwrap();
    let desire = w.liberty_desire("CCC").unwrap();
    w.execute(golden("AAA"), now).unwrap();
    assert!(w.quote_stability("AAA").unwrap() < cost);
    assert!(w.liberty_desire("CCC").unwrap() < desire);
    Simulation::new(now).advance_days(&mut w, 31, None);
    assert_eq!(w.country("AAA").unwrap().absolutism_milli, 45_167);
    let w = w.with_age_rules(ages(), date(2, 1));
    assert_eq!(rate(&w, K::AdministrativeEfficiency), 0);
}

fn storm_world(def: DisasterDef) -> World {
    let mut catalog = ScriptCatalog::default();
    for id in ["thunder", "clear", "rain", "delayed", "wind"] {
        catalog.events.insert(
            id.into(),
            EventDef {
                id: id.into(),
                kind: ScopeKind::Country,
                title_key: id.into(),
                desc_key: id.into(),
                picture_key: None,
                trigger: T::Always(true),
                mtth: None,
                is_triggered_only: true,
                fire_only_once: false,
                hidden: true,
                immediate: vec![],
                options: vec![],
                after: vec![],
            },
        );
    }
    realm()
        .with_script_catalog(catalog)
        .with_age_rules(ages(), date(1, 31))
        .with_disasters(
            DisasterRules {
                definitions: vec![def],
            },
            Default::default(),
        )
}

#[test]
fn disaster_progress_decays_or_erupts_and_dispatches_monthly_and_end_events() {
    let mut def = crisis();
    def.monthly_events = vec!["delayed".into(), "wind".into()];
    def.on_progress_effect.push(Effect::AddSplendor(3));
    def.on_start_effect.push(Effect::ScheduleEvent {
        kind: ScopeKind::Country,
        id: "delayed".into(),
        days: 90,
        random: 0,
    });
    def.monthly_random_events = vec![(10, Some("rain".into()))];
    let mut w = storm_world(def);
    let mut sim = Simulation::new(date(1, 31));
    sim.advance_days(&mut w, 1, None);
    assert_eq!(w.disasters().progress["AAA"]["storm"], 50_000);
    assert_eq!(w.ages().countries["AAA"].splendor, 13);
    let mut recovering = w.clone();
    recovering.execute(golden("AAA"), date(2, 1)).unwrap();
    let mut other = Simulation::new(date(2, 1));
    other.advance_days(&mut recovering, 28, None);
    assert_eq!(recovering.disasters().progress["AAA"]["storm"], 25_000);
    assert_eq!(recovering.ages().countries["AAA"].splendor, 23);
    other.advance_days(&mut recovering, 31, None);
    assert!(recovering.disasters().progress.is_empty() && recovering.disasters().active.is_empty());
    let mut sink = EventSink::for_commit();
    sim.advance_days_with_events(&mut w, 28, None, Some(&mut sink));
    assert!(w.disasters().progress.is_empty());
    assert_eq!(w.disasters().active["AAA"].id, "storm");
    assert_eq!(rate(&w, K::Discipline), -20);
    assert_eq!(w.ages().countries["AAA"].splendor, 30);
    sim.advance_days_with_events(&mut w, 31, None, Some(&mut sink));
    w.execute(golden("AAA"), date(4, 1)).unwrap();
    sim.advance_days_with_events(&mut w, 30, None, Some(&mut sink));
    assert!(w.disasters().active.is_empty());
    assert_eq!(rate(&w, K::Discipline), 0);
    let events: Vec<_> = sink
        .drain()
        .filter_map(|e| match e.kind {
            EventKind::ScriptEventFired { event_id, .. } => Some(event_id),
            _ => None,
        })
        .collect();
    assert_eq!(events, ["thunder", "wind", "rain", "clear"]);
}

#[test]
fn peace_ai_prioritizes_stability_and_breaks_reward_ties_in_declaration_order() {
    let run = || {
        let mut rules = ages();
        rules.definitions[0].abilities[1]
            .effects
            .push(Effect::AddAdmPower(-100));
        let mut w = storm_world(crisis())
            .with_age_rules(rules, date(1, 31))
            .with_politics_rules(PoliticsRules {
                power_cap: 150,
                ..Default::default()
            });
        let mut sim = Simulation::new(date(1, 31));
        let host = Host::local(&mut w, 1, None).unwrap();
        let day = sim.advance_days_observe_with_events(&mut w, 1, None);
        let decision = day
            .peace_decisions
            .iter()
            .find(|d| d.country == "AAA")
            .unwrap();
        let actions: Vec<_> = decision
            .actions
            .iter()
            .filter(|a| {
                matches!(
                    a,
                    PeaceAiAction::BoostStability
                        | PeaceAiAction::UnlockAgeAbility { .. }
                        | PeaceAiAction::StartGoldenAge
                )
            })
            .cloned()
            .collect();
        assert_eq!(
            actions,
            [
                PeaceAiAction::BoostStability,
                PeaceAiAction::UnlockAgeAbility {
                    ability_id: "winning".into()
                },
                PeaceAiAction::StartGoldenAge
            ]
        );
        let state = &w.ages().countries["AAA"];
        assert!(state.abilities.contains("winning") && state.abilities.len() == 1);
        assert!(state.golden_age_until.is_some());
        assert_eq!(w.country("AAA").unwrap().stability, 1);
        assert!(w.province(2).unwrap().coring.is_none());
        host.fingerprint(&w, &sim).unwrap()
    };
    assert_eq!(run(), run());
}

#[test]
fn rebel_break_ends_only_disasters_that_allow_it() {
    for ends in [true, false] {
        let mut def = crisis();
        def.ended_by_rebel_break = ends;
        def.progress[0].monthly_milli = 100_000;
        def.on_start_effect = [1, 2]
            .map(|id| {
                Effect::Scope(
                    script::ScopeRef::ProvinceId(id),
                    vec![Effect::SpawnRebels {
                        kind: "mutiny".into(),
                        size: Money::ONE,
                        friend: None,
                        leader: None,
                        religion: None,
                        culture: None,
                        win: true,
                        separatists_target: None,
                    }],
                )
            })
            .into();
        def.on_start_effect.push(Effect::AddDisasterProgress {
            id: "storm".into(),
            value_milli: 500,
        });
        let mut w = storm_world(def).with_rebel_rules(RebelRules::default());
        let mut rules = w.rebel_rules().clone();
        rules.break_days = 1;
        let mut rebels = rules.types[NATIVE_RAID_KIND].clone();
        rebels.id = "mutiny".into();
        rules.types.insert(rebels.id.clone(), rebels);
        w = w.with_rebel_rules(rules);
        let mut sim = Simulation::new(date(1, 31));
        sim.advance_days(&mut w, 1, None);
        assert!(w.disasters().active.contains_key("AAA"));
        assert_eq!(w.disasters().progress["AAA"]["storm"], 500);
        assert_eq!(
            w.province(1).unwrap().controller.as_deref(),
            Some(REBEL_TAG)
        );
        let mut sink = EventSink::for_commit();
        sim.advance_days_with_events(&mut w, 1, None, Some(&mut sink));
        assert_eq!(w.province(1).unwrap().controller.as_deref(), Some("AAA"));
        assert_eq!(w.disasters().active.contains_key("AAA"), !ends);
        assert_eq!(w.disasters().progress.contains_key("AAA"), !ends);
        assert_eq!(
            sink.query(0, None, None).any(
                |e| matches!(&e.kind,EventKind::ScriptEventFired{event_id,..} if event_id=="clear")
            ),
            ends
        );
        assert_eq!(
            sink.drain()
                .any(|e| matches!(e.kind, EventKind::DisasterEnded { .. })),
            ends
        );
    }
}
