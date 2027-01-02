// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::script::{
    EffectStmt, Evaluator, ModifierDef, ScopeContext, ScriptCatalog, TriBool, TriggerExpr,
};
use crate::{
    AgeRules, Country, Faith, FaithFeatures, FaithResourceKind, FaithResourceRules,
    FaithSwitchState, GameDate, ManpowerRules, MilitaryRules, MissionDef, MissionSeriesDef,
    ModifierKey, ModifierValue, Province, ProvinceKind, ReligionRules,
};
use std::collections::BTreeMap;

fn rules() -> MilitaryRules {
    MilitaryRules {
        officers: Default::default(),
        leader_max_pips: 6,
        infantry_cost: Money::ONE,
        cavalry_cost: Money::ONE,
        artillery_cost: Money::ONE,
        infantry_days: 1,
        cavalry_days: 1,
        artillery_days: 1,
        infantry_speed: Money::ONE,
        cavalry_speed: Money::ONE,
        artillery_speed: Money::ONE,
        recruitment_full_refund_progress: Money::ONE,
        land_maintenance_factor: Money::ZERO,
        monthly_reinforce: Money::ZERO,
        extra_land_reinforce_cost: Money::ZERO,
        supply_base: 1,
        base_land_forcelimit: Money::ONE,
        base_naval_forcelimit: Money::ZERO,
        development_naval_forcelimit: Money::ZERO,
        naval_forcelimit_extra_cost_factor: Money::ZERO,
        development_land_forcelimit: Money::ZERO,
        land_forcelimit_extra_cost_factor: Money::ZERO,
        goods_land_forcelimit: BTreeMap::new(),
        war_costs: Default::default(),
        tax_recruitment_time: Money::ZERO,
        starting_army_size: Money::ZERO,
        starting_army_size_at_war: Money::ZERO,
        max_army_professionalism: Money::ONE,
        manpower: ManpowerRules {
            base_capacity: 1000,
            per_development: 0,
            recovery_months: 12,
            minimum_monthly: 0,
            infantry_cost: 1000,
            cavalry_cost: 1000,
        },
        combat: crate::CombatRules::baseline(),
    }
}

// A legal Decimal can be too large for an unreachable milli-unit read.
// Construct it through the serialized country input, without changing the evaluator.
fn short_circuit_world() -> World {
    let large = Money::from_i128_with_scale(10_i128.pow(26), 0);
    assert!(large.checked_mul(Money::from(1000)).is_none());
    let mut country = Country::new("AAA");
    let mut finances = serde_json::to_value(&country.finances).unwrap();
    finances["treasury"] = serde_json::to_value(large).unwrap();
    country.finances = serde_json::from_value(finances).unwrap();
    assert_eq!(country.finances.treasury(), large);
    let mut land = Province::new(ProvinceKind::Land);
    land.owner = Some("AAA".into());
    land.controller = land.owner.clone();
    land.development.tax = Some(1);
    land.development.production = Some(1);
    land.development.manpower = Some(1);
    World::new([country], [(1, land)].into(), [1], [], rules(), []).unwrap()
}

fn check_decision_order(
    world: World,
    potential: TriggerExpr,
    allow: TriggerExpr,
    vetoes: Vec<TriggerExpr>,
    expected: bool,
) {
    use crate::script::{DecisionDef, Factor, WeightSpec};
    let decision = |id: &str, potential, allow, vetoes: Vec<TriggerExpr>| DecisionDef {
        id: id.into(),
        title_key: String::new(),
        desc_key: String::new(),
        major: false,
        potential,
        allow,
        effect: vec![EffectStmt::SetGlobalFlag(id.into())],
        ai_will_do: WeightSpec {
            modifiers: vetoes
                .into_iter()
                .map(|trigger| Factor {
                    trigger,
                    factor_milli: 0,
                })
                .collect(),
            ..Default::default()
        },
    };
    let mut world = world.with_script_catalog(ScriptCatalog {
        decisions: [
            decision("a_test", potential, allow, vetoes),
            decision(
                "z_control",
                TriggerExpr::Always(true),
                TriggerExpr::Always(true),
                vec![],
            ),
        ]
        .into_iter()
        .map(|d| (d.id.clone(), d))
        .collect(),
        ..Default::default()
    });
    world.settle_scripts(
        GameDate::new(1450, 2, 1).unwrap(),
        &["AAA".into()],
        Some(&["BBB"]),
        None,
    );
    let flags = &world.script_state().global_flags;
    assert_eq!(flags.contains("a_test"), expected);
    assert!(flags.contains("z_control"));
}

#[test]
fn short_circuit_hidden_decision_does_not_read_treasury_in_allow() {
    use crate::script::{CompareOp, Metric};
    check_decision_order(
        short_circuit_world(),
        TriggerExpr::AnyCountry(Box::new(TriggerExpr::HasCountryFlag("absent".into()))),
        TriggerExpr::Compare(Metric::Treasury, CompareOp::Ge, 0),
        vec![],
        false,
    );
}

#[test]
fn short_circuit_unknown_then_true_stops_before_inflation() {
    use crate::script::{CompareOp, Metric};
    let mut w = short_circuit_world();
    w.country_mut("AAA").unwrap().finances.inflation =
        Money::from_i128_with_scale(10_i128.pow(26), 0);
    check_decision_order(
        w,
        TriggerExpr::Or(vec![
            TriggerExpr::Unsupported,
            TriggerExpr::AnyCountry(Box::new(TriggerExpr::Always(true))),
            TriggerExpr::Compare(Metric::Inflation, CompareOp::Ge, 0),
        ]),
        TriggerExpr::Always(true),
        vec![],
        true,
    );
}

#[test]
fn short_circuit_first_veto_precedes_later_country_search() {
    use crate::script::{CompareOp, Metric};
    check_decision_order(
        short_circuit_world(),
        TriggerExpr::Always(true),
        TriggerExpr::Always(true),
        vec![
            TriggerExpr::Not(Box::new(TriggerExpr::AnyActiveTradeNode(Box::new(
                TriggerExpr::Always(true),
            )))),
            TriggerExpr::AnyCountry(Box::new(TriggerExpr::Compare(
                Metric::Treasury,
                CompareOp::Ge,
                0,
            ))),
        ],
        false,
    );
}

#[test]
fn short_circuit_failed_projection_precedes_later_country_search() {
    use crate::script::{CompareOp, Metric};
    check_decision_order(
        short_circuit_world(),
        TriggerExpr::AnyActiveTradeNode(Box::new(TriggerExpr::Always(true))),
        TriggerExpr::AnyCountry(Box::new(TriggerExpr::Compare(
            Metric::Treasury,
            CompareOp::Ge,
            0,
        ))),
        vec![],
        false,
    );
}

fn check_pulse_order(world: World, trigger: TriggerExpr, expected: bool) {
    use crate::script::{EventDef, MtthSpec, ScopeKind};
    let event = |id: &str, trigger| EventDef {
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
        fire_only_once: true,
        hidden: true,
        immediate: vec![EffectStmt::SetGlobalFlag(id.into())],
        options: vec![],
        after: vec![],
    };
    let mut world = world.with_script_catalog(ScriptCatalog {
        events: [
            event("a_test", trigger),
            event("z_pulse", TriggerExpr::Always(true)),
        ]
        .into_iter()
        .map(|d| (d.id.clone(), d))
        .collect(),
        ..Default::default()
    });
    let start = GameDate::new(1450, 2, 1).unwrap();
    for day in 0..20 {
        world.settle_scripts(start.checked_add_days(day).unwrap(), &[], None, None);
    }
    let flags = &world.script_state().global_flags;
    assert_eq!(flags.contains("a_test"), expected);
    assert!(flags.contains("z_pulse"));
}

#[test]
fn short_circuit_pulse_checks_shared_search_at_its_original_position() {
    use crate::script::{CompareOp, Metric};
    check_pulse_order(
        short_circuit_world(),
        TriggerExpr::And(vec![
            TriggerExpr::AnyCountry(Box::new(TriggerExpr::HasCountryFlag("absent".into()))),
            TriggerExpr::Compare(Metric::Treasury, CompareOp::Ge, 0),
        ]),
        false,
    );
}

#[test]
fn short_circuit_pulse_keeps_known_country_before_curia_treasury() {
    use crate::script::{CompareOp, Metric};
    let world = short_circuit_world().with_papacy(
        Default::default(),
        crate::PapacyState {
            curia_treasury: Money::from_i128_with_scale(10_i128.pow(26), 0),
            ..Default::default()
        },
    );
    check_pulse_order(
        world,
        TriggerExpr::And(vec![
            TriggerExpr::AnyKnownCountry(Box::new(TriggerExpr::Always(true))),
            TriggerExpr::Compare(Metric::CuriaTreasury, CompareOp::Ge, 0),
        ]),
        false,
    );
}

#[test]
fn short_circuit_known_country_cannot_use_a_placeholder_religion_root() {
    let countries = ["AAA", "BBB"].map(|tag| {
        let mut country = Country::new(tag);
        country.religion = Some("shared".into());
        country
    });
    let land = |tag: &str| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = province.owner.clone();
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        province
    };
    let world = World::new(
        countries,
        [(1, land("AAA")), (2, land("BBB"))].into(),
        [1, 2],
        [],
        rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(ReligionRules {
        faiths: [(
            "shared".into(),
            Faith {
                group: "family".into(),
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    })
    .with_initial_country_flags([("BBB".into(), ["ready".into()].into())].into())
    .with_visibility_map([], [("AAA".into(), vec![2])].into());
    let trigger = TriggerExpr::AnyKnownCountry(Box::new(TriggerExpr::And(vec![
        TriggerExpr::HasCountryFlag("ready".into()),
        TriggerExpr::ReligionGroup("rOoT".into()),
    ])));
    let eval = Evaluator::new(&world, GameDate::new(1450, 2, 1).unwrap(), None);
    assert_eq!(
        eval.eval_tri(&ScopeContext::country("AAA"), &trigger),
        TriBool::True
    );
    check_pulse_order(world, trigger, true);
}

fn world() -> World {
    let mut religions = ReligionRules::default();
    for id in ["sunni", "catholic"] {
        religions.faiths.insert(id.into(), Faith::default());
    }
    let mut features = FaithFeatures {
        religion: "sunni".into(),
        group: "muslim".into(),
        ..Default::default()
    };
    features
        .switches
        .insert(FaithResourceKind::Piety, FaithSwitchState::Yes);
    let mut faith_rules = FaithResourceRules::default();
    faith_rules.features.insert("sunni".into(), features);
    let mut modifiers = BTreeMap::new();
    modifiers.insert(
        "bonus".into(),
        ModifierDef {
            id: "bonus".into(),
            values: BTreeMap::from([(
                ModifierKey::GlobalTaxIncome,
                ModifierValue::Flat(Money::from(10)),
            )]),
            power_values: Vec::new(),
            unsupported_keys: Vec::new(),
            invalid_keys: Vec::new(),
        },
    );
    let catalog = ScriptCatalog {
        modifiers,
        faith_rules,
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
    let date = GameDate::new(1450, 1, 1).unwrap();
    World::new([country], [(1, province)].into(), [1], [], rules(), [])
        .unwrap()
        .with_religion_rules(religions)
        .with_age_rules(AgeRules::default(), date)
        .with_script_catalog(catalog)
        .with_mission_catalog(crate::MissionCatalog {
            files: 1,
            series: vec![MissionSeriesDef {
                id: "s1".into(),
                slot: 0,
                generic: true,
                ai: false,
                has_country_shield: false,
                potential: TriggerExpr::UsesFaithResource(FaithResourceKind::Piety),
                mission_ids: vec!["m1".into()],
            }],
            missions: BTreeMap::from([(
                "m1".into(),
                MissionDef {
                    id: "m1".into(),
                    series_id: "s1".into(),
                    slot: 0,
                    position: 0,
                    art_key: String::new(),
                    required_missions: Vec::new(),
                    provinces_to_highlight: None,
                    trigger: TriggerExpr::Always(true),
                    effect: Vec::new(),
                },
            )]),
        })
}

#[test]
fn ai_income_effect_reprices_trade_after_devastation_and_rolls_back_failure() {
    use crate::{
        TradeGraph, TradeNode,
        script::{DecisionDef, ScopeRef, WeightSpec},
    };
    use EffectStmt::*;
    let date = GameDate::new(1450, 2, 1).unwrap();
    let mut rules = world().economy_rules().clone();
    rules.devastation_goods_permille = Some(-2000);
    rules.goods_produced_per_dev = Money::new(12, 1);
    let opening = world().with_economy_rules(rules).with_trade_graph(
        TradeGraph::new(
            [(
                "port".into(),
                TradeNode {
                    members: [1].into(),
                    outgoing: Default::default(),
                },
            )]
            .into(),
        )
        .unwrap(),
    );
    let base = opening.country_monthly_budget("AAA").unwrap();
    assert!(base.trade > Money::ZERO);
    for fail in [false, true] {
        let mut effect = vec![
            AddYearsOfIncome(1000),
            Scope(ScopeRef::Capital, vec![AddDevastation(Money::from(25))]),
            AddYearsOfIncome(1000),
        ];
        if fail {
            effect.push(AddDevastation(Money::ONE));
        }
        let decision = DecisionDef {
            id: "raid".into(),
            title_key: String::new(),
            desc_key: String::new(),
            major: false,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            effect,
            ai_will_do: WeightSpec::default(),
        };
        let mut catalog = ScriptCatalog {
            decisions: [(decision.id.clone(), decision)].into(),
            ..Default::default()
        };
        catalog.land_rules.control_yearly = Some(Money::from(-60));
        let mut w = opening.clone().with_script_catalog(catalog);
        let cash = |w: &World| w.country("AAA").unwrap().finances.treasury();
        let before = cash(&w);
        let ledger = w.settle_scripts(date, &["AAA".into()], Some(&["BBB"]), None);
        let after = w.country_monthly_budget("AAA").unwrap();
        assert_eq!(ledger.income(&w, "AAA"), after.trade);
        if fail {
            assert_eq!(cash(&w), before);
            assert_eq!(after, base);
            assert_eq!(w.province_devastation(1), Some(Money::ZERO));
        } else {
            assert!(after.trade < base.trade);
            assert_eq!(after.production * Money::TWO, base.production);
            assert_eq!(
                cash(&w) - before,
                base.total_income() * Money::from(12) + after.total_income() * Money::from(12)
            );
            // 年收入脚本和当日贸易账本仍看 25 点，次月生产预算已按恢复到 20 点计算。
            let forecast = w.forecast_country_monthly_budget("AAA", date).unwrap();
            assert_eq!(forecast.production, Money::new(12, 2));
            assert_eq!(forecast.trade, after.trade);
            assert_eq!(ledger.income(&w, "AAA"), after.trade);
            assert_eq!(w.province_devastation(1), Some(Money::from(25)));
            // 净额恰好填平赤字时不借款，少一厘则必须借一笔。
            for gap in [Money::ZERO, Money::new(1, 3)] {
                let mut branch = w.clone();
                let debit = cash(&branch) + forecast.balance() + gap;
                branch.country_mut("AAA").unwrap().finances.spend(debit);
                crate::Simulation::new(date).advance_days(&mut branch, 28, None);
                let finances = &branch.country("AAA").unwrap().finances;
                let bill = finances.last_settlement().unwrap();
                assert_eq!(bill.production, forecast.production);
                assert_eq!(bill.trade, forecast.trade);
                assert_eq!(bill.balance(), forecast.balance());
                assert_eq!(finances.loans().len(), usize::from(!gap.is_zero()));
                let principal: Money = finances.loans().iter().map(|loan| loan.principal).sum();
                assert_eq!(cash(&branch), principal - gap);
                assert_eq!(branch.province_devastation(1), Some(Money::from(20)));
                assert_eq!(
                    ledger.income(&branch, "AAA"),
                    branch.trade_projection().income["AAA"]
                );
            }
        }
    }
}

#[test]
fn income_veto_resumes_at_the_next_decision_and_rechecks_after_payment() {
    use crate::script::{CompareOp, DecisionDef, Factor, Metric, TriggerExpr as T, WeightSpec};

    let date = GameDate::new(1450, 2, 1).unwrap();
    let enough = T::Compare(Metric::YearsOfIncome, CompareOp::Ge, 375);
    let veto = |id: &str, trigger, effect| DecisionDef {
        id: id.into(),
        title_key: String::new(),
        desc_key: String::new(),
        major: false,
        potential: T::Always(true),
        allow: T::Always(true),
        effect: vec![effect],
        ai_will_do: WeightSpec {
            base_milli: 1000,
            modifiers: vec![Factor {
                trigger,
                factor_milli: 0,
            }],
        },
    };
    let decisions = [
        veto(
            "a_pay",
            T::Not(Box::new(enough.clone())),
            EffectStmt::AddYearsOfIncome(-125),
        ),
        veto(
            "b_below",
            enough.clone(),
            EffectStmt::SetGlobalFlag("below".into()),
        ),
        // Below the threshold, NOT(Unknown OR False) remains Unknown.
        // Only a definite true can veto the decision.
        veto(
            "c_unknown",
            T::Not(Box::new(T::Or(vec![T::Unsupported, enough]))),
            EffectStmt::SetGlobalFlag("not_vetoed".into()),
        ),
    ];
    let opening = world().with_script_catalog(ScriptCatalog {
        decisions: decisions.into_iter().map(|d| (d.id.clone(), d)).collect(),
        ..Default::default()
    });
    let annual = opening.projected_monthly_income("AAA").unwrap() * Money::from(12);
    assert!(annual > Money::ZERO);
    for (ratio, paid) in [
        (Money::new(374999, 6), false),
        (Money::new(375001, 6), true),
    ] {
        let mut w = opening.clone();
        let cash = annual * ratio;
        let finances = &mut w.country_mut("AAA").unwrap().finances;
        finances.refund(cash - finances.treasury());
        let mut events = crate::EventSink::for_commit();
        w.settle_scripts(date, &["AAA".into()], Some(&["BBB"]), Some(&mut events));
        let enacted: Vec<_> = events
            .drain()
            .filter_map(|event| match event.kind {
                crate::EventKind::DecisionEnacted { decision_id, .. } => Some(decision_id),
                _ => None,
            })
            .collect();
        if paid {
            assert_eq!(enacted, ["a_pay", "b_below", "c_unknown"]);
        } else {
            assert_eq!(enacted, ["b_below", "c_unknown"]);
        }
        let debit = if paid {
            annual * Money::new(125, 3)
        } else {
            Money::ZERO
        };
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), cash - debit);
        assert!(w.script_state().global_flags.contains("below"));
        assert!(w.script_state().global_flags.contains("not_vetoed"));
    }
}

#[test]
fn earlier_ai_decision_changes_later_eligibility_in_country_order() {
    use crate::script::{DecisionDef, WeightSpec};
    let decision = |id: &str, tag: &str, gate, flag: &str| DecisionDef {
        id: id.into(),
        title_key: String::new(),
        desc_key: String::new(),
        major: false,
        potential: TriggerExpr::And(vec![TriggerExpr::Tag(tag.into()), gate]),
        allow: TriggerExpr::Always(true),
        effect: vec![EffectStmt::SetGlobalFlag(flag.into())],
        ai_will_do: WeightSpec::default(),
    };
    let owned = |tag: &str| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        province
    };
    let tags = ["AAA", "BBB", "DDD", "EEE", "FFF"];
    let mut world = World::new(
        tags.map(Country::new),
        [
            (1, owned("AAA")),
            (2, owned("BBB")),
            (3, owned("DDD")),
            (4, owned("EEE")),
            (5, owned("FFF")),
        ]
        .into(),
        1..=5,
        [],
        rules(),
        [],
    )
    .unwrap()
    .with_script_catalog(ScriptCatalog {
        decisions: [
            DecisionDef {
                potential: TriggerExpr::Or(vec![
                    TriggerExpr::Tag("CCC".into()),
                    TriggerExpr::Tag("AAA".into()),
                    TriggerExpr::Tag("AAA".into()),
                ]),
                ..decision("a_first", "AAA", TriggerExpr::Always(true), "first")
            },
            DecisionDef {
                // An unrestricted alternative must keep this in the common stream.
                potential: TriggerExpr::Or(vec![
                    TriggerExpr::Tag("CCC".into()),
                    TriggerExpr::And(vec![
                        TriggerExpr::HasGlobalFlag("first".into()),
                        TriggerExpr::Not(Box::new(TriggerExpr::HasGlobalFlag("second".into()))),
                    ]),
                ]),
                ..decision("b_second", "AAA", TriggerExpr::Always(true), "second")
            },
            decision(
                "a_stale",
                "BBB",
                TriggerExpr::Not(Box::new(TriggerExpr::HasGlobalFlag("first".into()))),
                "stale",
            ),
            decision(
                "b_third",
                "BBB",
                TriggerExpr::HasGlobalFlag("second".into()),
                "third",
            ),
            // Initially blocked between two ready countries. Recheck it
            // even when an earlier commit invalidates several prepared rows.
            decision(
                "c_fourth",
                "DDD",
                TriggerExpr::HasGlobalFlag("third".into()),
                "fourth",
            ),
            DecisionDef {
                // A country-scope devastation write must roll back the flag.
                effect: vec![
                    EffectStmt::SetGlobalFlag("leaked".into()),
                    EffectStmt::AddDevastation(Money::ONE),
                ],
                ..decision("d_failed", "EEE", TriggerExpr::Always(true), "leaked")
            },
            decision(
                "e_last",
                "FFF",
                TriggerExpr::And(vec![
                    TriggerExpr::HasGlobalFlag("fourth".into()),
                    TriggerExpr::Not(Box::new(TriggerExpr::HasGlobalFlag("leaked".into()))),
                ]),
                "last",
            ),
        ]
        .into_iter()
        .map(|d| (d.id.clone(), d))
        .collect(),
        ..Default::default()
    });
    let date = GameDate::new(1450, 2, 1).unwrap();
    let mut events = crate::EventSink::for_commit();
    world.settle_scripts(
        date,
        &tags.map(str::to_owned),
        Some(&["FRA"]),
        Some(&mut events),
    );
    let flags = &world.script_state().global_flags;
    assert!(flags.contains("last"));
    assert!(!flags.contains("stale") && !flags.contains("leaked"));
    let decisions = events
        .drain()
        .filter_map(|event| match event.kind {
            crate::EventKind::DecisionEnacted {
                country,
                decision_id,
            } => Some((country, decision_id)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        decisions,
        [
            ("AAA", "a_first"),
            ("AAA", "b_second"),
            ("BBB", "b_third"),
            ("DDD", "c_fourth"),
            ("FFF", "e_last")
        ]
        .map(|(tag, id)| (tag.to_owned(), id.to_owned()))
    );
}

#[test]
fn revision_invalidates_mission_and_income_caches_across_religion_change() {
    let date = GameDate::new(1450, 1, 1).unwrap();
    let mut world = world();
    let cache = EvaluationCache::default();
    let eval = Evaluator {
        cache: Some(&cache),
        ..Evaluator::new(&world, date, None)
    };
    assert_eq!(eval.has_mission("AAA", "m1", 0), TriBool::True);

    let income = IncomeCache::default();
    let before = income.monthly(&world, "AAA").unwrap();
    world
        .script_change(
            &ScopeContext::country("AAA"),
            &EffectStmt::ChangeReligion("catholic".into()),
            date,
            None,
        )
        .unwrap();
    let eval = Evaluator {
        cache: Some(&cache),
        ..Evaluator::new(&world, date, None)
    };
    // 改教推进了世界修订号，缓存的使命资格必须失效并重算。
    assert_eq!(eval.has_mission("AAA", "m1", 0), TriBool::False);

    // 改宗后太阳神不再有资源，状态清零；收入缓存同样必须按修订号重算。
    let after_religion = income.monthly(&world, "AAA").unwrap();
    assert!(before > Money::ZERO);
    assert!(after_religion > Money::ZERO);
    world
        .script_change(
            &ScopeContext::country("AAA"),
            &EffectStmt::ChangeReligion("sunni".into()),
            date,
            None,
        )
        .unwrap();
    world
        .script_change(
            &ScopeContext::country("AAA"),
            &EffectStmt::AddModifier {
                id: "bonus".into(),
                duration: None,
                hidden: false,
            },
            date,
            None,
        )
        .unwrap();
    let after_bonus = income.monthly(&world, "AAA").unwrap();
    assert!(
        after_bonus > after_religion,
        "{after_religion} -> {after_bonus}"
    );
}

#[test]
fn policy_change_revision_invalidates_cached_mission_and_income() {
    use crate::{
        MonarchPowerKind, PolicyClass, PolicyDef, PolicyModifier, PolicyModifierState,
        PolicyParams, PolicyRules, PolicySupport,
    };
    let date = GameDate::new(1450, 1, 1).unwrap();
    let mut world = world();
    let policy = PolicyDef {
        id: "usable_act".into(),
        power: MonarchPowerKind::Adm,
        potential: TriggerExpr::Always(true),
        allow: TriggerExpr::Always(true),
        modifiers: vec![PolicyModifier {
            key: "global_tax_modifier".into(),
            target: Some(ModifierKey::GlobalTaxModifier),
            value: Some(ModifierValue::Permille(150)),
            state: PolicyModifierState::Consumed,
        }],
        effect: Vec::new(),
        removed_effect: Vec::new(),
        effect_declared: true,
        removed_effect_declared: true,
        class: PolicyClass::FirstBatch,
        support: PolicySupport::new(),
    };
    let mut catalog = world.script_catalog().clone();
    catalog.policy_rules = PolicyRules {
        params: PolicyParams {
            possible_per_kind: Some(3),
            free_per_kind: Some(1),
            alternative_free: Some(1),
            total_limit: Some(5),
            monthly_cost: Some(1),
            minimum_years: Some(10),
        },
        definitions: BTreeMap::from([("usable_act".into(), policy)]),
        ..Default::default()
    };
    world = world.with_script_catalog(catalog);
    world = world.with_mission_catalog(crate::MissionCatalog {
        files: 1,
        series: vec![MissionSeriesDef {
            id: "s1".into(),
            slot: 0,
            generic: true,
            ai: false,
            has_country_shield: false,
            potential: TriggerExpr::And(vec![
                TriggerExpr::UsesFaithResource(FaithResourceKind::Piety),
                TriggerExpr::HasActivePolicy("usable_act".into()),
            ]),
            mission_ids: vec!["m1".into()],
        }],
        missions: BTreeMap::from([(
            "m1".into(),
            MissionDef {
                id: "m1".into(),
                series_id: "s1".into(),
                slot: 0,
                position: 0,
                art_key: String::new(),
                required_missions: Vec::new(),
                provinces_to_highlight: None,
                trigger: TriggerExpr::Always(true),
                effect: Vec::new(),
            },
        )]),
    });
    {
        let country = world.country_mut("AAA").unwrap();
        country.adm_tech = Some(0);
        country.monarch_power.adm = 100;
        country.monarch_power.dip = 100;
        country.monarch_power.mil = 100;
    }
    let cache = EvaluationCache::default();
    let income = IncomeCache::default();
    let eval = Evaluator {
        cache: Some(&cache),
        ..Evaluator::new(&world, date, None)
    };
    assert_eq!(eval.has_mission("AAA", "m1", 0), TriBool::False);
    let before_income = income.monthly(&world, "AAA").unwrap();

    let quote = world.quote_policy("AAA", "usable_act", true, date, None);
    assert!(quote.available, "{quote:?}");
    let expected = quote.expected.clone().expect("activation expectation");
    world
        .apply_policy_command("AAA", "usable_act", true, &expected, date, None)
        .unwrap();

    let eval = Evaluator {
        cache: Some(&cache),
        ..Evaluator::new(&world, date, None)
    };
    assert_eq!(eval.has_mission("AAA", "m1", 0), TriBool::True);
    let after_income = income.monthly(&world, "AAA").unwrap();
    assert!(
        after_income > before_income,
        "{before_income} -> {after_income}"
    );
}

#[test]
fn trade_activity_keeps_short_circuits_local_and_rechecks_after_writes() {
    use crate::{
        MerchantAssignment, TradeGraph, TradeNode,
        script::{ScopeRef, ScopeTarget, TriggerExpr as T},
        world::TradeLedger,
    };
    let date = GameDate::new(1450, 2, 1).unwrap();
    let [mut a, b, mut c] = ["AAA", "BBB", "CCC"].map(Country::new);
    for country in [&mut a, &mut c] {
        country
            .merchants
            .insert("remote".into(), MerchantAssignment::Collect);
    }
    let home = world().province(1).unwrap().clone();
    let mut remote = home.clone();
    remote.owner = Some("BBB".into());
    remote.controller = remote.owner.clone();
    let node = |id| TradeNode {
        members: [id].into(),
        ..Default::default()
    };
    let mut w = World::new(
        [a, b, c],
        [(1, home), (2, remote)].into(),
        [1, 2],
        [],
        rules(),
        [],
    )
    .unwrap()
    .with_trade_graph(
        TradeGraph::new([("home".into(), node(1)), ("remote".into(), node(2))].into()).unwrap(),
    );
    let check = |w: &World, has_remote: bool, b_landed: bool| {
        let activity = TradeActivity::default();
        let owners = WeightOwners::default();
        let weights = IncomeCache::for_weights(None, &activity, &owners);
        let projections = ScriptProjections::default();
        let ledger = TradeLedger::default();
        let cache = EvaluationCache::with_projections(&projections);
        let direct = Evaluator::new(w, date, None);
        let run = |actor: &str, expr: T, expected: TriBool| {
            let income = IncomeCache::for_pulses(&ledger, &projections);
            let eval = Evaluator {
                cache: Some(&cache),
                income: Some(&income),
                ..direct
            };
            let root = ScopeContext::country(actor);
            let active = T::AnyActiveTradeNode(Box::new(expr));
            assert_eq!(direct.eval_tri(&root, &active), expected);
            assert_eq!(eval.eval_tri(&root, &active), expected);
            let weighted = Evaluator {
                income: Some(&weights),
                ..direct
            };
            assert_eq!(weighted.eval_tri(&root, &active), expected);
        };
        let member = |id| T::AnyTradeNodeMemberProvince(Box::new(T::ProvinceId(id)));
        let present = |tag: &str| T::AnyCountryActiveInNode(Box::new(T::Tag(tag.into())));
        // 先按原始成员省求归属。同日撤派、割让后必须重新取当前省主。
        let owner_scope = ScopeContext::country("BBB")
            .enter(ScopeTarget::Province(2))
            .unwrap();
        let by_owner = T::AnyTradeNodeMemberProvince(Box::new(T::OwnedBy(ScopeRef::Root)));
        let indexed = Evaluator {
            cache: Some(&cache),
            ..direct
        };
        assert_eq!(
            indexed.eval_tri(&owner_scope, &by_owner),
            TriBool::from(b_landed)
        );
        // A hit on the first node must not publish an incomplete list.
        run("AAA", member(1), TriBool::True);
        run("AAA", member(2), has_remote.into());
        run("AAA", T::Unsupported, TriBool::Unknown);
        run("AAA", member(2), has_remote.into());
        assert!(owners.get().is_none());
        // An unlanded merchant still sees its node but cannot be selected as a landed participant.
        run("CCC", present("CCC"), TriBool::False);
        // 商人直接命中 remote，只有 home 读取了省主。
        let rows = owners.get().unwrap();
        assert!(rows[0].get().is_some());
        assert!(rows[1].get().is_none());
        run("CCC", present("AAA"), has_remote.into());
        run("CCC", present("BBB"), b_landed.into());
        run("BBB", member(2), b_landed.into());
        assert!(rows[1].get().is_some());
        run(
            "BBB",
            T::Unsupported,
            if b_landed {
                TriBool::Unknown
            } else {
                TriBool::False
            },
        );
        run("AAA", member(2), has_remote.into());
    };
    check(&w, true, true);
    let before = w.clone();
    w.execute(
        crate::Command::SetMerchant {
            country: "AAA".into(),
            node: "remote".into(),
            assignment: None,
        },
        date,
    )
    .unwrap();
    check(&w, false, true);
    w.script_change(
        &ScopeContext::new(ScopeTarget::Province(2)),
        &EffectStmt::CedeProvince(ScopeRef::CountryTag("AAA".into())),
        date,
        None,
    )
    .unwrap();
    check(&w, true, false);
    check(&before, true, true);
}

#[test]
fn trade_activity_distinguishes_inactive_ownership_incomplete_members_and_patrols() {
    use crate::{
        Fleet, FleetMission, TradeGraph, TradeNode,
        script::{ScopeRef, ScopeTarget, TriggerExpr as T},
    };
    let date = GameDate::new(1450, 2, 1).unwrap();
    let mut w = province_scope_world().with_trade_graph(
        TradeGraph::new(
            [
                (
                    "inland".into(),
                    TradeNode {
                        members: [4].into(),
                        ..Default::default()
                    },
                ),
                (
                    "port".into(),
                    TradeNode {
                        members: [2, 99].into(),
                        ..Default::default()
                    },
                ),
            ]
            .into(),
        )
        .unwrap(),
    );
    w.naval.fleets.insert(
        1,
        Fleet {
            country: "CCC".into(),
            province: 2,
            mission: Some(FleetMission::ProtectTrade {
                node_id: "port".into(),
            }),
            ships: [(1, "light".into())].into(),
            condition: Default::default(),
            flagships: Default::default(),
            retreating: false,
            movement: None,
            admiral: None,
            explorer: false,
        },
    );
    let check = |w: &World, patrolling: bool| {
        let activity = TradeActivity::default();
        let owners = WeightOwners::default();
        let weights = IncomeCache::for_weights(None, &activity, &owners);
        let projections = ScriptProjections::default();
        let cache = EvaluationCache::with_projections(&projections);
        let eval = Evaluator {
            cache: Some(&cache),
            ..Evaluator::new(w, date, None)
        };
        for (tag, id) in [("AAA", 4), ("BBB", 2)] {
            let root = ScopeContext::country(tag);
            let scope = root.enter(ScopeTarget::Province(id)).unwrap();
            assert!(eval.eval_bool(
                &scope,
                &T::AnyTradeNodeMemberProvince(Box::new(T::OwnedBy(ScopeRef::Root)))
            ));
        }
        for (tag, id, expected) in [
            ("AAA", 4, true),
            ("BBB", 2, true),
            ("CCC", 2, patrolling),
            // 首次 AAA 为真短路，尚无完整活动行。此处直接复用 BBB 建好的非活跃省主行。
            ("AAA", 4, true),
            ("AAA", 2, false),
            ("AAA", 4, true),
        ] {
            let active = T::AnyActiveTradeNode(Box::new(T::AnyTradeNodeMemberProvince(Box::new(
                T::ProvinceId(id),
            ))));
            let weighted = Evaluator {
                income: Some(&weights),
                ..Evaluator::new(w, date, None)
            };
            assert_eq!(
                weighted.eval_tri(&ScopeContext::country(tag), &active),
                TriBool::from(expected)
            );
            assert_eq!(
                eval.eval_tri(&ScopeContext::country(tag), &active),
                TriBool::from(expected)
            );
        }
    };
    check(&w, true);
    let before = w.clone();
    w.naval.fleets.get_mut(&1).unwrap().retreating = true;
    check(&w, false);
    check(&before, true);
}

fn province_scope_world() -> World {
    use crate::{TradeGraph, TradeNode};
    let land = |owner: Option<&str>| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = owner.map(str::to_owned);
        p.controller = p.owner.clone();
        p.development.tax = Some(1);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        p
    };
    World::new(
        ["AAA", "BBB", "CCC"].map(Country::new),
        [
            (1, land(Some("AAA"))),
            (2, land(Some("BBB"))),
            (3, land(None)),
            (4, land(Some("AAA"))),
        ]
        .into(),
        [1, 2, 3],
        [],
        rules(),
        [],
    )
    .unwrap()
    .with_visibility_map([], BTreeMap::new())
    .with_trade_graph(
        TradeGraph::new(
            [(
                "port".into(),
                TradeNode {
                    members: [1, 2, 3, 4].into(),
                    ..Default::default()
                },
            )]
            .into(),
        )
        .unwrap(),
    )
}

#[test]
fn shared_income_follows_resolved_country_and_same_day_modifier() {
    let date = GameDate::new(1450, 2, 1).unwrap();
    let mut w = province_scope_world().with_script_catalog(world().script_catalog().clone());
    let mut ledger = crate::world::TradeLedger::default();
    let check = |w: &World, ledger: &crate::world::TradeLedger| {
        let eval = Evaluator::new(w, date, None);
        let root = ScopeContext::country("AAA");
        eval.with_trade_ledger(Some(ledger), |batch| {
            for tag in ["AAA", "BBB", "AAA", "missing"] {
                let scope = root
                    .enter(crate::script::ScopeTarget::Country(tag.into()))
                    .unwrap();
                let metric = crate::script::Metric::MonthlyIncome;
                assert_eq!(
                    batch.metric_value(&scope, &metric),
                    eval.metric_value(&scope, &metric)
                );
            }
            let rows = batch.income.unwrap().income.borrow();
            assert_eq!(rows.1.len(), 2);
            rows.1["BBB"]
        })
    };
    let before = check(&w, &ledger);
    w.script_change(
        &ScopeContext::country("BBB"),
        &EffectStmt::AddModifier {
            id: "bonus".into(),
            duration: None,
            hidden: false,
        },
        date,
        None,
    )
    .unwrap();
    ledger.sync(&w);
    let after = check(&w, &ledger);
    assert!(after > before);
    assert_eq!(Some(after), w.projected_monthly_income("BBB"));
}

#[test]
fn node_members_and_discovery_follow_scope_and_same_day_cession() {
    use crate::script::{ScopeRef, ScopeTarget, TriggerExpr as T};
    let date = GameDate::new(1450, 2, 1).unwrap();
    let mut world = province_scope_world();
    let check = |world: &World, owner: &str| {
        let projections = ScriptProjections::default();
        let direct = Evaluator::new(world, date, None);
        for tag in ["AAA", "BBB", "CCC", "AAA"] {
            let cache = EvaluationCache::with_projections(&projections);
            let eval = Evaluator {
                cache: Some(&cache),
                ..direct
            };
            let root = ScopeContext::country(tag);
            let scope = root.enter(ScopeTarget::Province(1)).unwrap();
            let member = |r, id| {
                T::AnyTradeNodeMemberProvince(Box::new(T::And(vec![
                    T::OwnedBy(r),
                    T::ProvinceId(id),
                ])))
            };
            for (id, expected) in [(2, tag == owner), (3, false), (4, tag == "AAA")] {
                let expr = member(ScopeRef::Root, id);
                assert_eq!(direct.eval_tri(&scope, &expr), TriBool::from(expected));
                assert_eq!(eval.eval_tri(&scope, &expr), TriBool::from(expected));
            }
            let mut deep = scope.clone();
            deep.depth = crate::script::MAX_SCOPE_DEPTH;
            assert_eq!(
                eval.eval_tri(&deep, &member(ScopeRef::Root, 3)),
                TriBool::Unknown
            );
            let missing = member(ScopeRef::EventTarget("absent".into()), 1);
            assert_eq!(eval.eval_tri(&scope, &missing), TriBool::Unknown);
            let discovered = T::HasDiscovered(ScopeRef::ProvinceId(2));
            if tag == "AAA" {
                assert_eq!(
                    eval.eval_tri(&root, &discovered),
                    TriBool::from(owner == tag)
                );
            }
            assert_eq!(
                eval.eval_tri(&root, &discovered),
                direct.eval_tri(&root, &discovered)
            );
            assert_eq!(
                eval.eval_tri(&root, &T::HasDiscovered(ScopeRef::ProvinceId(3))),
                TriBool::False
            );
        }
    };
    check(&world, "BBB");
    world
        .script_change(
            &ScopeContext::new(ScopeTarget::Province(2)),
            &EffectStmt::CedeProvince(ScopeRef::CountryTag("AAA".into())),
            date,
            None,
        )
        .unwrap();
    check(&world, "AAA");
}

#[test]
fn any_province_keeps_root_discovery_and_unknowns_across_cession() {
    use crate::script::{MAX_SCOPE_DEPTH, ScopeRef as R, ScopeTarget, TriggerExpr as T};
    let date = GameDate::new(1450, 2, 1).unwrap();
    let mut world = province_scope_world();
    let search = |owner, rest| T::AnyProvince(Box::new(T::And(vec![T::OwnedBy(owner), rest])));
    let country = |tag: &str| R::CountryTag(tag.into());
    let discovered = search(country("BBB"), T::HasDiscovered(R::Root));
    let check = |w: &World, transferred: bool| {
        let projections = ScriptProjections::default();
        let cache = EvaluationCache::with_projections(&projections);
        let direct = Evaluator::new(w, date, None);
        let batch = Evaluator {
            cache: Some(&cache),
            ..direct
        };
        let compare = |root: &str, expr: &T, expected: TriBool| {
            let ctx = ScopeContext::country(root);
            assert_eq!(direct.eval_tri(&ctx, expr), expected);
            assert_eq!(batch.eval_tri(&ctx, expr), expected);
            assert_eq!(
                batch.eval_tri(&ctx, &T::Not(Box::new(expr.clone()))),
                !expected
            );
        };
        // 同一条件，观察国不同。同日割让后 BBB 仍存在，但不再拥有任何省份。
        compare("AAA", &discovered, TriBool::False);
        compare("BBB", &discovered, (!transferred).into());
        compare(
            "AAA",
            &search(country("BBB"), T::Not(Box::new(T::HasDiscovered(R::Root)))),
            (!transferred).into(),
        );
        compare("AAA", &search(R::Root, T::Unsupported), TriBool::Unknown);
        compare(
            "AAA",
            &search(R::Root, T::ProvinceId(2)),
            transferred.into(),
        );
        compare("AAA", &search(R::Root, T::ProvinceId(4)), TriBool::False);
        compare(
            "AAA",
            &search(country("CCC"), T::Unsupported),
            TriBool::False,
        );
        compare(
            "AAA",
            &search(country("absent"), T::ProvinceId(2)),
            TriBool::Unknown,
        );
        compare("AAA", &search(R::This, T::ProvinceId(2)), TriBool::True);
        let prev = T::Scope(country("BBB"), Box::new(search(R::Prev, T::ProvinceId(2))));
        compare("AAA", &prev, (!transferred).into());
        compare(
            "AAA",
            &T::AnyProvince(Box::new(T::OwnedBy(country("BBB")))),
            (!transferred).into(),
        );
        let root = ScopeContext::country("CCC");
        let probe = search(R::Root, T::Always(true));
        assert_eq!(
            batch.evaluate(&root, &probe, MAX_SCOPE_DEPTH - 1),
            TriBool::Unknown
        );
        let mut deep = root;
        deep.depth = MAX_SCOPE_DEPTH;
        assert_eq!(batch.eval_tri(&deep, &probe), TriBool::Unknown);
    };
    check(&world, false);
    let before = world.clone();
    world
        .script_change(
            &ScopeContext::new(ScopeTarget::Province(2)),
            &EffectStmt::CedeProvince(country("AAA")),
            date,
            None,
        )
        .unwrap();
    check(&world, true);
    check(&before, false);
}

#[test]
fn known_country_checks_keep_visibility_expiry_and_same_day_hostility() {
    use crate::{
        DiplomacyRules, DiplomacyState, OpinionModifier, OpinionModifierKind, OpinionRule,
        script::{ScopeRef, TimedModifier, TriggerExpr as T},
    };
    let date = GameDate::new(1450, 2, 1).unwrap();
    let expiry = date.checked_add_days(1).unwrap();
    let mut rules = DiplomacyRules::default();
    rules.opinions.insert(
        "aid".into(),
        OpinionRule {
            value_milli: Some(1000),
            ..Default::default()
        },
    );
    let mut ties = DiplomacyState::default();
    ties.add_opinion_modifier(
        "BBB",
        "AAA",
        OpinionModifier {
            kind: OpinionModifierKind::Named {
                id: "aid".into(),
                expires_on: Some(expiry),
            },
            value_milli: 1000,
            yearly_decay_milli: 0,
            max_abs_milli: 1000,
        },
    );
    let mut w = province_scope_world()
        .with_diplomacy_rules(rules)
        .with_diplomacy(ties);
    w.script_state.country_modifiers.insert(
        "BBB".into(),
        vec![TimedModifier {
            id: "mark".into(),
            expires_on: None,
            hidden: false,
        }],
    );
    let check = |w: &World, date, visible: bool, hostile: bool| {
        let shared = ScriptProjections::default();
        let cache = EvaluationCache::with_projections(&shared);
        let direct = Evaluator::new(w, date, None);
        let eval = Evaluator {
            cache: Some(&cache),
            ..direct
        };
        let root = ScopeContext::country("AAA");
        let compare = |gate: T, expected: TriBool| {
            let expr = T::AnyKnownCountry(Box::new(gate));
            assert_eq!(direct.eval_tri(&root, &expr), expected);
            assert_eq!(eval.eval_tri(&root, &expr), expected);
            assert_eq!(eval.eval_tri(&root, &T::Not(Box::new(expr))), !expected);
        };
        compare(
            T::And(vec![T::WarWith(ScopeRef::Prev), T::Tag("BBB".into())]),
            TriBool::from(hostile && visible),
        );
        compare(T::HasCountryModifier("mark".into()), TriBool::from(visible));
        let named = |id: &str| T::HasNamedOpinion {
            who: ScopeRef::Root,
            id: id.into(),
            value: None,
        };
        compare(named("aid"), TriBool::from(visible && date < expiry));
        if visible {
            let absent = T::AnyKnownCountry(Box::new(T::HasCountryModifier("absent".into())));
            assert_eq!(
                eval.evaluate(&root, &absent, crate::script::MAX_SCOPE_DEPTH),
                TriBool::Unknown
            );
            let mut deep = root.clone();
            deep.depth = crate::script::MAX_SCOPE_DEPTH;
            assert_eq!(eval.eval_tri(&deep, &absent), TriBool::Unknown);
        }
        compare(
            named("missing"),
            if visible {
                TriBool::Unknown
            } else {
                TriBool::False
            },
        );
    };
    check(&w, date, false, false);
    w = w.with_visibility_map([], [("AAA".into(), vec![2])].into());
    check(&w, date, true, false);
    let peace = w.clone();
    w.declare_war("AAA", "BBB", date).unwrap();
    check(&w, date, true, true);
    check(&peace, expiry, true, false);
}

#[test]
fn active_node_country_search_rechecks_policy_upgrades_and_root_exclusions() {
    use crate::{
        MerchantAssignment, TradingPolicyDef, TradingPolicyRules,
        script::{ScopeRef, TriggerExpr as T},
    };
    let date = GameDate::new(1450, 2, 1).unwrap();
    let mut w = province_scope_world();
    w.country_mut("BBB")
        .unwrap()
        .merchants
        .insert("port".into(), MerchantAssignment::Collect);
    let rules = TradingPolicyRules {
        cooldown_months: 1,
        policies: ["basic", "better"]
            .map(|id| (id.into(), TradingPolicyDef::default()))
            .into(),
        upgrades: [("basic".into(), "better".into())].into(),
        ..Default::default()
    };
    let mut w = w.with_trading_policy_rules(rules, date);
    let check = |w: &World, posted: bool| {
        let shared = ScriptProjections::default();
        let cache = EvaluationCache::with_projections(&shared);
        let direct = Evaluator::new(w, date, None);
        let batch = Evaluator {
            cache: Some(&cache),
            ..direct
        };
        let policy = |name: &str, upgrade| T::TradingPolicyInNode {
            node: ScopeRef::Prev,
            policy: name.into(),
            include_upgrade: upgrade,
        };
        let expanded = || T::Or(vec![policy("basic", false), policy("better", false)]);
        let search =
            |terms| T::AnyActiveTradeNode(Box::new(T::AnyCountry(Box::new(T::And(terms)))));
        let compare = |actor: &str, mut terms: Vec<T>, expected: TriBool| {
            let scope = ScopeContext::country(actor);
            let expr = search(terms.clone());
            // 同深度插入恒真前缀，使对照走完整的有地国家遍历。
            terms.insert(0, T::Always(true));
            assert_eq!(direct.eval_tri(&scope, &search(terms)), expected);
            assert_eq!(batch.eval_tri(&scope, &expr), expected);
            assert_eq!(batch.eval_tri(&scope, &T::Not(Box::new(expr))), !expected);
        };
        let other = T::Not(Box::new(T::TagScope(ScopeRef::Root)));
        let peace = T::Not(Box::new(T::WarWith(ScopeRef::Root)));
        for (actor, expected) in [("AAA", posted), ("BBB", false)] {
            for gate in [policy("basic", true), expanded()] {
                compare(
                    actor,
                    vec![other.clone(), peace.clone(), gate.clone()],
                    expected.into(),
                );
                compare(
                    actor,
                    vec![other.clone(), gate, peace.clone()],
                    expected.into(),
                );
            }
        }
        compare("AAA", vec![policy("basic", false)], TriBool::False);
        compare(
            "AAA",
            vec![expanded(), T::Unsupported],
            if posted {
                TriBool::Unknown
            } else {
                TriBool::False
            },
        );
        // 没有政策的 AAA 仍能决定混合 OR 或否定。无效节点引用不可当作假。
        compare(
            "AAA",
            vec![T::Or(vec![policy("basic", false), T::Tag("AAA".into())])],
            TriBool::True,
        );
        compare("AAA", vec![T::Not(Box::new(expanded()))], TriBool::True);
        compare(
            "AAA",
            vec![T::Or(vec![
                policy("basic", false),
                T::TradingPolicyInNode {
                    node: ScopeRef::Root,
                    policy: "basic".into(),
                    include_upgrade: false,
                },
            ])],
            TriBool::Unknown,
        );
        let mut root = ScopeContext::country("AAA");
        let all = T::AnyActiveTradeNode(Box::new(T::AllCountry(Box::new(expanded()))));
        assert_eq!(batch.eval_tri(&root, &all), TriBool::False);
        let moved = T::AnyActiveTradeNode(Box::new(T::Scope(
            ScopeRef::Root,
            Box::new(T::AnyCountry(Box::new(expanded()))),
        )));
        assert_eq!(batch.eval_tri(&root, &moved), TriBool::Unknown);
        let expr = search(vec![expanded()]);
        assert_eq!(
            batch.evaluate(&root, &expr, crate::script::MAX_SCOPE_DEPTH - 3),
            TriBool::Unknown
        );
        root.depth = crate::script::MAX_SCOPE_DEPTH - 1;
        assert_eq!(batch.eval_tri(&root, &expr), TriBool::Unknown);
    };
    check(&w, false);
    let before = w.clone();
    w.set_trading_policy("BBB", "port", "better", date, true)
        .unwrap();
    check(&w, true);
    let posted = w.clone();
    w.set_merchant("BBB", "port".into(), None).unwrap();
    let slot = w.trading_policy_slot("BBB", "port").unwrap();
    assert!(slot.policy.is_none() && slot.cooldown_until.is_some());
    check(&w, false);
    check(&posted, true);
    check(&before, false);
}
