// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::script::trade_investments::trade_overlay;

#[test]
fn trade_node_scopes_follow_prev_and_first_matching_share_band() {
    use crate::{content::LayerKind, encoding::Eu4Tape, world::OpeningWorld};
    use augustus_core::{
        Command, EconomyRules, MerchantAssignment,
        script::{Evaluator, ScopeContext, TriBool},
    };
    use std::fmt::Write;
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut source = String::from(
        r#"
        maximize_profit = { cooldown = no trade_power = { duration = -1 power_modifier = 0.05 key = market } }
        maximize_profit_upgraded = { cooldown = no trade_power = { duration = -1 power_modifier = 0.10 key = market } }
        hostile_trading = { countries_with_merchant_modifier = { spy_offence = 0.25 } }
        hostile_trading_upgraded = { countries_with_merchant_modifier = { spy_offence = 0.33 } }
        improve_inland_routes = { node_province_modifier = { siege_ability = 0.10 artillery_levels_available_vs_fort = 1 } }
        improve_inland_routes_upgraded = { node_province_modifier = { siege_ability = 0.15 artillery_levels_available_vs_fort = 1 } }
        establish_communities = { countries_with_merchant_modifier = { improve_relation_modifier = 0.15 } }
        establish_communities_upgraded = { countries_with_merchant_modifier = { improve_relation_modifier = 0.20 } }
        propagate_religion = { unique = yes center_of_reformation = yes can_select = {
            FROM = { has_trader = ROOT is_node_in_trade_company_region = yes }
    "#,
    );
    for n in (5..=45).step_by(5) {
        let keyword = if n == 5 { "if" } else { "else_if" };
        writeln!(source,"{keyword} = {{ limit = {{ has_country_flag = {n}_trade_power_for_propogate_religion }} FROM = {{ trade_share = {{ country = ROOT share = {n} }} }} }}").unwrap();
    }
    source.push_str("else_if = { limit = { has_country_flag = storm } always = no } else = { always = yes } } }");
    let (_dir, stack) = trade_overlay(
        &base,
        &[
            ("common/trading_policies/ports.txt", &source),
            (
                "common/tradenodes/tide.txt",
                "bay = { members = { 1 4 5 } } hill = { members = { 2 3 6 } }",
            ),
            (
                "common/trade_companies/shore.txt",
                "shore = { provinces = { 1 } }",
            ),
        ],
    );
    let mut layers = stack.layers().to_vec();
    let overlay = layers.last_mut().unwrap();
    overlay.kind = LayerKind::Dlc;
    overlay.id = "Cradle of Civilization".into();
    let stack = ContentStack::from_layers(layers);
    let (opening, _) =
        OpeningWorld::load_requested_with_scripts(&stack, None, None, None, true).unwrap();
    let date = opening.start_date();
    let mut w = opening.into_world().with_economy_rules(EconomyRules {
        base_merchants: 2,
        ..Default::default()
    });
    assert_eq!(w.trading_policy_rules().policies.len(), 9);
    assert_eq!(w.trading_policy_rules().cooldown_months, 12);
    for actor in ["FRA", "ENG"] {
        w.execute(
            Command::SetMerchant {
                country: actor.into(),
                node: "bay".into(),
                assignment: Some(MerchantAssignment::Collect),
            },
            date,
        )
        .unwrap();
    }
    assert_eq!(w.trading_policy("FRA", "bay"), Some("maximize_profit"));
    w.set_trading_policy("ENG", "bay", "maximize_profit_upgraded", date, true)
        .unwrap();
    let tape = jomini::TextTape::from_slice(
        br#"
        match = { any_active_trade_node = {
            any_country_active_in_node = { NOT = { tag = ROOT }
                trading_policy_or_upgraded_policy_in_node = { node = PREV policy = maximize_profit }
                NOT = { trading_policy_in_node = { node = PREV policy = maximize_profit } }
            }
            any_trade_node_member_province = { owned_by = ROOT PREV = { has_trader = ROOT } }
        } }
        count = { calc_true_if = { amount = 2 all_trade_node = {
            calc_true_if = { amount = 3 all_trade_node_member_province = { always = yes } }
        } } }
        invalid = { FROM = { owned_by = ROOT } }
    "#,
    )
    .unwrap();
    let fields = Field::read(tape.eu4_reader(), 0).unwrap();
    let mut compiler = Compiler {
        path: "scope.txt".into(),
        macros: &Macros::default(),
        diagnostics: &mut vec![],
        calls: vec![],
        depth: 0,
        macro_budget: None,
    };
    let mut expr = |i: usize| compiler.conditions(&fields[i], &[], false);
    let eval = Evaluator::new(&w, date, None);
    let ctx = ScopeContext::country("FRA");
    assert!(eval.eval_bool(&ctx, &expr(0)));
    assert!(eval.eval_bool(&ctx, &expr(1)));
    assert_eq!(
        eval.eval_trading_policy("FRA", "bay", &expr(2)),
        TriBool::Unknown
    );
    let gate = w.trading_policy_rules().policies["propagate_religion"]
        .can_select
        .as_ref()
        .unwrap();
    let test = |flags: &[u32]| {
        let flags = flags
            .iter()
            .map(|n| format!("{n}_trade_power_for_propogate_religion"))
            .collect();
        let world = w
            .clone()
            .with_initial_country_flags([("FRA".into(), flags)].into());
        Evaluator::new(&world, date, None).eval_trading_policy("FRA", "bay", gate)
    };
    assert_eq!(test(&[45]), TriBool::False);
    assert_eq!(test(&[45, 5]), TriBool::True);
    assert_eq!(test(&[]), TriBool::True);
}

#[test]
fn trading_policies_keep_distinct_gates_and_only_policy_conversion_weights() {
    let (_dir, stack) = trade_overlay(
        &ContentStack::from_layers(vec![]),
        &[
            (
                "common/trading_policies/river.txt",
                r#"
            river = { can_select = { share = 62 } cooldown = no
                trade_power = { duration = -1 key = river power_modifier = 0.125 } }
            shrine = { unique = yes can_select = { share = 52 }
                can_maintain = { share = 31 } center_of_reformation = yes }
            broken = { unique_per_node = yes }
        "#,
            ),
            (
                "common/religious_conversions/lights.txt",
                r#"
            beacon = { trading_policy = yes base_conversion_speed = 1.75
                target_province_weights = { factor = 7
                    modifier = { factor = 0 owned = no }
                    modifier = { factor = 1.25 FROM = { flag = dusk } }
                }
            }
            tower = { trading_policy = no base_conversion_speed = 9 }
        "#,
            ),
        ],
    );
    let policies = compile_trading_policies(&stack).unwrap();
    let [river, shrine, broken] = policies.declarations.as_slice() else {
        panic!()
    };
    assert!(broken.report.blocked() && !shrine.report.blocked());
    assert_eq!(river.data.cooldown, Some(false));
    assert!(river.data.can_select.is_some() && river.data.can_maintain.is_none());
    assert_eq!(
        river.data.trade_power.as_ref().unwrap().power_modifier,
        Some(Money::new(125, 3))
    );
    assert_eq!(shrine.data.unique, Some(true));
    assert_eq!(
        shrine.data.can_maintain.as_ref().unwrap()[0]
            .value
            .as_deref(),
        Some("31")
    );
    let conversions = compile_policy_conversions(&stack).unwrap();
    let [beacon] = conversions.declarations.as_slice() else {
        panic!()
    };
    assert_eq!(beacon.data.base_conversion_speed, Some(Money::new(175, 2)));
    let weights = beacon.data.target_province_weights.as_ref().unwrap();
    assert_eq!(weights.factor, Some(Money::from(7)));
    assert_eq!(weights.modifiers[0].factor, Money::ZERO);
    assert_eq!(
        weights.modifiers[1].conditions[0].children[0]
            .value
            .as_deref(),
        Some("dusk")
    );
    assert_eq!(beacon.report.hooks, ["on_convert_by_trade_policy"]);
    let (_mod, replaced) = trade_overlay(
        &stack,
        &[(
            "common/religious_conversions/change.txt",
            "beacon = { trading_policy = no } tower = { trading_policy = yes base_conversion_speed = 2 target_province_weights = { factor = 1 } }",
        )],
    );
    let selected = compile_policy_conversions(&replaced).unwrap();
    assert_eq!(selected.declarations.len(), 1);
    assert_eq!(selected.declarations[0].id, "tower");
}
