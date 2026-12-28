// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Country, DiplomacyError, DiplomatTask, EventSink, GameDate, Money, World,
    script::{
        DiplomaticAiEntry, DiplomaticScore, DiplomaticScoreOp, DiplomaticScoreValue, EffectStmt,
        ScopeRef, ScriptCatalog, ScriptedDiplomaticAction, TriggerExpr,
    },
};

const ACTION: &str = "share_survey";

fn action(score: i32) -> ScriptedDiplomaticAction {
    ScriptedDiplomaticAction {
        category: "exchange".into(),
        require_acceptance: true,
        is_visible: TriggerExpr::Scope(ScopeRef::From, Box::new(TriggerExpr::Tag("BBB".into()))),
        is_allowed: TriggerExpr::Scope(
            ScopeRef::From,
            Box::new(TriggerExpr::HasCountryFlag("welcomes_survey".into())),
        ),
        on_accept: vec![EffectStmt::Scope(
            ScopeRef::From,
            vec![
                EffectStmt::AddTreasury(6_000),
                EffectStmt::ClrCountryFlag("welcomes_survey".into()),
            ],
        )],
        on_decline: vec![EffectStmt::AddTreasury(2_000)],
        ai_will_do: TriggerExpr::Ai,
        ai_acceptance: vec![DiplomaticAiEntry {
            name: "SURVEY_VALUE".into(),
            score: DiplomaticScore {
                limit: TriggerExpr::Always(true),
                operations: vec![DiplomaticScoreOp::Export {
                    variable: "ai_value".into(),
                    value: DiplomaticScoreValue::Literal(Money::from(score)),
                    who: None,
                    with: None,
                }],
            },
        }],
    }
}

fn scenario(action: ScriptedDiplomaticAction) -> (World, GameDate) {
    let mut catalog = ScriptCatalog::default();
    catalog
        .scripted_diplomatic_actions
        .insert(ACTION.into(), action);
    let world = World::new(
        [Country::new("AAA"), Country::new("BBB")],
        Default::default(),
        [],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_script_catalog(catalog)
    .with_initial_country_flags([("BBB".into(), ["welcomes_survey".into()].into())].into());
    (world, GameDate::new(1444, 11, 11).unwrap())
}

fn treasury(world: &World, country: &str) -> Money {
    world.country(country).unwrap().finances.treasury()
}

#[test]
fn scripted_action_rechecks_recipient_requirements_and_sends_a_diplomat() {
    let (mut world, date) = scenario(action(15));
    let humans = Some(&[][..]);
    let quote = world.quote_scripted_action("AAA", "BBB", ACTION, date, humans);
    assert!(quote.visible && quote.allowed && quote.ai_will_do);
    assert_eq!(quote.score, Some(Money::from(15)));
    assert_eq!(
        quote.factors,
        [("SURVEY_VALUE".to_owned(), Money::from(15))]
    );
    assert!(
        !world
            .quote_scripted_action("BBB", "AAA", ACTION, date, humans)
            .visible
    );
    let before = treasury(&world, "BBB");
    world
        .resolve_scripted_action("AAA", "BBB", ACTION, false, date, humans, None)
        .unwrap();
    assert_eq!(treasury(&world, "BBB"), before + Money::from(6));
    let pool = world.diplomacy().diplomat_pool("AAA");
    assert!(pool.tasks().iter().any(|task| matches!(
        task, DiplomatTask::Returning { arrives_on } if *arrives_on > date
    )));
    let quote = world.quote_scripted_action("AAA", "BBB", ACTION, date, humans);
    assert!(quote.visible && !quote.allowed);
    assert_eq!(
        world.resolve_scripted_action("AAA", "BBB", ACTION, true, date, humans, None),
        Err(DiplomacyError::ScriptRequirements),
    );
    assert_eq!(world.diplomacy().diplomat_pool("AAA"), pool);
}

#[test]
fn ai_decline_and_human_acceptance_run_different_scoped_effects() {
    let (world, date) = scenario(action(-3));
    let actor_treasury = treasury(&world, "AAA");
    let target_treasury = treasury(&world, "BBB");
    let mut ai = world.clone();
    let ai_quote = ai.quote_scripted_action("AAA", "BBB", ACTION, date, Some(&[]));
    assert!(ai_quote.allowed);
    assert_eq!(
        ai_quote.reason.as_deref(),
        Some(DiplomacyError::Refused.error_code())
    );
    ai.resolve_scripted_action("AAA", "BBB", ACTION, true, date, Some(&[]), None)
        .unwrap();
    assert_eq!(treasury(&ai, "AAA"), actor_treasury + Money::from(2));
    assert_eq!(treasury(&ai, "BBB"), target_treasury);

    let mut human = world;
    let humans = Some(&["BBB"][..]);
    let human_quote = human.quote_scripted_action("AAA", "BBB", ACTION, date, humans);
    assert!(human_quote.require_acceptance && human_quote.allowed);
    assert_eq!(human_quote.score, None);
    human
        .resolve_scripted_action("AAA", "BBB", ACTION, true, date, humans, None)
        .unwrap();
    assert_eq!(treasury(&human, "AAA"), actor_treasury);
    assert_eq!(treasury(&human, "BBB"), target_treasury + Money::from(6));
}

#[test]
fn unknown_requirements_and_effects_do_not_spend_diplomats_or_apply_partial_effects() {
    let mut unknown = action(15);
    unknown.is_allowed = TriggerExpr::Unsupported;
    let (world, date) = scenario(unknown);
    assert!(
        !world
            .quote_scripted_action("AAA", "BBB", ACTION, date, Some(&[]))
            .allowed
    );

    let mut unknown = action(15);
    unknown
        .on_accept
        .push(EffectStmt::UnsupportedNamed("unknown_effect".into()));
    let (mut world, date) = scenario(unknown);
    let mut events = EventSink::for_commit();
    let pool = world.diplomacy().diplomat_pool("AAA");
    let before = treasury(&world, "BBB");
    let quote = world.quote_scripted_action("AAA", "BBB", ACTION, date, Some(&[]));
    assert!(quote.visible && !quote.allowed);
    assert!(matches!(
        world.resolve_scripted_action(
            "AAA",
            "BBB",
            ACTION,
            true,
            date,
            Some(&[]),
            Some(&mut events)
        ),
        Err(DiplomacyError::ScriptEffect(_)),
    ));
    assert_eq!(world.diplomacy().diplomat_pool("AAA"), pool);
    assert_eq!(treasury(&world, "BBB"), before);
    assert_eq!(events.latest_seq(), 0);
}

#[test]
fn scripted_invitation_runs_only_the_recipient_choice_and_rechecks_requirements() {
    use augustus_core::{
        Command, DiplomaticOfferKind, Province, ProvinceKind, Simulation,
        lockstep::{Host, Proposal, Seat},
        script::DecisionDef,
    };

    const WITHDRAW: &str = "withdraw_survey_permission";
    let mut catalog = ScriptCatalog::default();
    catalog
        .scripted_diplomatic_actions
        .insert(ACTION.into(), action(-3));
    catalog.decisions.insert(
        WITHDRAW.into(),
        DecisionDef {
            id: WITHDRAW.into(),
            title_key: WITHDRAW.into(),
            desc_key: WITHDRAW.into(),
            major: false,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            effect: vec![EffectStmt::ClrCountryFlag("welcomes_survey".into())],
            ai_will_do: Default::default(),
        },
    );
    let date = GameDate::new(1444, 11, 11).unwrap();
    let provinces = [(1, "AAA"), (2, "BBB")].map(|(id, tag)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (id, province)
    });
    let initial = World::new(
        [Country::new("AAA"), Country::new("BBB")],
        provinces.into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_visibility_map([], [("AAA".into(), vec![2])].into())
    .with_script_catalog(catalog)
    .with_initial_country_flags([("BBB".into(), ["welcomes_survey".into()].into())].into());
    let balances = |world: &World| (treasury(world, "AAA"), treasury(world, "BBB"));
    let before = balances(&initial);
    let send = Command::SendScriptedAction {
        actor: "AAA".into(),
        target: "BBB".into(),
        id: ACTION.into(),
    };

    for (ai, choice) in [(false, Some(true)), (true, Some(false)), (true, None)] {
        let mut world = initial.clone();
        let seats = [(1, "AAA"), (2, "BBB")].map(|(n, tag)| {
            (
                n,
                Seat {
                    country: tag.into(),
                    peer: Some(n),
                },
            )
        });
        let mut host = Host::new(&mut world, 1, seats.into(), ai, 0).unwrap();
        let mut sim = Simulation::new(date);
        let mut submit = |world: &mut World, seat, sequence, command| {
            host.submit(
                seat,
                Proposal {
                    generation: 1,
                    seat,
                    sequence,
                    command,
                },
            )
            .unwrap();
            let (_, outcome) = host
                .seal(world, &mut sim, vec![], false, &mut EventSink::for_commit())
                .unwrap();
            outcome.receipts.into_iter().next().unwrap().result
        };
        let idle = world.diplomacy().diplomat_pool("AAA");
        submit(&mut world, 1, 1, send.clone()).unwrap();
        assert_eq!(balances(&world), before);
        let sent = world.diplomacy().diplomat_pool("AAA");
        assert_ne!(sent, idle);
        let offer = world.diplomatic_inbox("BBB", date).next().unwrap();
        assert_eq!(offer.kind, DiplomaticOfferKind::Scripted(ACTION.into()));
        let id = offer.id;
        assert!(world.diplomatic_inbox("AAA", date).next().is_none());
        let reply = |accept| Command::RespondDiplomaticOffer {
            actor: "BBB".into(),
            offer_id: id,
            accept,
        };

        if let Some(accept) = choice {
            submit(&mut world, 2, 1, reply(accept)).unwrap();
            let expected = if accept {
                (before.0, before.1 + Money::from(6))
            } else {
                (before.0 + Money::from(2), before.1)
            };
            assert_eq!(balances(&world), expected);
        } else {
            submit(
                &mut world,
                2,
                1,
                Command::EnactDecision {
                    country: "BBB".into(),
                    decision_id: WITHDRAW.into(),
                },
            )
            .unwrap();
            assert_eq!(
                submit(&mut world, 2, 2, reply(true))
                    .unwrap_err()
                    .error_code(),
                DiplomacyError::ScriptRequirements.error_code(),
            );
            submit(&mut world, 2, 3, reply(false)).unwrap();
            assert_eq!(balances(&world), before);
        }
        assert!(world.diplomatic_inbox("BBB", date).next().is_none());
        assert_eq!(world.diplomacy().diplomat_pool("AAA"), sent);
    }

    let mut world = initial;
    let mut host = Host::local(&mut world, 1, Some("AAA")).unwrap();
    host.submit(
        1,
        Proposal {
            generation: 1,
            seat: 1,
            sequence: 1,
            command: send,
        },
    )
    .unwrap();
    let (_, outcome) = host
        .seal(
            &mut world,
            &mut Simulation::new(date),
            vec![],
            false,
            &mut EventSink::for_commit(),
        )
        .unwrap();
    outcome.receipts.into_iter().next().unwrap().result.unwrap();
    assert!(world.diplomatic_inbox("BBB", date).next().is_none());
    assert_eq!(balances(&world), (before.0 + Money::from(2), before.1));
}
