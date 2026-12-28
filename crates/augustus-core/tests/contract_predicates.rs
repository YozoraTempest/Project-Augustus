// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Command, CommandOutcome, Country, GameDate, Money, World,
    script::{
        CompareOp, DecisionDef, EffectStmt, Evaluator, Metric, ScopeContext, ScriptCatalog,
        TriggerExpr,
    },
};

#[test]
fn military_effects_clamp_to_country_bounds_and_update_the_next_branch() {
    let mut rules = common::military_rules();
    rules.max_army_professionalism = Money::new(63, 2);
    let mut catalog = ScriptCatalog::default();
    catalog.decisions.insert(
        "drill".into(),
        DecisionDef {
            id: "drill".into(),
            title_key: "drill".into(),
            desc_key: "drill_desc".into(),
            major: false,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            effect: vec![
                EffectStmt::AddArmyTradition(Money::from(150)),
                EffectStmt::AddArmyProfessionalism(Money::ONE),
                EffectStmt::If {
                    branches: vec![(
                        TriggerExpr::And(vec![
                            TriggerExpr::Compare(Metric::ArmyTradition, CompareOp::Eq, 100_000_000),
                            TriggerExpr::Compare(
                                Metric::ArmyProfessionalism,
                                CompareOp::Eq,
                                630_000,
                            ),
                        ]),
                        vec![
                            EffectStmt::AddArmyTradition(Money::from(-120)),
                            EffectStmt::AddArmyProfessionalism(Money::new(-27, 3)),
                            EffectStmt::SetCountryFlag("drill_verified".into()),
                        ],
                    )],
                    otherwise: vec![],
                },
            ],
            ai_will_do: Default::default(),
        },
    );
    let mut world = World::new([Country::new("AAA")], Default::default(), [], [], rules, [])
        .unwrap()
        .with_script_catalog(catalog);
    let date = GameDate::new(1444, 11, 11).unwrap();
    let outcome = world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "drill".into(),
            },
            date,
            None,
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(world.traditions("AAA").unwrap().army.balance_micro, 0);
    assert_eq!(world.army_professionalism("AAA"), Money::new(603, 3));
    assert!(Evaluator::new(&world, date, None).eval_bool(
        &ScopeContext::country("AAA"),
        &TriggerExpr::HasCountryFlag("drill_verified".into())
    ));
}
