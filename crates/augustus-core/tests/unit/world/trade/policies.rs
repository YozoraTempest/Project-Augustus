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
