// SPDX-License-Identifier: GPL-3.0-only
use crate::common;

use augustus_core::{
    script::{EffectStmt, ProvinceGeography, ScriptCatalog, TriggerExpr},
    sync::*,
    *,
};
use serde_json::json;

fn day() -> GameDate {
    GameDate::new(1444, 11, 11).unwrap()
}

fn realm() -> World {
    make_realm(false)
}

fn make_realm(ports: bool) -> World {
    realm_for(ports, "AAA", "BBB")
}

fn realm_for(ports: bool, owner: &str, neighbor: &str) -> World {
    let mut catalog = ScriptCatalog::default();
    let rules = &mut catalog.parliament_rules;
    rules.params.issue_base = Some(1);
    rules.params.debate_years = Some(2);
    rules.params.effect_years = Some(3);
    let mut script = ParliamentScript::default();
    script.support.structural_candidate = true;
    rules.issues.insert(
        "motion".into(),
        IssueDef {
            id: "motion".into(),
            category: 3,
            allow: TriggerExpr::Always(true),
            on_issue_taken: vec![],
            modifier: vec![],
            influence_scaled_modifier: vec![],
            scale_estate_influence: None,
            effect_duration: None,
            backing_percentage: None,
            script: ParliamentScript {
                effect: vec![EffectStmt::AddDipPower(1)],
                ..script.clone()
            },
        },
    );
    rules.bribes.insert(
        "fee".into(),
        BribeDef {
            id: "fee".into(),
            name: None,
            estate: None,
            trigger: TriggerExpr::Always(false),
            costs_milli: vec![],
            script,
        },
    );
    let mut countries = vec![];
    let mut provinces = std::collections::BTreeMap::new();
    let mut history = std::collections::BTreeMap::new();
    for (id, tag) in [(1, owner), (2, neighbor), (3, "CCC"), (4, "DDD")] {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.government = Some(GovernmentPublic {
            kind: tag.into(),
            base_rank: 1,
            slots: vec![],
            legacy: None,
        });
        let reform:ReformDef=serde_json::from_value(json!({"id":tag,"flags":{"has_parliament":tag!=neighbor},"states_general_mechanic":tag=="CCC"})).unwrap();
        catalog.government_rules.reforms.insert(tag.into(), reform);
        catalog.government_rules.governments.insert(
            tag.into(),
            GovernmentDef {
                id: tag.into(),
                basic_reform: Some(tag.into()),
                ..Default::default()
            },
        );
        history.insert(tag.into(), GovernmentHistory::default());
        countries.push(country);
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.cores.insert(tag.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        provinces.insert(id, province);
    }
    rules
        .special_sources
        .insert("DDD".into(), ["exclusive".into()].into());
    let mut military = common::military_rules();
    let mut ages = common::age_rules();
    let mut naval = NavalRules::default();
    let mut economy = EconomyRules::default();
    if ports {
        ages.base_max_absolutism = 80;
        ages.definitions[0].absolutism_actions = [
            (AbsolutismAction::ManualSeatInParliament, -1),
            (AbsolutismAction::AutomaticSeatInParliament, -3),
        ]
        .into();
        countries[0].absolutism_milli = 10_000;
        rules.params.national_bribe_threshold = Some(2);
        military.manpower.per_development = 100;
        naval.ports = [(1, 10), (5, 10)].into();
        naval.sailors_per_development = 10;
        naval.recovery_months = 10;
        economy.default_trade_good_price = Money::ONE;
        economy.goods_produced_per_dev = Money::ONE;
        for id in 5..=7 {
            let mut p = provinces[&1].clone();
            p.development.tax = Some(6);
            if id == 5 {
                p.controller = Some(neighbor.into());
            }
            provinces.insert(id, p);
        }
        for key in [
            ModifierKey::LocalTaxModifier,
            ModifierKey::LocalManpowerModifier,
            ModifierKey::LocalProductionEfficiency,
            ModifierKey::LocalSailorsModifier,
        ] {
            rules.seat_modifiers.push(ParliamentModifier {
                key: format!("{key:?}"),
                amount: Some(Money::new(5, 1)),
                linked: Some((key, ModifierValue::Permille(500))),
                generated: None,
            });
        }
    }
    let last = if ports { 7 } else { 4 };
    let geo = (1..=last)
        .map(|id| {
            (
                id,
                ProvinceGeography {
                    continent: Some("island".into()),
                    ..Default::default()
                },
            )
        })
        .collect();
    World::new(countries, provinces, 1..=last, [], military, [])
        .unwrap()
        .with_age_rules(ages, day())
        .with_naval_rules(naval)
        .with_economy_rules(economy)
        .with_script_geography(geo)
        .with_script_catalog(catalog)
        .with_government_history(history)
}

fn debate(seat: u32) -> ParliamentState {
    ParliamentState {
        revision: 3,
        seats: [1].into(),
        phase: ParliamentPhase::Debating {
            issue_id: "motion".into(),
            started_on: day(),
            votes: [(
                seat,
                SeatVote::Opposed {
                    bribe_id: Some("fee".into()),
                },
            )]
            .into(),
        },
    }
}

#[test]
fn only_independent_ordinary_governments_keep_seats() {
    let w = realm();
    let state = ParliamentState {
        seats: [1].into(),
        ..Default::default()
    };
    assert!(w.validate_parliament_state_at("AAA", &state, day()).is_ok());
    // A write in a debate hook blocks the unresolved debate, not an idle seat.
    let mut catalog = w.script_catalog().clone();
    catalog.parliament_rules.hooks.insert(
        "on_parliament_debate_succeeded".into(),
        vec![ParliamentScript {
            effect: vec![EffectStmt::Unsupported],
            ..Default::default()
        }],
    );
    let blocked = w.clone().with_script_catalog(catalog);
    assert!(
        blocked
            .validate_parliament_state_at("AAA", &state, day())
            .is_ok()
    );
    assert!(
        w.validate_parliament_state_at("AAA", &debate(1), day())
            .is_ok()
    );
    assert_eq!(
        blocked.validate_parliament_state_at("AAA", &debate(1), day()),
        Err(ParliamentBlock::UnsupportedSpecial)
    );
    for tag in ["BBB", "CCC", "DDD"] {
        assert!(
            w.ordinary_parliament_status(tag, day(), None).is_err(),
            "{tag}"
        );
    }
    assert_eq!(w.has_parliament("CCC"), Some(true));
    assert!(
        w.validate_parliament_state_at(
            "AAA",
            &ParliamentState {
                seats: [2].into(),
                ..state
            },
            day()
        )
        .is_err()
    );
    let mut relations = DiplomacyState::default();
    relations.add_subject("BBB", "AAA", SubjectKind::Vassal);
    assert_eq!(
        w.with_diplomacy(relations)
            .ordinary_parliament_status("AAA", day(), None),
        Err(ParliamentBlock::Subject)
    );
}

#[test]
fn private_row_requires_an_object_and_unique_seats_and_votes() {
    let valid = serde_json::to_string(&debate(1)).unwrap();
    assert_eq!(
        serde_json::from_str::<ParliamentState>(&valid).unwrap(),
        debate(1)
    );
    let vote = r#""1":{"opposed":{"bribe_id":"fee"}}"#;
    for malformed in [
        valid.replacen(vote, &format!("{vote},{vote}"), 1),
        valid.replace("[1]", "[1,1]"),
        valid.replace(r#""bribe_id":"fee""#, ""),
        valid.replace(r#""revision":3"#, r#""revision":3,"extra":false"#),
        r#"[0,[],"idle"]"#.into(),
    ] {
        assert!(
            serde_json::from_str::<ParliamentState>(&malformed).is_err(),
            "{malformed}"
        );
    }
}

#[test]
fn private_phases_roundtrip_and_reject_invalid_votes_and_dates() {
    let world = realm();
    let save = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "game".into(),
        content_root: "game".into(),
        debug_tainted: false,
        opening_date: day(),
        game: SavedGame::capture(&world, &Simulation::new(day()), "AAA"),
    };
    let restore = |state: &ParliamentState| {
        let mut value = json!(save);
        value["game"]["countries"][0]["parliament"] = json!(state);
        SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap())
            .unwrap()
            .game
            .restore(&world)
    };
    let offered = |issues: Vec<String>| ParliamentState {
        phase: ParliamentPhase::Offered {
            drawn_on: day(),
            issues,
        },
        ..debate(1)
    };
    let enacted = |months| ParliamentState {
        phase: ParliamentPhase::Enacted {
            issue_id: "motion".into(),
            passed_on: day(),
            until: day().checked_add_months(months).unwrap(),
        },
        ..debate(1)
    };
    for state in [
        ParliamentState::default(),
        offered(vec!["motion".into()]),
        debate(1),
        enacted(36),
    ] {
        let restored = restore(&state).unwrap();
        assert_eq!(restored.world.country("AAA").unwrap().parliament(), &state);
    }
    for bad in [
        debate(2),
        offered(vec![]),
        offered(vec!["fee".into()]),
        offered(vec!["motion".into(), "motion".into()]),
        enacted(35),
        ParliamentState {
            revision: u64::MAX,
            ..debate(1)
        },
    ] {
        assert!(
            matches!(restore(&bad), Err(SaveError::InvalidParliament)),
            "{bad:?}"
        );
    }
}

#[test]
fn shadow_validates_retained_seats_and_rejects_stale_or_partial_rows() {
    let world = realm();
    let frame = || SeatFrame {
        date: day(),
        humans: &["AAA"],
        events: &[],
    };
    let states = [0, 2, 2, 2, 2];
    let (mut base, mut cursor) =
        world.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &states, frame());
    let (observer, _) =
        world.extract_seat_baseline(SeatSyncTarget::Observer { focus: None }, &states, frame());
    assert!(observer.initial.own.is_none());
    let mut shadow = world.clone();
    base.initial.own.as_mut().unwrap().parliament = None;
    assert!(shadow.apply_authoritative_baseline(&world, &base).is_err());
    base.initial.own.as_mut().unwrap().parliament = Some(debate(1));
    shadow.apply_authoritative_baseline(&world, &base).unwrap();
    let mut patch = world.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
    let clear = |revision| CountryOwnPatch {
        parliament: Some(ParliamentState {
            revision,
            ..Default::default()
        }),
        ..Default::default()
    };
    for rev in [2, 3] {
        patch.own = Some(clear(rev));
        assert!(shadow.apply_authoritative_patch(&world, &patch).is_err());
    }
    patch.own = None;
    patch.provinces.entry(1).or_default().cores = Some(Default::default());
    assert!(shadow.apply_authoritative_patch(&world, &patch).is_err());
    assert_eq!(shadow.country("AAA").unwrap().parliament(), &debate(1));
    assert!(shadow.province(1).unwrap().cores.contains("AAA"));
    patch.own = Some(clear(6));
    shadow.apply_authoritative_patch(&world, &patch).unwrap();
    assert!(shadow.country("AAA").unwrap().parliament().seats.is_empty());
}

fn grant(world: &World, province: u32) -> Command {
    let expected = world
        .quote_parliament_seat("AAA", province, day(), None)
        .unwrap();
    Command::AssignParliamentSeat {
        country: "AAA".into(),
        province,
        expected,
    }
}

fn change_province(w: &mut World, cmd: debug::DebugCommand) {
    let mut sim = Simulation::new(day());
    let mut player = None;
    let mut tainted = false;
    let mut ctx =
        debug::DebugContext::when_enabled(true, w, &mut sim, &mut player, &mut tainted).unwrap();
    debug::execute_debug(&mut ctx, cmd).unwrap();
}

#[test]
fn historical_seats_increase_owner_pools_without_paying_or_rewarding_occupiers() {
    let mut w = make_realm(true);
    let income = |w: &World, id| {
        (
            w.province_annual_tax(id).unwrap(),
            w.province_annual_production(id).unwrap(),
        )
    };
    let home = income(&w, 1);
    let foreign = income(&w, 5);
    let skipped = w.install_opening_parliament_history(
        &[(1, true), (3, true), (5, true), (6, false)].into(),
        day(),
    );
    assert_eq!(skipped, [(3, "unsupported_special")]);
    let c = w.country("AAA").unwrap();
    assert_eq!(c.parliament().seats, [1, 5].into());
    assert_eq!(c.absolutism_milli, 10_000);
    assert_eq!(c.parliament().revision, 0);
    assert!(income(&w, 1).0 > home.0 && income(&w, 1).1 > home.1);
    assert_eq!(income(&w, 5), foreign);
    assert_eq!(w.province_manpower(5), Some(150));
    let pool = w.country_manpower("AAA").unwrap();
    assert_eq!(pool.available, 1500);
    assert_eq!(pool.capacity, pool.available);
    assert_eq!(w.sailors("AAA"), (165, 165));
}

#[test]
fn manual_seat_locks_cost_preserves_sailors_and_projects_only_to_owner() {
    let opening = make_realm(true);
    let mut w = opening.clone();
    let frame = || SeatFrame {
        date: day(),
        humans: &["AAA"],
        events: &[],
    };
    let states = [0, 2, 2, 2, 2, 2, 2, 2];
    let (base, mut own) =
        w.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &states, frame());
    let (_, mut other) =
        w.extract_seat_baseline(SeatSyncTarget::Country("BBB".into()), &states, frame());
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    let mut sink = EventSink::default();
    assert_eq!(
        w.quote_parliament_seat("AAA", 5, day(), None),
        Err(ParliamentActionBlock::Eligibility(
            ParliamentBlock::InvalidSeat
        ))
    );
    let command = grant(&w, 1);
    w.execute_with_events(command.clone(), day(), Some(&mut sink))
        .unwrap();
    assert_eq!(
        w.execute_with_events(command, day(), Some(&mut sink))
            .unwrap_err()
            .error_code(),
        "parliament.stale_quote"
    );
    assert_eq!(w.country("AAA").unwrap().absolutism_milli, 9000);
    assert_eq!(w.sailors("AAA"), (110, 125));
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events[0].kind,
        EventKind::ParliamentSeatChanged {
            province: 1,
            seated: true,
            reason: SeatChangeReason::Manual,
            ..
        }
    ));
    let frame = || SeatFrame {
        date: day(),
        humans: &["AAA"],
        events: &events,
    };
    let delta = w.extract_seat_delta(&mut own, frame(), w.change_log(), None);
    let foreign = w.extract_seat_delta(&mut other, frame(), w.change_log(), None);
    assert!(foreign.events.is_empty());
    assert_eq!(delta.events, events);
    shadow.apply_authoritative_patch(&opening, &delta).unwrap();
    assert_eq!(shadow.sailors("AAA"), w.sailors("AAA"));
    assert_eq!(
        shadow.country("AAA").unwrap().parliament(),
        w.country("AAA").unwrap().parliament()
    );
    assert!(
        w.quote_parliament_seat("AAA", 6, day(), None)
            .unwrap()
            .national_bribes_after
    );
    w.execute(grant(&w, 6), day()).unwrap();
    assert_eq!(w.sailors("AAA"), (110, 125));
    let save = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "game".into(),
        content_root: "game".into(),
        debug_tainted: false,
        opening_date: day(),
        game: SavedGame::capture(&w, &Simulation::new(day()), "AAA"),
    };
    let saved = SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap()).unwrap();
    let restored = saved.game.restore(&opening).unwrap().world;
    assert_eq!(restored.sailors("AAA"), (110, 125));
    assert_eq!(restored.country("AAA").unwrap().absolutism_milli, 8000);
    assert_eq!(
        restored.country("AAA").unwrap().parliament().seats,
        [1, 6].into()
    );
}

#[test]
fn foreign_province_modifiers_preserve_public_rates_without_revealing_seats() {
    use debug::protocol::SessionRead;
    let keys = [
        ModifierKey::LocalTaxModifier,
        ModifierKey::LocalProductionEfficiency,
        ModifierKey::LocalManpowerModifier,
        ModifierKey::LocalSailorsModifier,
    ];
    let opening = realm_for(true, "SCO", "FRA");
    let mut rules = opening.government_rules().clone();
    rules.reforms.get_mut("SCO").unwrap().modifiers =
        keys.map(|key| (key, ModifierValue::Permille(25))).into();
    let mut world = opening.with_government_rules(rules);
    let simulation = Simulation::new(day());
    let reports = |world: &World, player| {
        let read = SessionRead {
            world,
            simulation: &simulation,
            player: Some(player),
            events: None,
            status: serde_json::Value::Null,
            country_name: &str::to_owned,
            province_name: &|id| id.to_string(),
        };
        keys.map(|key| {
            let args = [("key".into(), json!(key)), ("province_id".into(), json!(1))]
                .into_iter()
                .collect();
            read.query("modifiers", &args).unwrap()
        })
    };
    let before = reports(&world, "FRA");
    for report in &before {
        assert_eq!(report["restricted"], true);
        assert_eq!(report["permille_total"], 25);
        assert!(report.to_string().contains("government_reform"));
    }
    let expected = world.quote_parliament_seat("SCO", 1, day(), None).unwrap();
    world
        .execute(
            Command::AssignParliamentSeat {
                country: "SCO".into(),
                province: 1,
                expected,
            },
            day(),
        )
        .unwrap();
    for report in reports(&world, "SCO") {
        assert_eq!(report["restricted"], false);
        assert_eq!(report["permille_total"], 525);
        assert!(report.to_string().contains("parliament_seat"));
    }
    // 连同所有明细和汇总比较，避免从剩余的合计或条数反推席位。
    assert_eq!(reports(&world, "FRA"), before);
}

#[test]
fn monthly_vacancy_uses_automatic_action_once_and_skips_inland_sailors() {
    let mut w = make_realm(true);
    let mut sim = Simulation::new(day());
    let mut sink = EventSink::default();
    sim.advance_days(&mut w, 19, None);
    assert!(w.country("AAA").unwrap().parliament().seats.is_empty());
    sim.advance_days_with_events(&mut w, 32, None, Some(&mut sink));
    assert_eq!(w.country("AAA").unwrap().absolutism_milli, 7000);
    assert_eq!(w.country("AAA").unwrap().parliament().seats, [6].into());
    assert_eq!(w.sailors("AAA"), (110, 110));
    assert!(sink.drain().any(|e| matches!(
        e.kind,
        EventKind::ParliamentSeatChanged {
            province: 6,
            reason: SeatChangeReason::Automatic,
            ..
        }
    )));
}

#[test]
fn territory_transfer_and_core_loss_remove_only_the_affected_seats() {
    let w = make_realm(true);
    let mut catalog = w.script_catalog().clone();
    for (id, effect) in [
        (
            "renew",
            vec![
                EffectStmt::RemoveCore(script::ScopeRef::ProvinceId(1)),
                EffectStmt::AddCore(script::ScopeRef::ProvinceId(1)),
            ],
        ),
        (
            "subject",
            vec![EffectStmt::CreateVassal(script::ScopeRef::CountryTag(
                "AAA".into(),
            ))],
        ),
    ] {
        catalog.decisions.insert(
            id.into(),
            script::DecisionDef {
                id: id.into(),
                title_key: id.into(),
                desc_key: id.into(),
                major: false,
                potential: TriggerExpr::Always(true),
                allow: TriggerExpr::Always(true),
                effect,
                ai_will_do: Default::default(),
            },
        );
    }
    let mut w = w.with_script_catalog(catalog);
    for id in [1, 6, 7] {
        w.execute(grant(&w, id), day()).unwrap();
    }
    change_province(
        &mut w,
        debug::DebugCommand::OwnProvince {
            province: 6,
            country: Some("BBB".into()),
            with_core: true,
        },
    );
    assert_eq!(w.country("AAA").unwrap().parliament().seats, [1, 7].into());
    assert!(w.country("BBB").unwrap().parliament().seats.is_empty());
    change_province(
        &mut w,
        debug::DebugCommand::RemoveCore {
            province: 7,
            country: "AAA".into(),
        },
    );
    let seat = w.country("AAA").unwrap().parliament().clone();
    assert_eq!(seat.seats, [1].into());
    let mut sink = EventSink::default();
    for (tag, decision) in [("AAA", "renew"), ("BBB", "subject")] {
        w.execute_with_events(
            Command::EnactDecision {
                country: tag.into(),
                decision_id: decision.into(),
            },
            day(),
            Some(&mut sink),
        )
        .unwrap();
        if decision == "renew" {
            assert_eq!(w.country("AAA").unwrap().parliament(), &seat);
        }
    }
    assert_eq!(
        w.ordinary_parliament_status("AAA", day(), None),
        Err(ParliamentBlock::Subject)
    );
    let row = w.country("AAA").unwrap().parliament();
    assert!(row.seats.is_empty() && row.revision > seat.revision);
    let removed: Vec<_> = sink
        .drain()
        .filter_map(|e| match e.kind {
            EventKind::ParliamentSeatChanged {
                province,
                seated: false,
                reason,
                ..
            } => Some((province, reason)),
            _ => None,
        })
        .collect();
    assert_eq!(removed, [(1, SeatChangeReason::EligibilityLost)]);
    assert_eq!(w.country("AAA").unwrap().absolutism_milli, 7000);
}

fn parliamentary_session(multi: bool, prestige: bool) -> (World, Simulation) {
    use script::{CompareOp, Metric, VariableOp, VariableOperand};
    let w = make_realm(true);
    let mut catalog = w.script_catalog().clone();
    let rules = &mut catalog.parliament_rules;
    rules.params.national_bribe_threshold = Some(3);
    rules.params.backing_pct = Some(Money::ZERO);
    rules.params.decision_pct = Some(Money::from(100));
    rules.params.failure_prestige_milli = Some(-20000);
    rules.params.debate_years = Some(1);
    rules.params.effect_years = Some(1);
    let motion = rules.issues.get_mut("motion").unwrap();
    motion.script.effect = vec![EffectStmt::ChangeGovernmentReformProgress(6000)];
    motion.modifier.push(ParliamentModifier {
        key: "reform_progress_growth".into(),
        amount: Some(Money::new(1, 1)),
        linked: Some((
            ModifierKey::ReformProgressGrowth,
            ModifierValue::Permille(100),
        )),
        generated: None,
    });
    let fee = rules.bribes.get_mut("fee").unwrap();
    let (key, charge) = if prestige {
        (Metric::Prestige, EffectStmt::AddPrestige(-500))
    } else {
        (
            Metric::GovernmentReformProgress,
            EffectStmt::ChangeGovernmentReformProgress(-2000),
        )
    };
    fee.trigger = TriggerExpr::Compare(key, CompareOp::Ge, 10000);
    fee.script.effect = vec![charge];
    rules.hooks.insert(
        "on_parliament_debate_succeeded".into(),
        vec![ParliamentScript {
            effect: vec![EffectStmt::Variable(
                "issues_passed".into(),
                VariableOp::Change,
                VariableOperand::Literal(1000),
            )],
            ..Default::default()
        }],
    );
    for (id, effect) in [
        (
            "supply",
            vec![
                EffectStmt::ChangeGovernmentReformProgress(10000),
                EffectStmt::AddPrestige(11000),
            ],
        ),
        (
            "subject",
            vec![EffectStmt::CreateVassal(script::ScopeRef::CountryTag(
                "AAA".into(),
            ))],
        ),
    ] {
        catalog.decisions.insert(
            id.into(),
            script::DecisionDef {
                id: id.into(),
                title_key: id.into(),
                desc_key: id.into(),
                major: false,
                potential: TriggerExpr::Always(true),
                allow: TriggerExpr::Always(true),
                effect,
                ai_will_do: script::WeightSpec {
                    base_milli: 0,
                    ..Default::default()
                },
            },
        );
    }
    let mut w = w.with_script_catalog(catalog);
    if multi {
        for id in [1, 6] {
            w.execute(grant(&w, id), day()).unwrap();
        }
    }
    let mut sim = Simulation::new(day());
    sim.advance_days(&mut w, 20, None);
    let date = sim.clock().date();
    w.execute(
        Command::EnactDecision {
            country: "AAA".into(),
            decision_id: "supply".into(),
        },
        date,
    )
    .unwrap();
    (w, sim)
}

fn start(w: &World, date: GameDate) -> Command {
    let expected = w
        .quote_parliament_issue("AAA", "motion", date, None)
        .unwrap();
    assert!(expected.bribes.contains("fee"));
    Command::StartParliamentDebate {
        country: "AAA".into(),
        issue_id: "motion".into(),
        expected,
    }
}

fn concede(w: &World, province: u32, date: GameDate) -> Command {
    let expected = w
        .quote_parliament_bribe("AAA", province, "fee", date, None)
        .unwrap();
    Command::ConcedeParliamentSeat {
        country: "AAA".into(),
        province,
        bribe_id: "fee".into(),
        expected,
    }
}

fn passed(w: &World) -> i64 {
    w.script_state().variable(
        &script::ScopeContext::country("AAA").current,
        "issues_passed",
    )
}

fn reload(w: &World, sim: &Simulation, opening: &World) -> RestoredGame {
    let save = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "game".into(),
        content_root: "game".into(),
        debug_tainted: false,
        opening_date: day(),
        game: SavedGame::capture(w, sim, "AAA"),
    };
    SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap())
        .unwrap()
        .game
        .restore(opening)
        .unwrap()
}

#[test]
fn single_seat_concession_commits_once_and_reconnects_privately() {
    use DebateChangeReason as Reason;
    let (mut w, sim) = parliamentary_session(false, false);
    let date = sim.clock().date();
    let opening = w.clone();
    let states = [0, 2, 2, 2, 2, 2, 2, 2];
    let frame = |events| SeatFrame {
        date,
        humans: &["AAA"],
        events,
    };
    let (base, mut own) =
        w.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &states, frame(&[]));
    let (_, mut other) =
        w.extract_seat_baseline(SeatSyncTarget::Country("BBB".into()), &states, frame(&[]));
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    let mut sink = EventSink::default();
    let open = start(&w, date);
    w.execute_with_events(open.clone(), date, Some(&mut sink))
        .unwrap();
    assert_eq!(
        w.execute_with_events(open, date, Some(&mut sink))
            .unwrap_err()
            .error_code(),
        "parliament.stale_quote"
    );
    assert_eq!(passed(&w), 0);
    let payment = concede(&w, 6, date);
    let mut stale = payment.clone();
    if let Command::ConcedeParliamentSeat { expected, .. } = &mut stale {
        expected.halved = true;
    }
    assert_eq!(
        w.execute_with_events(stale, date, Some(&mut sink))
            .unwrap_err()
            .error_code(),
        "parliament.stale_quote"
    );
    let mut restored = reload(&w, &sim, &opening);
    assert_eq!(concede(&restored.world, 6, date), payment);
    let before = restored.world.country("AAA").unwrap().reform_progress_milli;
    restored
        .world
        .execute_with_events(payment.clone(), date, Some(&mut sink))
        .unwrap();
    assert_eq!(
        restored
            .world
            .execute_with_events(payment, date, Some(&mut sink))
            .unwrap_err()
            .error_code(),
        "parliament.stale_quote"
    );
    let w = &restored.world;
    assert_eq!(
        w.country("AAA").unwrap().reform_progress_milli,
        before + 4000
    );
    assert_eq!(passed(w), 1000);
    assert!(
        matches!(w.country("AAA").unwrap().parliament().phase,ParliamentPhase::Enacted{passed_on,..} if passed_on==date)
    );
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(
        events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::ParliamentDebateChanged {
                    reason, province, ..
                } => Some((reason, province)),
                _ => None,
            })
            .collect::<Vec<_>>(),
        [
            (Reason::Started, None),
            (Reason::Conceded, Some(6)),
            (Reason::Passed, None)
        ]
    );
    let delta = w.extract_seat_delta(&mut own, frame(&events), w.change_log(), None);
    assert_eq!(delta.events, events);
    let foreign = w.extract_seat_delta(&mut other, frame(&events), w.change_log(), None);
    assert!(foreign.events.is_empty());
    shadow.apply_authoritative_patch(&opening, &delta).unwrap();
    let owner = |world: &World| world.country("AAA").unwrap().parliament().clone();
    assert_eq!(owner(&shadow), owner(w));
    let (rejoin, _) =
        w.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &states, frame(&[]));
    shadow
        .apply_authoritative_baseline(&opening, &rejoin)
        .unwrap();
    assert_eq!(owner(&shadow), owner(w));
    let mut after = reload(w, &sim, &opening);
    let rate = |w: &World| {
        w.country_modifier_breakdown("AAA", ModifierKey::ReformProgressGrowth)
            .unwrap()
            .permille_total
    };
    assert_eq!(rate(&after.world), rate(&opening) + 100);
    after.simulation.advance_days(&mut after.world, 364, None);
    assert_eq!(rate(&after.world), rate(&opening) + 100);
    after
        .simulation
        .advance_days_with_events(&mut after.world, 1, None, Some(&mut sink));
    assert_eq!(rate(&after.world), rate(&opening));
    assert_eq!(passed(&after.world), 1000);
    assert!(sink.drain().any(|e| matches!(
        e.kind,
        EventKind::ParliamentDebateChanged {
            reason: Reason::Expired,
            ..
        }
    )));
}

#[test]
fn multiple_seats_wait_for_the_vote_and_interrupt_before_losing_seats() {
    let (mut w, mut sim) = parliamentary_session(true, true);
    let date = sim.clock().date();
    w.execute(start(&w, date), date).unwrap();
    let mut failed = w.clone();
    let mut interrupted = w.clone();
    let mut sink = EventSink::default();
    let before = w.country("AAA").unwrap().prestige_milli;
    for id in [1, 6] {
        let pay = concede(&w, id, date);
        w.execute(pay.clone(), date).unwrap();
        assert!(w.execute(pay, date).is_err());
        assert_eq!(
            w.country("AAA").unwrap().prestige_milli,
            before - 500 * (if id == 1 { 1 } else { 2 })
        );
        assert!(matches!(
            w.country("AAA").unwrap().parliament().phase,
            ParliamentPhase::Debating { .. }
        ));
    }
    let mut lost = w.clone();
    change_province(
        &mut lost,
        debug::DebugCommand::RemoveCore {
            province: 6,
            country: "AAA".into(),
        },
    );
    assert!(
        matches!(&lost.country("AAA").unwrap().parliament().phase,ParliamentPhase::Debating{votes,..} if votes.len()==1 && votes[&1]==SeatVote::Backing)
    );
    interrupted
        .execute_with_events(
            Command::EnactDecision {
                country: "BBB".into(),
                decision_id: "subject".into(),
            },
            date,
            Some(&mut sink),
        )
        .unwrap();
    let events: Vec<_> = sink.drain().map(|e| e.kind).collect();
    let private: Vec<_> = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                EventKind::ParliamentDebateChanged { .. } | EventKind::ParliamentSeatChanged { .. }
            )
        })
        .collect();
    assert!(matches!(
        private.as_slice(),
        [
            EventKind::ParliamentDebateChanged {
                reason: DebateChangeReason::Interrupted,
                ..
            },
            EventKind::ParliamentSeatChanged { province: 1, .. },
            EventKind::ParliamentSeatChanged { province: 6, .. }
        ]
    ));
    assert_eq!(interrupted.country("AAA").unwrap().prestige_milli, before);
    let mut loser = sim.clone();
    sim.advance_days(&mut w, 364, None);
    assert_eq!(passed(&w), 0);
    sim.advance_days(&mut w, 1, None);
    assert_eq!(passed(&w), 1000);
    loser.advance_days_with_events(&mut failed, 365, None, Some(&mut sink));
    assert_eq!(passed(&failed), 0);
    assert!(matches!(
        failed.country("AAA").unwrap().parliament().phase,
        ParliamentPhase::Idle
    ));
    assert!(failed.country("AAA").unwrap().prestige_milli < 0);
    assert_eq!(
        sink.drain()
            .filter(|e| matches!(
                e.kind,
                EventKind::ParliamentDebateChanged {
                    reason: DebateChangeReason::Failed,
                    ..
                }
            ))
            .count(),
        1
    );
}

#[test]
fn rejected_passage_leaves_payment_votes_and_companion_writes_untouched() {
    let (mut w, sim) = parliamentary_session(false, false);
    let date = sim.clock().date();
    w.execute(start(&w, date), date).unwrap();
    let pay = concede(&w, 6, date);
    let before = w.country("AAA").unwrap().reform_progress_milli;
    let old = w.country("AAA").unwrap().parliament().clone();
    let mut sink = EventSink::default();
    let mut catalog = w.script_catalog().clone();
    catalog
        .parliament_rules
        .issues
        .get_mut("motion")
        .unwrap()
        .script
        .effect = vec![EffectStmt::ChangeGovernmentReformProgress(i64::MAX)];
    let mut broken = w.clone().with_script_catalog(catalog);
    assert!(
        broken
            .execute_with_events(pay.clone(), date, Some(&mut sink))
            .is_err()
    );
    assert_eq!(broken.country("AAA").unwrap().reform_progress_milli, before);
    assert_eq!(broken.country("AAA").unwrap().parliament(), &old);
    assert_eq!(passed(&broken), 0);
    assert_eq!(sink.latest_seq(), 0);

    let mut catalog = w.script_catalog().clone();
    let mut decision = catalog.decisions["supply"].clone();
    decision.id = "external".into();
    decision.allow = TriggerExpr::HasActiveDebate;
    decision.effect = vec![
        EffectStmt::AddPrestige(1000),
        EffectStmt::UnsupportedNamed("end_current_debate".into()),
    ];
    catalog.decisions.insert(decision.id.clone(), decision);
    let mut w = w.with_script_catalog(catalog);
    let prestige = w.country("AAA").unwrap().prestige_milli;
    let invalid = Command::EnactDecision {
        country: "AAA".into(),
        decision_id: "external".into(),
    };
    assert!(
        w.execute_with_events(invalid, date, Some(&mut sink))
            .is_err()
    );
    assert_eq!(w.country("AAA").unwrap().prestige_milli, prestige);
    assert_eq!(sink.latest_seq(), 0);
    w.execute_with_events(pay, date, Some(&mut sink)).unwrap();
    assert_eq!(passed(&w), 1000);
    assert_eq!(sink.latest_seq(), 2);
}

#[test]
fn parliament_ai_fills_only_vacancies_and_respects_human_seats() {
    let opening = make_realm(true);
    for (player, reason, remaining) in [
        (None, SeatChangeReason::Automatic, 7000),
        (Some("AAA"), SeatChangeReason::Automatic, 7000),
        (Some("BBB"), SeatChangeReason::Manual, 9000),
    ] {
        let mut world = opening.clone();
        let mut sink = EventSink::default();
        Simulation::new(day()).advance_days_with_events(&mut world, 51, player, Some(&mut sink));
        let owner = world.country("AAA").unwrap();
        assert_eq!(owner.absolutism_milli, remaining);
        assert_eq!(owner.parliament().seats, [6].into());
        let grants: Vec<_> = sink
            .drain()
            .filter_map(|e| match e.kind {
                EventKind::ParliamentSeatChanged {
                    country,
                    province,
                    reason,
                    ..
                } => Some((country, province, reason)),
                _ => None,
            })
            .collect();
        assert_eq!(grants, [("AAA".into(), 6, reason)]);
    }
}

#[test]
fn parliament_ai_handoff_requotes_and_resumes_without_double_payment() {
    let (mut w, mut sim) = parliamentary_session(false, false);
    let opening = w.clone();
    let state = |w: &World| w.country("AAA").unwrap().parliament().clone();
    let balance = |w: &World| w.country("AAA").unwrap().reform_progress_milli;
    sim.advance_days(&mut w, 31, None);
    sim.advance_days(&mut w, 31, Some("AAA"));
    assert_eq!(state(&w), state(&opening));
    let mut restored = reload(&w, &sim, &opening);
    let mut replay = w.clone();
    let mut repeat = sim.clone();
    let mut idle = w.clone();
    sim.clone().advance_days(&mut idle, 28, None);
    let mut sink = EventSink::default();
    sim.advance_days_observe_with_events(&mut w, 28, Some(&mut sink));
    repeat.advance_days_observe_with_events(&mut replay, 28, None);
    restored
        .simulation
        .advance_days_observe_with_events(&mut restored.world, 28, None);
    for result in [&w, &replay, &restored.world] {
        assert_eq!(passed(result), 1000);
        assert_eq!(balance(result), balance(&idle) + 4000);
        assert_eq!(state(result), state(&w));
    }
    let events: Vec<_> = sink
        .drain()
        .filter(|e| matches!(e.kind, EventKind::ParliamentDebateChanged { .. }))
        .collect();
    assert_eq!(events.len(), 3);
    let frame = || SeatFrame {
        date: sim.clock().date(),
        humans: &[],
        events: &events,
    };
    let visible = |tag: &str| {
        w.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &[0, 2, 2, 2, 2, 2, 2, 2],
            frame(),
        )
        .0
        .initial
        .events
    };
    assert_eq!(visible("AAA"), events);
    assert!(visible("BBB").is_empty());
    sim.advance_days(&mut w, 31, Some("BBB"));
    assert_eq!(passed(&w), 1000);
    assert_eq!(state(&w), state(&replay));
}

#[test]
fn parliament_ai_rechecks_remaining_votes_after_control_and_balance_changes() {
    let (w, mut sim) = parliamentary_session(true, false);
    let mut rules = *w.government_progress_rules();
    rules.yearly_base_progress_milli = 0;
    let mut w = w.with_government_progress_rules(rules);
    let date = sim.clock().date();
    w.execute(start(&w, date), date).unwrap();
    // 同一反对票仍可合法支付，但价格会耗掉大部分余额。
    let mut expensive = w.script_catalog().clone();
    expensive
        .parliament_rules
        .bribes
        .get_mut("fee")
        .unwrap()
        .script
        .effect = vec![EffectStmt::ChangeGovernmentReformProgress(-9000)];
    let mut costly = w.clone().with_script_catalog(expensive);
    assert!(
        costly
            .quote_parliament_bribe("AAA", 1, "fee", date, Some(&["BBB"]))
            .is_ok()
    );
    sim.clone().advance_days(&mut costly, 31, Some("BBB"));
    assert_eq!(
        costly.country("AAA").unwrap().parliament(),
        w.country("AAA").unwrap().parliament()
    );
    let stale = concede(&w, 6, date);
    let owner = |w: &World| w.country("AAA").unwrap().clone();
    let before = owner(&w).reform_progress_milli;
    sim.advance_days(&mut w, 31, Some("BBB"));
    let paid = owner(&w);
    let ParliamentPhase::Debating { votes, .. } = &paid.parliament().phase else {
        panic!()
    };
    assert_eq!(votes[&1], SeatVote::Backing);
    assert!(matches!(votes[&6], SeatVote::Opposed { .. }));
    assert_eq!(paid.reform_progress_milli, before - 2000);
    assert_eq!(
        w.execute(stale, sim.clock().date())
            .unwrap_err()
            .error_code(),
        "parliament.stale_quote"
    );
    assert_eq!(
        w.quote_parliament_bribe("AAA", 6, "fee", sim.clock().date(), Some(&["BBB"])),
        Err(DebateBlock::InsufficientProgress)
    );
    sim.advance_days(&mut w, 31, Some("BBB"));
    assert_eq!(owner(&w).parliament(), paid.parliament());
    assert_eq!(owner(&w).reform_progress_milli, paid.reform_progress_milli);
    w.execute(
        Command::EnactDecision {
            country: "AAA".into(),
            decision_id: "supply".into(),
        },
        sim.clock().date(),
    )
    .unwrap();
    sim.advance_days(&mut w, 28, Some("AAA"));
    assert_eq!(owner(&w).parliament(), paid.parliament());
    let funded = owner(&w).reform_progress_milli;
    sim.advance_days(&mut w, 31, Some("BBB"));
    let final_row = owner(&w);
    assert_eq!(final_row.reform_progress_milli, funded - 2000);
    assert!(
        matches!(&final_row.parliament().phase,ParliamentPhase::Debating{votes,..} if votes.values().all(|v|*v==SeatVote::Backing))
    );
}
