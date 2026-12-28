// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    CelestialRules, Command, Country, DiplomacyRules, DiplomacyState, GameDate, Money,
    OpinionModifier, OpinionModifierKind, Province, ProvinceKind, World,
    script::{
        DiplomaticScore, DiplomaticScoreArithmetic as Arithmetic, DiplomaticScoreOp as Op,
        DiplomaticScoreValue as Value, ScopeRef, ScriptCatalog, TributaryRules, TriggerExpr,
    },
};

fn scenario() -> (World, GameDate) {
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_historical_friend("BBB", "AAA");
    let world = World::new(
        [Country::new("AAA"), Country::new("BBB")],
        Default::default(),
        [],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy);
    (world, GameDate::new(1444, 11, 11).unwrap())
}

fn arithmetic(operation: Arithmetic, operand: Value) -> Op {
    Op::Arithmetic {
        variable: "ai_value".into(),
        operation,
        operand,
    }
}

fn landed_scenario() -> World {
    let countries = [("AAA", 1), ("BBB", 2)].map(|(tag, capital)| {
        let mut country = Country::new(tag);
        country.capital = Some(capital);
        country
    });
    let provinces = [(1, "AAA"), (2, "BBB"), (3, "AAA")].map(|(id, owner)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(owner.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (id, province)
    });
    World::new(
        countries,
        provinces.into(),
        [1, 2, 3],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
}

fn recipient_query(name: &str) -> DiplomaticScore {
    DiplomaticScore {
        limit: TriggerExpr::Always(true),
        operations: vec![Op::Export {
            variable: "ai_value".into(),
            value: Value::Query(name.into()),
            who: Some("FROM".into()),
            with: Some("ROOT".into()),
        }],
    }
}

#[test]
fn scores_use_recipient_opinion_and_run_local_arithmetic_in_order() {
    let (world, date) = scenario();
    let score = DiplomaticScore {
        limit: TriggerExpr::Scope(ScopeRef::From, Box::new(TriggerExpr::Ai)),
        operations: vec![
            Op::Export {
                variable: "relation".into(),
                value: Value::Query("opinion".into()),
                who: Some("FROM".into()),
                with: Some("THIS".into()),
            },
            arithmetic(Arithmetic::Set, Value::Variable("relation".into())),
            arithmetic(Arithmetic::Subtract, Value::Literal(Money::from(5))),
            arithmetic(Arithmetic::Multiply, Value::Literal(Money::from(2))),
            arithmetic(Arithmetic::Divide, Value::Literal(Money::from(4))),
            arithmetic(Arithmetic::Add, Value::Literal(Money::new(125, 3))),
        ],
    };
    assert_eq!(
        world.diplomatic_score("AAA", "BBB", &score, date, Some(&["AAA"])),
        Some(Money::new(10_125, 3))
    );
    assert_eq!(
        world.diplomatic_score("BBB", "AAA", &score, date, Some(&[])),
        Some(Money::new(-2_375, 3))
    );
    assert_eq!(
        world.diplomatic_score("AAA", "BBB", &score, date, Some(&["BBB"])),
        Some(Money::ZERO)
    );
}

#[test]
fn scores_distinguish_inactive_limits_from_unknown_or_invalid_programs() {
    let (world, date) = scenario();
    let mut score = DiplomaticScore {
        limit: TriggerExpr::Always(true),
        operations: vec![Op::Export {
            variable: "ai_value".into(),
            value: Value::Literal(Money::ONE),
            who: None,
            with: None,
        }],
    };
    let evaluate =
        |score: &DiplomaticScore| world.diplomatic_score("AAA", "BBB", score, date, None);
    assert_eq!(evaluate(&score), Some(Money::ONE));

    score
        .operations
        .push(arithmetic(Arithmetic::Divide, Value::Literal(Money::ZERO)));
    assert_eq!(evaluate(&score), None);
    score.limit = TriggerExpr::Always(false);
    assert_eq!(evaluate(&score), Some(Money::ZERO));

    score.operations.truncate(1);
    score.limit = TriggerExpr::Unsupported;
    assert_eq!(evaluate(&score), None);
    score.limit = TriggerExpr::Always(true);
    score.operations[0] = Op::Export {
        variable: "ai_value".into(),
        value: Value::Query("unknown_value".into()),
        who: None,
        with: None,
    };
    assert_eq!(evaluate(&score), None);
}

#[test]
fn trust_score_applies_tributary_penalty_only_toward_the_departing_country() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut diplomacy = DiplomacyState::default();
    assert!(diplomacy.add_opening_tributary("AAA", "BBB"));
    let mut world = landed_scenario()
        .with_diplomacy(diplomacy)
        .with_diplomacy_rules(DiplomacyRules {
            normal_trust_equilibrium: 61,
            subject_trust_equilibrium: 74,
            ..Default::default()
        })
        .with_script_catalog(ScriptCatalog {
            celestial_rules: CelestialRules {
                enabled: true,
                ..Default::default()
            },
            tributary_rules: TributaryRules {
                voluntary: true,
                broke_free: Some(OpinionModifier {
                    kind: OpinionModifierKind::TributaryBrokeFree,
                    value_milli: -1_000,
                    yearly_decay_milli: 0,
                    max_abs_milli: 1_000,
                }),
                decline_trust: Some(-17),
                break_stability: Some(-1),
                truce_years: Some(2),
                ..Default::default()
            },
            ..Default::default()
        });
    let score = recipient_query("trust");
    let trust = |world: &World, actor, recipient| {
        world.diplomatic_score(actor, recipient, &score, date, None)
    };
    assert_eq!(trust(&world, "BBB", "AAA"), Some(Money::from(74)));
    assert_eq!(trust(&world, "AAA", "BBB"), Some(Money::from(74)));
    world
        .execute(
            Command::BreakTributary {
                actor: "BBB".into(),
                target: "AAA".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(trust(&world, "BBB", "AAA"), Some(Money::from(44)));
    assert_eq!(trust(&world, "AAA", "BBB"), Some(Money::from(61)));
}

#[test]
fn border_score_uses_shared_edges_or_nearest_owned_land_across_map_wrap() {
    use std::num::NonZeroU32;

    let date = GameDate::new(1444, 11, 11).unwrap();
    let score = recipient_query("border_distance");
    let distance = |world: &World| world.diplomatic_score("AAA", "BBB", &score, date, None);
    let world = landed_scenario();
    let touching = world
        .clone()
        .with_visibility_map([(1, 2)], Default::default());
    assert_eq!(distance(&touching), Some(Money::ZERO));

    let speed = NonZeroU32::new(1).unwrap();
    let incomplete =
        world
            .clone()
            .with_diplomat_travel(100, [(1, [50, 20]), (2, [2, 23])].into(), speed);
    assert_eq!(distance(&incomplete), None);
    let complete = world.with_diplomat_travel(
        100,
        [(1, [50, 20]), (2, [2, 23]), (3, [98, 20])].into(),
        speed,
    );
    assert_eq!(distance(&complete), Some(Money::from(5)));
}
