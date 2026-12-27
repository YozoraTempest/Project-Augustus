// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::encoding::Eu4Tape;

#[test]
fn compiles_each_condition_and_both_effect_phases() {
    let source = b"sample = {
        condition = { tooltip = TEST_DENIED potential = { tag = AAA } allow = { FROM = { tag = BBB } } }
        condition = { allow = { FROM = { tag = CCC } } }
        pre_effect = { set_country_flag = before }
        effect = { FROM = { set_country_flag = after } }
    }";
    let tape = jomini::TextTape::from_slice(source).unwrap();
    let fields = Field::read(tape.eu4_reader(), 0).unwrap();
    let mut catalog = ScriptCatalog::default();
    let mut diagnostics = Vec::new();
    let macros = super::super::Macros::default();
    compile(
        &mut Compiler {
            path: "test.txt".into(),
            diagnostics: &mut diagnostics,
            macros: &macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        },
        &fields[0],
        &mut catalog,
    );
    let rule = &catalog.diplomatic_action_scripts["sample"];
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(rule.conditions.len(), 2);
    assert_eq!(
        rule.conditions[0].localisation_key.as_deref(),
        Some("TEST_DENIED")
    );
    assert_eq!(rule.conditions[1].potential, TriggerExpr::Always(true));
    assert_eq!(rule.pre_effect.len(), 1);
    assert_eq!(rule.effect.len(), 1);
}

fn declarations(
    source: &[u8],
    mut compile: impl FnMut(&mut Compiler<'_>, &Field, &mut ScriptCatalog),
) -> (ScriptCatalog, Vec<super::super::ScriptDiagnostic>) {
    let tape = jomini::TextTape::from_slice(source).unwrap();
    let mut catalog = ScriptCatalog::default();
    let mut diagnostics = Vec::new();
    let macros = super::super::Macros::default();
    let mut compiler = Compiler {
        path: "test.txt".into(),
        diagnostics: &mut diagnostics,
        macros: &macros,
        calls: vec![],
        depth: 0,
        macro_budget: None,
    };
    for field in Field::read(tape.eu4_reader(), 0).unwrap() {
        compile(&mut compiler, &field, &mut catalog);
    }
    (catalog, diagnostics)
}

#[test]
fn scripted_actions_keep_boolean_ai_and_reject_malformed_replacements() {
    use augustus_core::script::{
        DiplomaticScoreArithmetic, DiplomaticScoreOp, DiplomaticScoreValue,
    };

    let mut alerts = super::super::DiplomaticAlerts::default();
    let (catalog, diagnostics) = declarations(
        br#"static_actions = { request_example = { alert_index = 7 alert_tooltip = EXAMPLE_ALERT } }
        offer_example = {
            alert_index = 9 alert_tooltip = OFFER_ALERT
            category = influence
            require_acceptance = yes
            is_visible = {}
            is_allowed = { FROM = { tag = BBB } }
            on_accept = { set_country_flag = pact_accepted }
            on_decline = { set_country_flag = pact_declined }
            ai_will_do = { always = no }
            ai_acceptance = { add_entry = {
                name = EXAMPLE_REASON
                export_to_variable = { variable_name = ai_value value = trust who = FROM with = THIS }
                subtract_variable = { which = ai_value value = 12.5 }
            } }
        }
        obsolete = { alert_index = 8 alert_tooltip = OLD_ALERT category = influence require_acceptance = no is_visible = {} is_allowed = {} on_accept = {} }
        obsolete = { category = influence require_acceptance = maybe is_visible = {} is_allowed = {} on_accept = {} }
        "#,
        |c, field, catalog| super::super::action_declarations::compile(c, field, catalog, &mut alerts),
    );
    assert_eq!(alerts.static_actions["request_example"].index, 7);
    assert_eq!(
        alerts.scripted_actions["offer_example"].tooltip,
        "OFFER_ALERT"
    );
    assert!(!alerts.scripted_actions.contains_key("obsolete"));
    let action = &catalog.scripted_diplomatic_actions["offer_example"];
    assert!(action.require_acceptance);
    assert_eq!(action.ai_will_do, TriggerExpr::Always(false));
    assert_eq!(action.on_decline.len(), 1);
    let entry = &action.ai_acceptance[0];
    assert_eq!(entry.name, "EXAMPLE_REASON");
    assert!(matches!(entry.score.operations.as_slice(),
        [
            DiplomaticScoreOp::Export { value: DiplomaticScoreValue::Query(query), who: Some(who), .. },
            DiplomaticScoreOp::Arithmetic { operation: DiplomaticScoreArithmetic::Subtract, operand: DiplomaticScoreValue::Literal(value), .. },
        ] if query == "trust" && who == "FROM" && *value == "12.5".parse::<augustus_core::Money>().unwrap()
    ));
    assert!(!catalog.scripted_diplomatic_actions.contains_key("obsolete"));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
}

#[test]
fn scripted_peace_costs_distinguish_zero_and_reject_invalid_numbers() {
    use augustus_core::{
        Money,
        script::{DiplomaticScoreOp, DiplomaticScoreValue},
    };

    let (catalog, diagnostics) = declarations(
        br#"example_treaty = {
            warscore_cost = { no_provinces = 14.25 all_provinces = 0.4 }
            warscore_cap = 0
            requires_is_allowed = yes
            effect = { set_country_flag = treaty_enacted }
            ai_weight = { export_to_variable = { variable_name = ai_value value = 37 } }
        }
        no_cap = { warscore_cap = -1 effect = {} }
        invalid = { warscore_cost = { no_provinces = coin } effect = {} }
        "#,
        super::super::peace_treaties::compile,
    );
    let treaty = &catalog.scripted_peace_treaties["example_treaty"];
    assert_eq!(treaty.warscore_cap, Some(Money::ZERO));
    assert_eq!(
        treaty.warscore_cost.no_provinces,
        "14.25".parse::<Money>().unwrap()
    );
    assert!(treaty.requires_is_allowed);
    assert!(
        matches!(treaty.ai_weight.as_ref().unwrap().operations.as_slice(),
            [DiplomaticScoreOp::Export { value: DiplomaticScoreValue::Literal(value), .. }] if *value == Money::from(37)
        )
    );
    assert_eq!(catalog.scripted_peace_treaties["no_cap"].warscore_cap, None);
    assert!(!catalog.scripted_peace_treaties.contains_key("invalid"));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
}
