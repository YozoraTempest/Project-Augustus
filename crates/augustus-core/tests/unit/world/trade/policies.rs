// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    script::{CompareOp, Metric, ScopeRef, ScriptCatalog, TriggerExpr as T},
    world::trade::test_fixtures::military_rules,
    *,
};

fn day() -> GameDate {
    GameDate::new(1500, 1, 1).unwrap()
}
fn share(value: i64) -> T {
    T::Scope(
        ScopeRef::From,
        Box::new(T::Compare(
            Metric::TradeShare(ScopeRef::Root),
            CompareOp::Ge,
            value,
        )),
    )
}
fn rules() -> TradingPolicyRules {
    let mut rules = TradingPolicyRules {
        cooldown_months: 12,
        propagation_unit_days: 8,
        scores: TradingPolicyScores {
            profit: 9000,
            relations: 5000,
            spy: 5000,
            ..Default::default()
        },
        ..Default::default()
    };
    let unlocked = Some(T::Not(Box::new(T::HasCountryFlag("locked".into()))));
    let threshold = |n| {
        Some(T::Or(vec![
            T::HasGovernmentAttribute("free_improve_inland_routes".into()),
            share(n),
        ]))
    };
    for (id, bonus) in [("maximize_profit", 50), ("maximize_profit_upgraded", 100)] {
        rules.policies.insert(
            id.into(),
            TradingPolicyDef {
                no_cooldown: true,
                power_permille: bonus,
                ..Default::default()
            },
        );
    }
    rules
        .upgrades
        .insert("maximize_profit".into(), "maximize_profit_upgraded".into());
    for (id, bonus) in [("hostile_trading", 250), ("hostile_trading_upgraded", 330)] {
        rules.policies.insert(
            id.into(),
            TradingPolicyDef {
                can_select: unlocked.clone(),
                spy_permille: bonus,
                ..Default::default()
            },
        );
    }
    for (id, bonus) in [
        ("establish_communities", 150),
        ("establish_communities_upgraded", 200),
    ] {
        rules.policies.insert(
            id.into(),
            TradingPolicyDef {
                relations_permille: bonus,
                ..Default::default()
            },
        );
    }
    for (id, bonus) in [
        ("improve_inland_routes", 100),
        ("improve_inland_routes_upgraded", 150),
    ] {
        rules.policies.insert(
            id.into(),
            TradingPolicyDef {
                can_select: threshold(500),
                can_maintain: threshold(400),
                siege: NodeSiegeModifiers {
                    artillery_levels: 1,
                    siege_ability_permille: bonus,
                },
                ..Default::default()
            },
        );
    }
    rules.policies.insert(
        "propagate_religion".into(),
        TradingPolicyDef {
            unique: true,
            propagation: true,
            can_select: unlocked,
            can_maintain: Some(share(350)),
            ..Default::default()
        },
    );
    rules
}

fn market(owned: u32, rules: TradingPolicyRules) -> World {
    let mut catalog = ScriptCatalog::default();
    let rule = catalog
        .faith_rules
        .propagate_religion
        .get_or_insert_default();
    rule.factor = Money::ONE;
    rule.base_conversion_speed = Money::TWO;
    let countries = [
        ("AAA", 1, "sky", "bay"),
        ("BBB", 100, "leaf", "bay"),
        ("CCC", 101, "sky", "hill"),
    ]
    .map(|(tag, id, faith, node)| {
        let mut c = Country::new(tag);
        c.capital = Some(id);
        c.mercantilism_milli = 0;
        c.religion = Some(faith.into());
        c.merchants.insert(node.into(), MerchantAssignment::Collect);
        c
    });
    let provinces = (1..=101)
        .map(|id| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(
                if id == 101 {
                    "CCC"
                } else if id <= owned {
                    "AAA"
                } else {
                    "BBB"
                }
                .into(),
            );
            p.controller = p.owner.clone();
            p.religion = Some(if id <= owned { "sky" } else { "leaf" }.into());
            p.development = Development {
                tax: Some(1),
                production: Some(1),
                manpower: Some(1),
            };
            (id, p)
        })
        .collect();
    World::new(countries, provinces, 1..=101, [], military_rules(), [])
        .unwrap()
        .with_trade_graph(
            TradeGraph::new(
                [
                    (
                        "bay".into(),
                        TradeNode {
                            members: (1..=100).collect(),
                            ..Default::default()
                        },
                    ),
                    (
                        "hill".into(),
                        TradeNode {
                            members: [101].into(),
                            ..Default::default()
                        },
                    ),
                ]
                .into(),
            )
            .unwrap(),
        )
        .with_economy_rules(EconomyRules {
            base_merchants: 1,
            merchant_power: Money::ZERO,
            ..Default::default()
        })
        .with_visibility_map([(1, 100), (1, 101), (100, 101)], BTreeMap::new())
        .with_religion_rules(ReligionRules {
            faiths: ["sky", "leaf"]
                .map(|id| {
                    (
                        id.into(),
                        Faith {
                            group: id.into(),
                            ..Default::default()
                        },
                    )
                })
                .into(),
            ..Default::default()
        })
        .with_trade_company_rules(TradeCompanyRules {
            ordinary: AutonomyCurve::default(),
            regions: [("shore".into(), [1, 100].into())].into(),
            ..Default::default()
        })
        .with_script_catalog(catalog)
        .with_trading_policy_rules(rules, day())
}

#[test]
fn policy_flags_require_valid_scopes_and_preserve_unknown_operands() {
    use crate::script::TriBool::Unknown;

    let w = market(50, rules());
    let eval = Evaluator::new(&w, day(), None);
    let flag = T::HasCountryFlag("absent".into());
    assert_eq!(eval.eval_trading_policy("ZZZ", "bay", &flag), Unknown);
    assert_eq!(eval.eval_trading_policy("AAA", "unknown", &flag), Unknown);
    let mixed = T::Not(Box::new(T::Or(vec![flag, T::Unsupported])));
    assert_eq!(eval.eval_trading_policy("AAA", "bay", &mixed), Unknown);
}

#[test]
fn trade_policy_same_day_rechecks_flags_without_detaching_unchanged_orders() {
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    rules.policies.get_mut("hostile_trading").unwrap().potential =
        Some(T::Not(Box::new(T::HasCountryFlag("disabled".into()))));
    let mut w = market(50, rules);
    w.set_trading_policy("AAA", "bay", "hostile_trading", day(), true)
        .unwrap();
    let published = w.clone();
    w.reconcile_trading_policies(day());
    assert!(std::ptr::eq(
        &*w.trading_policies,
        &*published.trading_policies
    ));

    w = w.with_initial_country_flags([("AAA".into(), ["disabled".into()].into())].into());
    w.reconcile_trading_policies(day());
    let pair = NetworkKey::new("AAA", "BBB");
    assert_eq!(w.trading_policy("AAA", "bay"), Some("maximize_profit"));
    assert_eq!(
        w.spy_rate_breakdown(&pair)
            .modifiers
            .targeted_offence_permille,
        0
    );
    assert_eq!(
        published.trading_policy("AAA", "bay"),
        Some("hostile_trading")
    );
    assert_eq!(
        published
            .spy_rate_breakdown(&pair)
            .modifiers
            .targeted_offence_permille,
        250
    );
}

#[test]
fn advancing_policy_date_shares_orders_until_recall_and_restores_the_clock() {
    let opening = market(50, rules());
    let mut w = opening.clone();
    w.set_trading_policy("AAA", "bay", "hostile_trading", day(), true)
        .unwrap();
    let published = w.clone();
    let tomorrow = day().checked_add_days(1).unwrap();
    let end = day().checked_add_months(12).unwrap();
    w.reconcile_trading_policies(tomorrow);
    assert_eq!(published.trading_policy_date, Some(day()));
    assert_eq!(w.trading_policy_date, Some(tomorrow));
    assert!(std::ptr::eq(
        &*w.trading_policies,
        &*published.trading_policies
    ));
    assert_eq!(w.change_log.revision, published.change_log.revision);

    // Same simulation clock on both captures isolates the private review date.
    let sim = Simulation::new(tomorrow);
    let saved = SavedGame::capture(&w, &sim, "AAA");
    assert_eq!(
        serde_json::to_vec(&saved).unwrap(),
        serde_json::to_vec(&SavedGame::capture(&published, &sim, "AAA")).unwrap()
    );
    let mut restored = saved.restore(&opening).unwrap().world;
    assert_eq!(restored.trading_policy_date, Some(tomorrow));
    assert_eq!(
        restored.capture_trading_policies(),
        published.capture_trading_policies()
    );
    assert_eq!(
        restored.restore_trading_policies(w.capture_trading_policies(), end),
        Err(Error::InvalidState)
    );
    assert_eq!(restored.trading_policy_date, Some(tomorrow));

    let spy = |world: &World| {
        world
            .spy_rate_breakdown(&NetworkKey::new("AAA", "BBB"))
            .modifiers
            .targeted_offence_permille
    };
    // 政策未变，但实际定向值被覆盖。到期的完整刷新仍须修复并发布外交变化。
    let mut expired = restored.clone();
    let ab = NetworkKey::new("AAA", "BBB");
    let mut overwritten = expired.spy_rate_breakdown(&ab).modifiers;
    overwritten.offence_permille = overwritten.targeted_offence_permille;
    overwritten.targeted_offence_permille = 0;
    expired.set_spy_modifiers(ab.clone(), overwritten);
    expired.take_change_log();
    assert_eq!(spy(&expired), 0);
    expired.reconcile_trading_policies(end);
    let slot = expired.trading_policy_slot("AAA", "bay").unwrap();
    assert_eq!(slot.policy.as_deref(), Some("hostile_trading"));
    assert_eq!(slot.cooldown_until, None);
    assert_eq!(spy(&expired), 250);
    assert_eq!(expired.espionage.modifiers[&ab].offence_permille, 250);
    assert!(
        expired
            .change_log
            .domains
            .contains(D::DIPLOMACY | D::TRADE | D::FAITH)
    );

    for world in [&mut w, &mut restored] {
        assert_eq!(spy(world), 250);
        world.set_merchant("AAA", "bay".into(), None).unwrap();
        let slot = world.trading_policy_slot("AAA", "bay").unwrap();
        assert_eq!(slot.policy, None);
        assert_eq!(slot.cooldown_until, Some(end));
        assert_eq!(spy(world), 0);
        world.reconcile_trading_policies(end);
        assert!(world.trading_policy_slot("AAA", "bay").is_none());
    }
    assert_eq!(
        published.trading_policy("AAA", "bay"),
        Some("hostile_trading")
    );
    assert_eq!(published.trading_policy_date, Some(day()));
    assert_eq!(spy(&published), 250);
}

#[test]
fn policy_review_date_is_private_when_switching_seats() {
    use crate::sync::{
        SeatFrame,
        SeatSyncTarget::{Country, Observer},
    };
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    let opening = market(50, rules);
    let mut w = opening.clone();
    let tomorrow = day().checked_add_days(1).unwrap();
    w.reconcile_trading_policies(tomorrow);
    // 同形订单，只有读档一侧的 BBB 禁止选择敌对贸易。
    let locked = w
        .clone()
        .with_initial_country_flags([("BBB".into(), ["locked".into()].into())].into());
    let restored = SavedGame::capture(&locked, &Simulation::new(tomorrow), "BBB")
        .restore(&opening)
        .unwrap()
        .world;
    let quote =
        |world: &World| world.quote_trading_policy("BBB", "bay", "hostile_trading", tomorrow);
    assert!(quote(&w).is_ok());
    assert_eq!(quote(&restored), Err(Error::CannotSelect));
    let mut sink = EventSink::for_commit();
    for tag in ["AAA", "BBB", "AAA", "BBB"] {
        sink.push(
            tomorrow,
            EventKind::ForcesChanged {
                country: tag.into(),
            },
        );
    }
    let events = sink.into_events();
    let mut mirror = w.clone();
    let states = vec![2; *w.provinces().keys().next_back().unwrap() as usize + 1];
    let observer = Observer {
        focus: Some("BBB".into()),
    };
    for (target, human, source, expected) in [
        (Country("AAA".into()), "AAA", &w, vec![1_u64, 3]),
        (observer, "AAA", &restored, vec![]),
        (Country("BBB".into()), "BBB", &restored, vec![2, 4]),
    ] {
        let humans = [human];
        let frame = || SeatFrame {
            date: tomorrow,
            humans: &humans,
            events: &events,
        };
        let (base, _) = w.extract_seat_baseline(target.clone(), &states, frame());
        let (prior, _) = opening.extract_seat_baseline(target.clone(), &states, frame());
        assert_eq!(
            serde_json::to_vec(&base).unwrap(),
            serde_json::to_vec(&prior).unwrap()
        );
        let (seat, _) = source.extract_seat_baseline(target, &states, frame());
        let sequences: Vec<_> = seat.initial.events.iter().map(|event| event.seq).collect();
        assert_eq!(sequences, expected);
        mirror
            .apply_authoritative_baseline(&opening, &seat)
            .unwrap();
        mirror.reconcile_trading_policies(tomorrow);
        assert_eq!(quote(&mirror), Err(Error::Unavailable));
        assert_eq!(mirror.trading_policy_date, None);
        assert!(mirror.trading_policy_slot("AAA", "bay").is_none());
    }
}

#[test]
fn trade_policy_ai_keeps_human_orders_and_the_best_existing_policy() {
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    let mut w = market(50, rules);
    let actors = ["AAA".to_owned(), "BBB".to_owned()];
    let run = |world: &mut World| {
        world.direct_domestic_batch(
            &actors,
            &["AAA"],
            day(),
            day(),
            super::super::TradeLedger::default(),
            None,
        )
    };
    run(&mut w);
    assert_eq!(w.trading_policy("AAA", "bay"), Some("maximize_profit"));
    assert_eq!(
        w.trading_policy("BBB", "bay"),
        Some("maximize_profit_upgraded")
    );
    let state = w.capture_trading_policies();
    run(&mut w);
    assert_eq!(state, w.capture_trading_policies());
}

#[test]
fn trade_profit_replaces_node_power_without_self_qualification_or_cooldown_reset() {
    let mut rules = rules();
    rules
        .policies
        .get_mut("maximize_profit_upgraded")
        .unwrap()
        .can_select = Some(share(500));
    let mut short = market(49, rules.clone());
    assert_eq!(
        short.set_trading_policy("AAA", "bay", "maximize_profit_upgraded", day(), true),
        Err(Error::CannotSelect)
    );
    let mut w = market(50, rules);
    let power = |w: &World| w.trade_projection().nodes["bay"].powers["AAA"];
    assert_eq!(power(&w), Money::from(50));
    w.set_trading_policy("AAA", "bay", "maximize_profit", day(), true)
        .unwrap();
    assert_eq!(power(&w), Money::new(525, 1));
    w.set_trading_policy("AAA", "bay", "maximize_profit_upgraded", day(), true)
        .unwrap();
    assert_eq!(power(&w), Money::from(55));
    assert!(w.has_trading_policy("AAA", "bay", "maximize_profit", true));
    assert!(!w.has_trading_policy("AAA", "bay", "maximize_profit", false));
    w.set_trading_policy("AAA", "bay", "hostile_trading", day(), true)
        .unwrap();
    w.set_trading_policy("AAA", "bay", "maximize_profit", day(), true)
        .unwrap();
    let end = day().checked_add_months(12).unwrap();
    assert_eq!(
        w.quote_trading_policy(
            "AAA",
            "bay",
            "establish_communities",
            end.previous_day().unwrap()
        ),
        Err(Error::Cooldown(end))
    );
    w.set_trading_policy("AAA", "bay", "establish_communities", end, true)
        .unwrap();
    assert_eq!(power(&w), Money::from(50));
}

#[test]
fn shared_stations_restore_the_remaining_relation_bonus_after_recall() {
    let mut w = overlapping_market(rules());
    let mut posted = w.clone();
    for (node, id) in [
        ("bay", "establish_communities_upgraded"),
        ("hill", "establish_communities"),
    ] {
        posted
            .set_trading_policy("AAA", node, id, day(), true)
            .unwrap();
    }
    w.restore_trading_policies(posted.capture_trading_policies(), day())
        .unwrap();
    let key = ("AAA".to_owned(), "BBB".to_owned());
    assert_eq!(w.improve_relation_bonuses[&key], 200);
    w.set_improve_relation_bonus("AAA", "BBB", -1000);
    let prior = w.clone();
    w.set_merchant("BBB", "bay".into(), None).unwrap();
    assert_eq!(w.improve_relation_bonuses[&key], 150);
    w.set_merchant("BBB", "hill".into(), None).unwrap();
    assert!(!w.improve_relation_bonuses.contains_key(&key));
    assert_eq!(prior.improve_relation_bonuses[&key], -1000);
}

#[test]
fn trade_postings_target_only_shared_merchants_and_restore_diplomacy() {
    let base = market(50, rules());
    let ab = NetworkKey::new("AAA", "BBB");
    let ac = NetworkKey::new("AAA", "CCC");
    for (id, bonus) in [("hostile_trading", 250), ("hostile_trading_upgraded", 330)] {
        let mut w = base.clone();
        w.set_trading_policy("AAA", "bay", id, day(), true).unwrap();
        w = w.with_initial_country_flags([("AAA".into(), ["locked".into()].into())].into());
        w.reconcile_trading_policies(day());
        assert_eq!(
            w.spy_rate_breakdown(&ab)
                .modifiers
                .targeted_offence_permille,
            bonus
        );
        assert_eq!(
            w.spy_rate_breakdown(&ac)
                .modifiers
                .targeted_offence_permille,
            0
        );
        w.set_merchant("BBB", "bay".into(), None).unwrap();
        assert!(!w.trading_policies.pairs.contains_key("AAA"));
        assert_eq!(
            w.spy_rate_breakdown(&ab)
                .modifiers
                .targeted_offence_permille,
            0
        );
    }
    for (id, amount) in [
        ("establish_communities", 3450),
        ("establish_communities_upgraded", 3600),
    ] {
        let mut w = base.clone();
        w.set_trading_policy("AAA", "bay", id, day(), true).unwrap();
        let saved = w.capture_trading_policies();
        let mut w = base.clone();
        w.restore_trading_policies(saved, day()).unwrap();
        for target in ["BBB", "CCC"] {
            w.execute(
                Command::SendImproveRelations {
                    actor: "AAA".into(),
                    target: target.into(),
                },
                day(),
            )
            .unwrap();
        }
        let tick = |w: &mut World, month| {
            Simulation::new(
                day()
                    .checked_add_months(month)
                    .unwrap()
                    .previous_day()
                    .unwrap(),
            )
            .advance_days(w, 1, None)
        };
        let before = w.opinion_milli("BBB", "AAA").unwrap();
        let third = w.opinion_milli("CCC", "AAA").unwrap();
        tick(&mut w, 1);
        assert_eq!(w.opinion_milli("BBB", "AAA"), Some(before + amount));
        assert_eq!(w.opinion_milli("CCC", "AAA"), Some(third + 3000));
        w.set_merchant("AAA", "bay".into(), None).unwrap();
        tick(&mut w, 2);
        assert_eq!(w.opinion_milli("BBB", "AAA"), Some(before + amount + 3000));
    }
}

fn overlapping_market(rules: TradingPolicyRules) -> World {
    let base = market(50, rules);
    let mut economy = base.economy_rules().clone();
    economy.base_merchants = 2;
    let mut base = base.with_economy_rules(economy);
    for tag in ["AAA", "BBB"] {
        base.countries
            .get_mut(tag)
            .unwrap()
            .merchants
            .insert("hill".into(), MerchantAssignment::Collect);
        base.merchants_changed(tag, &["hill"]);
    }
    base
}

#[test]
fn overlapping_postings_keep_each_maximum_and_reconcile_removed_zero_pairs() {
    let mut rules = rules();
    // 负值与初始零取最大值，仍会形成显式零键。
    rules
        .policies
        .get_mut("hostile_trading_upgraded")
        .unwrap()
        .spy_permille = -1;
    let base = overlapping_market(rules);
    let mut w = base.clone();
    let ab = NetworkKey::new("AAA", "BBB");
    let cb = NetworkKey::new("CCC", "BBB");
    let spy = |w: &World, key: &NetworkKey| {
        w.spy_rate_breakdown(key)
            .modifiers
            .targeted_offence_permille
    };
    w.set_trading_policy("CCC", "hill", "hostile_trading_upgraded", day(), true)
        .unwrap();
    assert_eq!(w.trading_policies.pairs["CCC"].get(&cb), Some(&(0, 0)));
    let mut external = w.spy_rate_breakdown(&cb).modifiers;
    external.targeted_offence_permille = 250;
    w.set_spy_modifiers(cb.clone(), external);

    // 只刷新 AAA 时不能顺带改写 CCC 的实际值。
    w.set_trading_policy("AAA", "bay", "hostile_trading", day(), true)
        .unwrap();
    w.set_trading_policy("AAA", "hill", "establish_communities", day(), true)
        .unwrap();
    assert_eq!(spy(&w, &cb), 250);
    assert_eq!(w.trading_policies.pairs["AAA"][&ab], (250, 150));
    let mut restored = base;
    restored
        .restore_trading_policies(w.capture_trading_policies(), day())
        .unwrap();
    assert_eq!(restored.trading_policies.pairs, w.trading_policies.pairs);
    let relation = ("AAA".to_owned(), "BBB".to_owned());
    for world in [&mut w, &mut restored] {
        assert_eq!(spy(world, &ab), 250);
        assert_eq!(world.improve_relation_bonuses[&relation], 150);
        world.set_merchant("BBB", "bay".into(), None).unwrap();
        assert_eq!(spy(world, &ab), 0);
        assert_eq!(world.improve_relation_bonuses[&relation], 150);
        world.set_merchant("BBB", "hill".into(), None).unwrap();
        assert!(!world.improve_relation_bonuses.contains_key(&relation));
        assert!(
            !world
                .trading_policies
                .pairs
                .get("AAA")
                .is_some_and(|row| row.contains_key(&ab))
        );
        assert!(
            !world
                .trading_policies
                .pairs
                .get("CCC")
                .is_some_and(|row| row.contains_key(&cb))
        );
        assert_eq!(spy(world, &cb), 0);
    }
}

#[test]
fn recall_replaces_both_directions_and_keeps_unrelated_postings_shared() {
    let mut rules = rules();
    rules
        .policies
        .get_mut("hostile_trading")
        .unwrap()
        .relations_permille = 50;
    rules
        .policies
        .get_mut("establish_communities")
        .unwrap()
        .spy_permille = 100;
    let mut w = overlapping_market(rules);
    for (tag, node, policy) in [
        ("AAA", "bay", "hostile_trading"),
        ("AAA", "hill", "establish_communities"),
        ("BBB", "bay", "establish_communities"),
        ("BBB", "hill", "hostile_trading"),
        ("CCC", "hill", "hostile_trading"),
    ] {
        w.set_trading_policy(tag, node, policy, day(), true)
            .unwrap();
    }
    let original = w.clone();
    let check = |world: &World, actor: &str, host: &str, bonus: (i32, i32)| {
        let key = NetworkKey::new(actor, host);
        assert_eq!(world.trading_policies.pairs[actor][&key], bonus);
        assert_eq!(
            world
                .spy_rate_breakdown(&key)
                .modifiers
                .targeted_offence_permille,
            bonus.0
        );
        assert_eq!(
            world.improve_relation_bonuses[&(actor.to_owned(), host.to_owned())],
            bonus.1
        );
    };
    w.set_merchant("BBB", "bay".into(), None).unwrap();
    check(&original, "AAA", "BBB", (250, 150));
    check(&original, "BBB", "AAA", (250, 150));
    check(&w, "AAA", "BBB", (100, 150));
    check(&w, "BBB", "AAA", (250, 50));
    assert!(std::sync::Arc::ptr_eq(
        &original.trading_policies.pairs["CCC"],
        &w.trading_policies.pairs["CCC"]
    ));

    // 旧订单仍要求已撤回的商人。失败不能发布候选表或改写实际加成。
    let recalled = w.clone();
    assert_eq!(
        w.restore_trading_policies(original.capture_trading_policies(), day()),
        Err(TradingPolicyError::InvalidState)
    );
    assert_eq!(
        w.capture_trading_policies(),
        recalled.capture_trading_policies()
    );
    assert_eq!(w.trading_policies.pairs, recalled.trading_policies.pairs);
    check(&w, "CCC", "BBB", (250, 50));

    w.countries.insert("ZZZ".into(), Country::new("ZZZ"));
    w.change_tag_atomic("AAA", "ZZZ", day()).unwrap();
    check(&w, "ZZZ", "BBB", (100, 150));
    check(&w, "BBB", "ZZZ", (250, 50));
    check(&recalled, "CCC", "AAA", (250, 50));
    let migrated = w.clone();
    w.restore_trading_policies(migrated.capture_trading_policies(), day())
        .unwrap();
    assert_eq!(w.trading_policies.pairs, migrated.trading_policies.pairs);
}

#[test]
fn trade_routes_distinguish_selection_from_maintenance_and_release_siege_on_recall() {
    for (id, ability) in [
        ("improve_inland_routes", 100),
        ("improve_inland_routes_upgraded", 150),
    ] {
        let mut w = market(50, rules());
        w.set_trading_policy("AAA", "bay", id, day(), true).unwrap();
        for province in 41..=50 {
            w.transfer_debug_province(province, "BBB", false, day(), None);
        }
        w.reconcile_trading_policies(day());
        let siege = w.siege_context(Some("AAA"), 100, 10000);
        assert_eq!(
            (siege.artillery_cap, siege.siege_ability_permille),
            (6, ability)
        );
        assert_eq!(w.siege_context(Some("AAA"), 101, 10000).artillery_cap, 5);
        w.transfer_debug_province(40, "BBB", false, day(), None);
        w.reconcile_trading_policies(day());
        assert_eq!(w.siege_context(Some("AAA"), 100, 10000).artillery_cap, 5);
        let mut w = market(49, rules());
        assert_eq!(
            w.quote_trading_policy("AAA", "bay", id, day()),
            Err(Error::CannotSelect)
        );
        w = w.with_estate_access(
            [("AAA".into(), ["free_improve_inland_routes".into()].into())].into(),
            BTreeMap::new(),
        );
        w.set_trading_policy("AAA", "bay", id, day(), true).unwrap();
        assert_eq!(w.siege_context(Some("AAA"), 100, 10000).artillery_cap, 6);
        w.set_merchant("AAA", "bay".into(), None).unwrap();
        assert_eq!(w.siege_context(Some("AAA"), 100, 10000).artillery_cap, 5);
    }
}

#[test]
fn formation_after_merchant_recall_restores_before_the_next_policy_review() {
    use crate::script::{DecisionDef, EffectStmt as E};

    let opening = market(99, rules());
    let mut catalog = opening.script_catalog().clone();
    let transfer = E::Scope(
        ScopeRef::ProvinceId(100),
        vec![E::CedeProvince(ScopeRef::Root)],
    );
    for (id, effect) in [("transfer", transfer), ("form", E::ChangeTag("BBB".into()))] {
        catalog.decisions.insert(
            id.into(),
            DecisionDef {
                id: id.into(),
                title_key: String::new(),
                desc_key: String::new(),
                major: false,
                potential: T::Always(true),
                allow: T::Always(true),
                effect: vec![effect],
                ai_will_do: Default::default(),
            },
        );
    }
    let opening = opening.with_script_catalog(catalog);
    let decision = |id: &str| Command::EnactDecision {
        country: "CCC".into(),
        decision_id: id.into(),
    };
    let recall = |tag: &str| Command::SetMerchant {
        country: tag.into(),
        node: "bay".into(),
        assignment: None,
    };
    let sim = Simulation::new(day());
    let mut w = opening.clone();
    let policy = "establish_communities";
    let expected = w.trading_policy_quote("BBB", "bay", policy, day()).unwrap();
    w.execute(
        Command::SetTradingPolicy {
            country: "BBB".into(),
            expected,
        },
        day(),
    )
    .unwrap();
    w.execute(recall("BBB"), day()).unwrap();
    assert_eq!(
        w.quote_trading_policy("BBB", "bay", policy, day()),
        Err(Error::NoMerchant)
    );
    w.execute(decision("transfer"), day()).unwrap();
    assert!(!w.is_playable_country("BBB"));
    assert_eq!(
        w.trading_policy_slot("BBB", "bay"),
        Some(&TradingPolicySlot {
            policy: None,
            cooldown_until: day().checked_add_months(12),
        })
    );
    for shared in [true, false] {
        let mut branch = w.clone();
        if shared {
            branch
                .set_trading_policy("AAA", "bay", policy, day(), true)
                .unwrap();
        } else {
            branch.execute(recall("AAA"), day()).unwrap();
        }
        SavedGame::capture(&branch, &sim, "CCC")
            .restore(&opening)
            .unwrap();
        branch.execute(decision("form"), day()).unwrap();
        let mut restored = SavedGame::capture(&branch, &sim, "BBB")
            .restore(&opening)
            .unwrap()
            .world;
        assert!(restored.was_tag("BBB", "CCC"));
        assert!(restored.trading_policy_slot("BBB", "hill").is_some());
        assert!(restored.trading_policy_slot("BBB", "bay").is_none());
        let orders = restored.capture_trading_policies();
        assert_eq!(orders.contains_key("bay"), shared);
        assert_eq!(
            restored.trading_policy("AAA", "bay"),
            shared.then_some(policy)
        );

        let mut invalid = orders.clone();
        invalid.entry("bay".into()).or_default().clear();
        assert_eq!(
            restored.restore_trading_policies(invalid, day()),
            Err(Error::InvalidState)
        );
        assert_eq!(restored.capture_trading_policies(), orders);
    }
}

#[test]
fn trade_propagation_reserves_one_node_and_converts_only_for_the_new_holder() {
    let mut w = market(50, rules());
    let id = "propagate_religion";
    let opening = w.clone();
    let expected = w.trading_policy_quote("AAA", "bay", id, day()).unwrap();
    w.execute(
        Command::SetTradingPolicy {
            country: "AAA".into(),
            expected,
        },
        day(),
    )
    .unwrap();
    let restored = SavedGame::capture(&w, &Simulation::new(day()), "AAA")
        .restore(&opening)
        .unwrap()
        .world;
    assert_eq!(
        restored.capture_trading_policies(),
        w.capture_trading_policies()
    );
    assert_eq!(
        restored.capture_trade_propagation(),
        w.capture_trade_propagation()
    );
    assert_eq!(
        w.set_trading_policy("BBB", "bay", id, day(), true),
        Err(Error::Occupied)
    );
    let mut forced = w.clone().with_economy_rules(EconomyRules {
        base_merchants: 0,
        ..Default::default()
    });
    forced.recall_excess_merchants(["AAA".into()].into());
    assert!(forced.trade_propagation("AAA", "bay").is_none());
    forced
        .set_trading_policy("BBB", "bay", id, day(), true)
        .unwrap();
    let mut converted = w.clone();
    converted
        .change_state_religion("AAA", "leaf", day(), FaithChangeOrigin::Manual, None)
        .unwrap();
    assert!(converted.trading_policy("AAA", "bay").is_none());
    converted
        .set_trading_policy("BBB", "bay", id, day(), true)
        .unwrap();
    w.set_merchant("AAA", "bay".into(), None).unwrap();
    assert!(w.trade_propagation("AAA", "bay").is_none());
    w.set_trading_policy("BBB", "bay", id, day(), true).unwrap();
    let target = w
        .trade_propagation("BBB", "bay")
        .unwrap()
        .target
        .clone()
        .unwrap();
    assert_eq!(
        w.province(target.province).unwrap().religion.as_deref(),
        Some("sky")
    );
    w.advance_conversions(target.task.completes_on);
    assert_eq!(
        w.province(target.province).unwrap().religion.as_deref(),
        Some("leaf")
    );
}

#[test]
fn ledger_policy_review_tracks_same_day_share_and_flag_changes() {
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    rules
        .policies
        .get_mut("improve_inland_routes")
        .unwrap()
        .potential = Some(T::Not(Box::new(T::Or(vec![
        T::HasCountryFlag("disabled".into()),
        T::HasCountryFlag("upgraded".into()),
    ]))));
    let mut world = market(50, rules);
    world
        .set_trading_policy("AAA", "bay", "improve_inland_routes", day(), true)
        .unwrap();
    let mut ledger = crate::world::TradeLedger::default();
    let share = |w: &World, ledger: &crate::world::TradeLedger| {
        let cached = ledger.node_power(w, "bay");
        let direct = w.trade_node_power("bay");
        for actor in ["AAA", "BBB", "CCC"] {
            assert_eq!(cached.for_country(actor), direct.for_country(actor));
        }
        cached.for_country("AAA").unwrap().0
    };
    let previous = share(&world, &ledger);
    for flag in ["disabled", "upgraded"] {
        let mut flagged = world
            .clone()
            .with_initial_country_flags([("AAA".into(), [flag.into()].into())].into());
        flagged.review_trading_policies(day(), Some((&mut ledger, 0)));
        assert_eq!(
            flagged.trading_policy("AAA", "bay"),
            Some("maximize_profit")
        );
    }
    let revision = world.change_log().revision;
    for id in 40..=50 {
        world.transfer_debug_province(id, "BBB", false, day(), None);
    }
    assert!(share(&world, &ledger) < previous);
    ledger.land_committed(&world, revision, &(40..=50).collect::<Vec<_>>());
    assert!(share(&world, &ledger) < previous);
    world.review_trading_policies(day(), Some((&mut ledger, revision)));
    assert_eq!(world.trading_policy("AAA", "bay"), Some("maximize_profit"));
}

#[test]
fn local_review_rechecks_a_changed_merchant_and_global_share_nodes() {
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    rules.policies.get_mut("hostile_trading").unwrap().potential =
        Some(T::Not(Box::new(T::HasCountryFlag("disabled".into()))));
    let mut w = market(60, rules);
    w.set_trading_policy("AAA", "bay", "improve_inland_routes", day(), true)
        .unwrap();
    w.set_trading_policy("CCC", "hill", "hostile_trading", day(), true)
        .unwrap();
    let mut ledger = crate::world::TradeLedger::default();
    let previous = w.change_log.revision;
    w.review_trading_policies(day(), Some((&mut ledger, previous)));
    let mut w = w.with_initial_country_flags([("CCC".into(), ["disabled".into()].into())].into());
    let earlier = w.take_change_log();
    w.change_log.country(D::SCRIPT, "CCC");
    let nodes = ledger
        .review
        .as_ref()
        .unwrap()
        .affected(&w, day(), earlier.revision)
        .unwrap();
    assert_eq!(nodes, ["bay".into(), "hill".into()].into());
    let mut reference = w.clone();
    reference.reconcile_trading_policies(day());
    w.commit_change_log(earlier, Some(&mut ledger));
    assert_eq!(
        w.capture_trading_policies(),
        reference.capture_trading_policies()
    );
    assert_eq!(w.trading_policy("CCC", "hill"), Some("maximize_profit"));
}

#[test]
fn nested_commits_recheck_share_after_fallback_and_then_maintain_the_default() {
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    let enabled = T::Not(Box::new(T::HasCountryFlag("disabled".into())));
    rules.policies.get_mut("hostile_trading").unwrap().potential = Some(enabled.clone());
    // 默认政策可以选，但当前轮内已回退的派驻只在下一次复核时检查维持条件。
    rules
        .policies
        .get_mut("maximize_profit")
        .unwrap()
        .can_maintain = Some(enabled);
    rules
        .policies
        .get_mut("improve_inland_routes")
        .unwrap()
        .can_maintain = Some(share(500));
    let mut w = market(50, rules);
    w.set_trading_policy("AAA", "bay", "hostile_trading", day(), true)
        .unwrap();
    w.set_trading_policy("BBB", "bay", "improve_inland_routes", day(), true)
        .unwrap();
    let mut ledger = crate::world::TradeLedger::default();
    let earlier = w.take_change_log();
    assert_eq!(
        ledger.node_power(&w, "bay").for_country("BBB").unwrap().0,
        500
    );
    let pair = NetworkKey::new("AAA", "BBB");
    let published = w.clone();
    let effects = [crate::script::EffectStmt::SetCountryFlag("disabled".into())];
    w.country_effects("AAA", &effects, day(), None, None, |_| {})
        .unwrap();

    // AAA 回退增加分母，BBB 从一半降到一半以下，同次提交就要撤掉围城加成。
    for tag in ["AAA", "BBB"] {
        assert_eq!(w.trading_policy(tag, "bay"), Some("maximize_profit"));
    }
    assert_eq!(w.siege_context(Some("BBB"), 1, 10000).artillery_cap, 5);
    assert_eq!(
        published.siege_context(Some("BBB"), 1, 10000).artillery_cap,
        6
    );
    let spy = |world: &World| {
        world
            .spy_rate_breakdown(&pair)
            .modifiers
            .targeted_offence_permille
    };
    assert_eq!(spy(&published), 250);
    assert_eq!(spy(&w), 0);
    assert_eq!(published.trading_policies.pairs["AAA"][&pair], (250, 0));
    assert!(!w.trading_policies.pairs.contains_key("AAA"));

    w.change_log.country(D::ESTATES | D::MODIFIERS, "AAA");
    let mut reference = w.clone();
    reference.commit_change_log(earlier.clone(), None);
    ledger.transaction_committed(&w, earlier.revision, "AAA", &effects);
    w.commit_change_log(earlier, Some(&mut ledger));
    assert_eq!(w.trading_policy("AAA", "bay"), None);
    assert_eq!(w.trading_policy("BBB", "bay"), Some("maximize_profit"));
    assert_eq!(
        w.capture_trading_policies(),
        reference.capture_trading_policies()
    );
    assert_eq!(w.change_log.revision, reference.change_log.revision);
    assert_eq!(w.change_log.domains, reference.change_log.domains);
    assert_eq!(w.change_log.countries, reference.change_log.countries);
    assert_eq!(
        ledger.node_power(&w, "bay").for_country("BBB"),
        reference.trade_node_power("bay").for_country("BBB")
    );
}

fn foreign_flag_market(key: ModifierKey) -> World {
    let mut w = market(50, rules());
    let mut catalog = w.script_catalog().clone();
    w.countries.get_mut("BBB").unwrap().government = Some(GovernmentPublic {
        kind: "court".into(),
        base_rank: 1,
        slots: vec![],
        legacy: None,
    });
    let allow = T::Scope(
        ScopeRef::CountryTag("CCC".into()),
        Box::new(T::HasCountryFlag("open".into())),
    );
    let reform = serde_json::from_value(serde_json::json!({
        "id":"court", "conditionals":[{
            "allow": allow, "gate":"runtime", "modifiers":[[key, ModifierValue::Permille(1000)]]
        }]
    }))
    .unwrap();
    catalog
        .government_rules
        .reforms
        .insert("court".into(), reform);
    catalog.government_rules.governments.insert(
        "court".into(),
        GovernmentDef {
            id: "court".into(),
            basic_reform: Some("court".into()),
            ..Default::default()
        },
    );
    w.with_script_catalog(catalog)
}

#[test]
fn conditional_flag_rechecks_each_owner_without_executing_preview_effects() {
    use crate::script::EffectStmt;
    let mut w = foreign_flag_market(ModifierKey::ProvinceTradePowerModifier);
    let mut ledger = crate::world::TradeLedger::default();
    let effects = [
        EffectStmt::ScriptDescription("notice".into()),
        EffectStmt::If {
            branches: vec![(
                T::HasCountryFlag("open".into()),
                vec![EffectStmt::ClrCountryFlag("open".into())],
            )],
            otherwise: vec![EffectStmt::SetCountryFlag("open".into())],
        },
        EffectStmt::PreviewEffects(vec![EffectStmt::ClrCountryFlag("open".into())]),
    ];
    let read = |w: &World, ledger: &crate::world::TradeLedger| {
        let power = ledger.node_power(w, "bay");
        let direct = w.trade_node_power("bay");
        for tag in ["AAA", "BBB", "CCC"] {
            assert_eq!(power.for_country(tag), direct.for_country(tag));
        }
        power.for_country("AAA").unwrap().0
    };
    assert_eq!(read(&w, &ledger), 500);
    let toggle = |w: &mut World, ledger: &mut crate::world::TradeLedger| {
        let earlier = w.take_change_log();
        w.country_effects("CCC", &effects, day(), None, None, |_| {})
            .unwrap();
        ledger.transaction_committed(w, earlier.revision, "CCC", &effects);
        earlier
    };
    // CCC 不在节点内。其真实分支会切换 BBB 的省权，说明里的清旗不执行。
    for expected in [333, 500] {
        let earlier = toggle(&mut w, &mut ledger);
        assert_eq!(read(&w, &ledger), expected);
        w.commit_change_log(earlier, Some(&mut ledger));
        assert_eq!(ledger.income(&w, "AAA"), w.trade_income("AAA"));
    }

    // 先只在上游收集。下游 bay 只贡献反向省权，尚未结算当地货值。
    let mut nodes = w.trade_graph().nodes().clone();
    nodes.get_mut("hill").unwrap().outgoing.insert("bay".into());
    let mut economy = w.economy_rules().clone();
    economy.trade_propagate_divider = Money::ONE;
    economy.trade_propagate_threshold = Money::ZERO;
    w = w
        .with_trade_graph(TradeGraph::new(nodes).unwrap())
        .with_economy_rules(economy);
    // 默认货值下，hill 的月收入按千分位分账后 CCC 所得为零，完整投影不列零项。
    assert_eq!(w.trade_income("CCC"), Money::ZERO);
    assert!(!w.trade_projection().income.contains_key("CCC"));

    // 沿用合流用例的产量和年价，让开旗前后的分账都能在月度精度下观察。
    let mut economy = w.economy_rules().clone();
    economy.goods_produced_per_dev = Money::ONE;
    economy.default_trade_good_price = Money::from(12);
    w = w.with_economy_rules(economy);
    let mut ledger = crate::world::TradeLedger::default();
    let check = |w: &World, ledger: &crate::world::TradeLedger, tag: &str| {
        let income = ledger.income(w, tag);
        assert_eq!(income, crate::world::TradeLedger::default().income(w, tag));
        assert_eq!(income, w.trade_projection().income[tag]);
        income
    };
    let before = check(&w, &ledger, "CCC");
    let earlier = toggle(&mut w, &mut ledger);
    w.commit_change_log(earlier, Some(&mut ledger));
    assert!(check(&w, &ledger, "CCC") < before);
    assert_eq!(read(&w, &ledger), 333);

    // 清旗后不读就转地。旧省权不得跨过下一笔提交，再从上游询价后补下游货值。
    let earlier = toggle(&mut w, &mut ledger);
    w.commit_change_log(earlier, Some(&mut ledger));
    let revision = w.change_log().revision;
    w.transfer_debug_province(51, "AAA", false, day(), None);
    ledger.land_committed(&w, revision, &[51]);
    check(&w, &ledger, "CCC");
    assert!(read(&w, &ledger) > 500);
    check(&w, &ledger, "AAA");
    check(&w, &ledger, "BBB");
}

#[test]
fn foreign_flag_reprices_goods_and_power_before_maintaining_orders() {
    use crate::script::EffectStmt;

    for key in [
        ModifierKey::ProvinceTradePowerModifier,
        ModifierKey::GlobalTradePower,
        ModifierKey::GoodsProducedModifier,
    ] {
        let mut w = foreign_flag_market(key);
        w.set_trading_policy("AAA", "bay", "improve_inland_routes", day(), true)
            .unwrap();
        let mut ledger = crate::world::TradeLedger::default();
        let power = |world: &World, ledger: &crate::world::TradeLedger| {
            let share = ledger.node_power(world, "bay").for_country("AAA");
            assert_eq!(share, world.trade_node_power("bay").for_country("AAA"));
            share.unwrap().0
        };
        assert_eq!(power(&w, &ledger), 500);
        let income = ledger.income(&w, "AAA");
        let goods_only = key == ModifierKey::GoodsProducedModifier;
        // CCC 不属于 bay。只改货值时保留派驻，省权或国家倍率变化导致失格时立即撤销。
        for (effect, expected, enabled) in [
            (
                EffectStmt::SetCountryFlag("open".into()),
                if goods_only { 500 } else { 333 },
                true,
            ),
            (EffectStmt::ClrCountryFlag("open".into()), 500, false),
        ] {
            let earlier = w.take_change_log();
            w.script_country_change("CCC", &effect, day());
            ledger.transaction_committed(&w, earlier.revision, "CCC", &[effect]);
            assert_eq!(power(&w, &ledger), expected);
            w.commit_change_log(earlier, Some(&mut ledger));
            assert_eq!(
                w.trading_policy("AAA", "bay"),
                goods_only.then_some("improve_inland_routes")
            );
            assert_eq!(
                w.siege_context(Some("AAA"), 100, 10000).artillery_cap,
                if goods_only { 6 } else { 5 }
            );
            ledger.sync(&w);
            assert_eq!(power(&w, &ledger), expected);
            let actual = ledger.income(&w, "AAA");
            assert_eq!(actual, w.trade_income("AAA"));
            if goods_only {
                assert_eq!(actual > income, enabled);
            }
        }

        // 前一笔不一定会读力量。下一笔转地，即使国家修正未变也不可沿用此前的省权。
        let earlier = w.take_change_log();
        let flag = EffectStmt::SetCountryFlag("unrelated".into());
        w.script_country_change("CCC", &flag, day());
        ledger.transaction_committed(&w, earlier.revision, "CCC", &[flag]);
        w.commit_change_log(earlier, Some(&mut ledger));
        let revision = w.change_log().revision;
        w.transfer_debug_province(51, "AAA", false, day(), None);
        ledger.land_committed(&w, revision, &[51]);
        assert!(power(&w, &ledger) > 500);
        assert_eq!(ledger.income(&w, "AAA"), w.trade_income("AAA"));
    }
}

#[test]
fn full_review_rechecks_flags_and_recalled_orders_even_for_a_repeated_policy() {
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    let def = rules.policies.get_mut("hostile_trading").unwrap();
    def.potential = Some(T::Not(Box::new(T::Or(vec![
        T::HasCountryFlag("disabled".into()),
        T::HasCountryFlag("upgraded".into()),
    ]))));
    def.can_maintain = Some(T::HasCountryFlag("enabled".into()));
    let flags = |extra: &str| -> BTreeMap<String, BTreeSet<String>> {
        [
            ("AAA".into(), ["enabled".into(), extra.into()].into()),
            ("AAB".into(), ["disabled".into()].into()),
            ("CCC".into(), ["upgraded".into()].into()),
        ]
        .into()
    };
    let w = market(50, rules).with_initial_country_flags(flags("other"));
    let mut economy = w.economy_rules().clone();
    economy.base_merchants = 2;
    let mut w = w.with_economy_rules(economy);
    // 第二处为已有派驻，复核不应按当前派遣范围重新报价。
    w.countries
        .get_mut("AAA")
        .unwrap()
        .merchants
        .insert("hill".into(), MerchantAssignment::Collect);
    w.merchants_changed("AAA", &["hill"]);
    for node in ["bay", "hill"] {
        w.set_trading_policy("AAA", node, "hostile_trading", day(), true)
            .unwrap();
    }
    assert!(
        w.policy_review_nodes(day(), w.trade_graph())
            .iter()
            .all(|(_, review)| !review)
    );
    let published = w.clone();
    let spy = |w: &World, host: &str| {
        w.spy_rate_breakdown(&NetworkKey::new("AAA", host))
            .modifiers
            .targeted_offence_permille
    };
    assert_eq!(spy(&w, "CCC"), 250);

    // 模拟派驻已改、事务尚未标脏。第一处同名订单仍有效，第二处只保留冷却。
    w.countries.get_mut("AAA").unwrap().merchants.remove("hill");
    w.reconcile_trading_policies(day());
    assert_eq!(w.trading_policy("AAA", "bay"), Some("hostile_trading"));
    assert_eq!(w.trading_policy("AAA", "hill"), None);
    let end = day().checked_add_months(12).unwrap();
    assert_eq!(
        w.trading_policy_slot("AAA", "hill").unwrap().cooldown_until,
        Some(end)
    );
    assert_eq!((spy(&w, "BBB"), spy(&w, "CCC")), (250, 0));
    let saved = w.capture_trading_policies();
    w.restore_trading_policies(saved.clone(), day()).unwrap();
    assert_eq!(w.capture_trading_policies(), saved);
    w.reconcile_trading_policies(end);
    assert!(w.trading_policy_slot("AAA", "hill").is_none());

    // 同日切换第二个禁用旗标，两节点均须按原顺序回退并撤销各自双边加成。
    let mut changed = published
        .clone()
        .with_initial_country_flags(flags("upgraded"));
    let mut reference = changed.clone();
    for node in ["bay", "hill"] {
        assert!(reference.review_node(node, day(), None));
    }
    reference.refresh_policy_consumers();
    changed.reconcile_trading_policies(day());
    assert_eq!(
        changed.capture_trading_policies(),
        reference.capture_trading_policies()
    );
    assert_eq!(changed.change_log.revision, reference.change_log.revision);
    for host in ["BBB", "CCC"] {
        assert_eq!(spy(&changed, host), 0);
        assert_eq!(spy(&published, host), 250);
    }
}

#[test]
fn missing_flag_rows_preserve_the_next_posted_country() {
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    rules
        .policies
        .get_mut("hostile_trading")
        .unwrap()
        .can_maintain = Some(T::Not(Box::new(T::HasCountryFlag("disabled".into()))));
    let mut w = market(50, rules);
    for (tag, node) in [("AAA", "bay"), ("BBB", "bay"), ("CCC", "hill")] {
        w.set_trading_policy(tag, node, "hostile_trading", day(), true)
            .unwrap();
    }

    // AAA 和 BBB 缺行，中间有未派驻者。只有 CCC 的政策应在当日回退。
    w = w.with_initial_country_flags(
        ["AAB", "CCC"]
            .map(|tag| (tag.into(), ["disabled".into()].into()))
            .into(),
    );
    let nodes = w.policy_review_nodes(day(), w.trade_graph());
    assert_eq!(
        nodes,
        [(Cow::Borrowed("bay"), false), (Cow::Borrowed("hill"), true)]
    );
    w.reconcile_trading_policies(day());
    for tag in ["AAA", "BBB"] {
        assert_eq!(w.trading_policy(tag, "bay"), Some("hostile_trading"));
    }
    assert_eq!(w.trading_policy("CCC", "hill"), Some("maximize_profit"));
}

#[test]
fn review_keeps_trailing_recall_and_lost_land_in_node_order() {
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    let mut w = market(50, rules);
    w.set_trading_policy("BBB", "bay", "hostile_trading", day(), true)
        .unwrap();
    let pair = NetworkKey::new("BBB", "AAA");
    assert_eq!(
        w.spy_rate_breakdown(&pair)
            .modifiers
            .targeted_offence_permille,
        250
    );

    // 同一提交尚未标脏，bay 最后的订单已撤商，hill 的派驻国已无地。
    w.countries.get_mut("BBB").unwrap().merchants.remove("bay");
    w.owned_land.remove("CCC");
    assert!(
        w.policy_review_nodes(day(), w.trade_graph())
            .iter()
            .all(|(_, review)| *review)
    );
    let mut reference = w.clone();
    for node in ["bay", "hill"] {
        assert!(reference.review_node(node, day(), None));
    }
    reference.refresh_policy_consumers();
    w.reconcile_trading_policies(day());
    assert_eq!(
        w.capture_trading_policies(),
        reference.capture_trading_policies()
    );
    assert_eq!(w.change_log.revision, reference.change_log.revision);
    assert_eq!(w.trading_policy("CCC", "hill"), None);
    assert_eq!(
        w.spy_rate_breakdown(&pair)
            .modifiers
            .targeted_offence_permille,
        0
    );
    let until = day().checked_add_months(12).unwrap();
    assert_eq!(
        w.trading_policy_slot("BBB", "bay").unwrap().cooldown_until,
        Some(until)
    );
    w.reconcile_trading_policies(until);
    assert!(w.trading_policy_slot("BBB", "bay").is_none());
}

#[test]
fn same_shape_order_replacement_and_rule_change_recheck_eligibility() {
    let mut rules = rules();
    rules.default_policy = Some("maximize_profit".into());
    let mut opening = market(50, rules.clone());
    opening.reconcile_trading_policies(day());
    let mut active = opening.clone();
    active
        .set_trading_policy("AAA", "bay", "hostile_trading", day(), true)
        .unwrap();
    let saved = active.capture_trading_policies();
    let mut loaded = opening.clone();
    loaded
        .restore_trading_policies(saved.clone(), day())
        .unwrap();

    // 两份世界都有相同的派驻和节点，政策与冷却已被替换。
    let until = day().checked_add_months(12).unwrap();
    for mut w in [active, loaded] {
        w.reconcile_trading_policies(until.previous_day().unwrap());
        assert_eq!(w.capture_trading_policies(), saved);
        w.reconcile_trading_policies(until);
        assert_eq!(w.trading_policy("AAA", "bay"), Some("hostile_trading"));
        assert_eq!(
            w.trading_policy_slot("AAA", "bay").unwrap().cooldown_until,
            None
        );

        // 只换声明，不改订单。之后即使没有新的日志标记，也须读第三国的当前旗标。
        w.reconcile_trading_policies(until);
        let mut next = rules.clone();
        let closed = T::Scope(
            ScopeRef::CountryTag("CCC".into()),
            Box::new(T::HasCountryFlag("closed".into())),
        );
        next.policies
            .get_mut("hostile_trading")
            .unwrap()
            .can_maintain = Some(T::Not(Box::new(closed)));
        w = w.with_trading_policy_rules(next, until);
        let spy = |w: &World| {
            w.spy_rate_breakdown(&NetworkKey::new("AAA", "BBB"))
                .modifiers
                .targeted_offence_permille
        };
        assert_eq!(spy(&w), 250);
        w = w.with_initial_country_flags([("CCC".into(), ["closed".into()].into())].into());
        w.reconcile_trading_policies(until);
        assert_eq!(w.trading_policy("AAA", "bay"), Some("maximize_profit"));
        assert_eq!(spy(&w), 0);
    }
    assert_eq!(
        opening.trading_policy("AAA", "bay"),
        Some("maximize_profit")
    );
}
