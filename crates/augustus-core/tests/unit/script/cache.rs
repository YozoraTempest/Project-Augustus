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
    let mut world = World::new(
        [Country::new("AAA"), Country::new("BBB")],
        [(1, owned("AAA")), (2, owned("BBB"))].into(),
        [1, 2],
        [],
        rules(),
        [],
    )
    .unwrap()
    .with_script_catalog(ScriptCatalog {
        decisions: [
            decision("a_first", "AAA", TriggerExpr::Always(true), "first"),
            decision(
                "b_second",
                "AAA",
                TriggerExpr::HasGlobalFlag("first".into()),
                "second",
            ),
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
        &["AAA".into(), "BBB".into()],
        Some(&["FRA"]),
        Some(&mut events),
    );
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
        [("AAA", "a_first"), ("AAA", "b_second"), ("BBB", "b_third")]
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
