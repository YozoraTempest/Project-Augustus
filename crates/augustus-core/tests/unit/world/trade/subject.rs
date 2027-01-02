// SPDX-License-Identifier: GPL-3.0-only

use super::TradeLedger;
use crate::{
    Country, DiplomacyRules, DiplomacyState, EconomyRules, EventKind, EventSink, GameDate,
    ModifierKey, ModifierValue, Money, Province, ProvinceKind, SavedGame, Simulation,
    SubjectBenefit, SubjectBenefits, SubjectKind, SubjectTypeRules, TradeGraph, TradeNode, World,
    script::{
        CompareOp, DecisionDef, EffectStmt as E, Evaluator, Metric, ScopeContext, ScopeRef,
        ScriptCatalog, TriggerExpr as T, WeightSpec,
    },
    world::trade::test_fixtures::{age_rules, military_rules},
};

const POWER: ModifierKey = ModifierKey::ProvinceTradePowerModifier;
fn day() -> GameDate {
    GameDate::new(1500, 2, 1).unwrap()
}

fn gate(op: CompareOp) -> T {
    T::AllTradeNode(Box::new(T::Compare(
        Metric::TradeShare(ScopeRef::CountryTag("AAA".into())),
        op,
        400,
    )))
}

// CCC 在节点外写旗，BBB 受益，AAA 的份额决定 CCC 的第二条决议。
fn market(overlord_bonus: bool, key: ModifierKey) -> World {
    let tags = ["AAA", "BBB", "CCC"];
    let mut countries = tags.map(Country::new);
    let mut provinces = std::collections::BTreeMap::new();
    for (i, tag) in tags.into_iter().enumerate() {
        let id = i as u32 + 1;
        countries[i].capital = Some(id);
        countries[i].mercantilism_milli = 0;
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.cores.insert(tag.into());
        p.development.tax = Some(1);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        provinces.insert(id, p);
    }
    let mut diplomacy = DiplomacyState::default();
    let (owner, subject) = if overlord_bonus {
        ("BBB", "CCC")
    } else {
        ("CCC", "BBB")
    };
    diplomacy.add_subject(owner, subject, SubjectKind::Vassal);
    let mut rules = DiplomacyRules::default();
    rules.subject_types.insert(
        "vassal".into(),
        SubjectTypeRules {
            kind: SubjectKind::Vassal,
            ..Default::default()
        },
    );
    let mut economy = EconomyRules {
        base_merchants: 0,
        merchant_power: Money::ZERO,
        ..Default::default()
    };
    let mut pair = SubjectBenefits::default();
    let open = T::HasCountryFlag("open".into());
    let (side, condition) = if overlord_bonus {
        (&mut pair.overlord, open)
    } else {
        (&mut pair.subject, T::Scope(ScopeRef::From, Box::new(open)))
    };
    side.insert(
        "benefit".into(),
        SubjectBenefit {
            conditions: vec![condition],
            values: [(key, ModifierValue::Permille(1000))].into(),
            unconditional: 0,
        },
    );
    economy.subject_benefits.insert("vassal".into(), pair);
    World::new(countries, provinces, 1..=3, [], military_rules(), [])
        .unwrap()
        .with_age_rules(age_rules(), day().previous_day().unwrap())
        .with_trade_graph(
            TradeGraph::new(
                [(
                    "bay".into(),
                    TradeNode {
                        members: [1, 2].into(),
                        ..Default::default()
                    },
                )]
                .into(),
            )
            .unwrap(),
        )
        .with_diplomacy_rules(rules)
        .with_diplomacy(diplomacy)
        .with_economy_rules(economy)
}

fn flag(w: &World, tag: &str, name: &str) -> bool {
    Evaluator::new(w, day(), None)
        .eval_bool(&ScopeContext::country(tag), &T::HasCountryFlag(name.into()))
}

fn share(w: &World) -> i64 {
    w.trade_node_power("bay").for_country("AAA").unwrap().0
}

#[test]
fn ai_subject_trade_share_after_flag_write_matches_without_pre_read() {
    for overlord_bonus in [true, false] {
        for clear in [false, true] {
            let (before, after, write) = if clear {
                (
                    CompareOp::Lt,
                    CompareOp::Ge,
                    E::ClrCountryFlag("open".into()),
                )
            } else {
                (
                    CompareOp::Ge,
                    CompareOp::Lt,
                    E::SetCountryFlag("open".into()),
                )
            };
            for warm in [false, true] {
                let mut catalog = ScriptCatalog::default();
                let open = T::HasCountryFlag("open".into());
                let changed = if clear { T::Not(Box::new(open)) } else { open };
                for (id, allow, effect) in [
                    (
                        "a_write",
                        if warm { gate(before) } else { T::Always(true) },
                        write.clone(),
                    ),
                    (
                        "b_cross",
                        T::And(vec![changed, gate(after)]),
                        E::SetCountryFlag("crossed".into()),
                    ),
                ] {
                    catalog.decisions.insert(
                        id.into(),
                        DecisionDef {
                            id: id.into(),
                            title_key: String::new(),
                            desc_key: String::new(),
                            major: false,
                            potential: T::Tag("CCC".into()),
                            allow,
                            effect: vec![effect],
                            ai_will_do: WeightSpec::default(),
                        },
                    );
                }
                let mut w = market(overlord_bonus, POWER).with_script_catalog(catalog);
                if clear {
                    w = w.with_initial_country_flags(
                        [("CCC".into(), ["open".into()].into())].into(),
                    );
                }
                let old = w.clone();
                let mut sim = Simulation::new(day().previous_day().unwrap());
                let mut sink = EventSink::for_commit();
                sim.advance_days_with_events(&mut w, 1, Some("AAA"), Some(&mut sink));
                let decisions: Vec<_> = sink
                    .drain()
                    .filter_map(|e| match e.kind {
                        EventKind::DecisionEnacted {
                            country,
                            decision_id,
                            ..
                        } => Some((country, decision_id)),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    (share(&old), share(&w)),
                    if clear { (333, 500) } else { (500, 333) }
                );
                assert_eq!(flag(&w, "CCC", "open"), !clear);
                assert_eq!(
                    decisions,
                    [
                        ("CCC".into(), "a_write".into()),
                        ("CCC".into(), "b_cross".into())
                    ],
                    "overlord_bonus={overlord_bonus}, clear={clear}, warm={warm}"
                );
                assert!(flag(&w, "CCC", "crossed"));
            }
        }
    }
}

#[test]
fn subject_trade_income_reprices_after_commit_but_not_after_failure() {
    for key in [
        POWER,
        ModifierKey::GoodsProducedModifier,
        ModifierKey::GlobalTradePower,
    ] {
        let opening = market(false, key);
        let mut w = opening.clone();
        let mut ledger = TradeLedger::default();
        let initial = ledger.income(&w, "AAA");
        assert!(initial > Money::ZERO);
        // 省份效果在国家作用域失败，之前的设旗也必须撤销。
        let set = E::SetCountryFlag("open".into());
        assert!(
            w.country_effects(
                "CCC",
                &[set.clone(), E::AddDevastation(Money::ONE)],
                day(),
                None,
                None,
                |_| {}
            )
            .is_err()
        );
        assert!(!flag(&w, "CCC", "open"));
        assert_eq!(ledger.income(&w, "AAA"), initial);
        for effect in [set, E::ClrCountryFlag("open".into())] {
            let effects = [effect];
            let earlier = w.take_change_log();
            w.country_effects("CCC", &effects, day(), None, None, |_| {})
                .unwrap();
            ledger.transaction_committed(&w, earlier.revision, "CCC", &effects);
            w.commit_change_log(earlier, Some(&mut ledger));
            let direct = w.trade_income("AAA");
            assert_eq!(ledger.income(&w, "AAA"), direct);
            assert_eq!(direct != initial, flag(&w, "CCC", "open"));
            let restored = SavedGame::capture(&w, &Simulation::new(day()), "AAA")
                .restore(&opening)
                .unwrap()
                .world;
            assert_eq!(restored.trade_income("AAA"), direct);
            assert_eq!(share(&restored), share(&w));
            assert_eq!(opening.trade_income("AAA"), initial);
        }
    }
}

#[test]
fn tributary_nation_goods_reprice_only_the_dependent_market() {
    let w = market(false, POWER);
    let mut diplomacy = DiplomacyState::default();
    assert!(diplomacy.add_opening_tributary("CCC", "BBB"));
    let mut rules = w.diplomacy_rules().clone();
    rules.subject_types.insert(
        "tributary_state".into(),
        rules.subject_types["vassal"].clone(),
    );
    let mut economy = w.economy_rules().clone();
    economy.subject_nation_by_type.insert(
        "tributary_state".into(),
        vec![T::Scope(
            ScopeRef::Overlord,
            Box::new(T::HasCountryFlag("open".into())),
        )],
    );
    let mut colonies = w.colony_rules().clone();
    colonies.subject_nation_modifiers.push((
        ModifierKey::TradeValueModifier,
        ModifierValue::Permille(1000),
    ));
    let graph = TradeGraph::new(
        [("west", 1), ("east", 2)]
            .into_iter()
            .map(|(id, p)| {
                (
                    id.into(),
                    TradeNode {
                        members: [p].into(),
                        ..Default::default()
                    },
                )
            })
            .collect(),
    )
    .unwrap();
    let mut w = w
        .with_diplomacy_rules(rules)
        .with_diplomacy(diplomacy)
        .with_economy_rules(economy)
        .with_colony_rules(colonies)
        .with_trade_graph(graph);
    let mut ledger = TradeLedger::default();
    let west = ledger.income(&w, "AAA");
    let east = ledger.income(&w, "BBB");
    let earlier = w.take_change_log();
    let effects = [E::SetCountryFlag("open".into())];
    w.country_effects("CCC", &effects, day(), None, None, |_| {})
        .unwrap();
    ledger.transaction_committed(&w, earlier.revision, "CCC", &effects);
    w.commit_change_log(earlier, Some(&mut ledger));
    // 未变的独立节点仍然保留已结算的分账。
    let i = w.trade_graph().position["west"];
    assert!(ledger.data.get().unwrap().nodes[i].flow.get().is_some());
    assert_eq!(ledger.income(&w, "AAA"), west);
    assert!(w.trade_income("BBB") > east);
    assert_eq!(ledger.income(&w, "BBB"), w.trade_income("BBB"));
}
