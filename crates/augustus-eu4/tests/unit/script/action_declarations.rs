// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ScriptDiagnostic,
    content::ContentStack,
    script::{covert_actions::compile_covert_actions, trade_investments::trade_overlay},
    world::OpeningWorld,
};
use augustus_core::DiplomacyError;

#[test]
fn covert_replacements_have_one_execution_route_and_keep_unrelated_mod_actions() {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let (_dir, stack) = trade_overlay(
        &base,
        &[
            (
                "common/new_diplomatic_actions/01_original.txt",
                "fabricate_tributary_cb = { category = influence require_acceptance = no
                    is_visible = {} is_allowed = {} on_accept = {} }
                 send_royal_ambassador = { category = covert require_acceptance = no
                    is_visible = {} is_allowed = {} on_accept = { set_country_flag = departed } }",
            ),
            (
                "common/new_diplomatic_actions/02_replacements.txt",
                "fabricate_tributary_cb = { category = covert require_acceptance = no
                    is_visible = {} is_allowed = { has_spy_network_in = { who = FROM value = 7 } }
                    on_accept = { add_spy_network_in = { who = FROM value = -7 }
                        add_casus_belli = { type = river_dispute target = FROM months = 6 } } }
                 send_royal_ambassador = { category = influence require_acceptance = no
                    is_visible = {} is_allowed = {} on_accept = {} }
                 secret_visit = { category = covert require_acceptance = no
                    is_visible = {} is_allowed = {} on_accept = { set_country_flag = visited } }
                 steal_modern_ideas = { category = covert require_acceptance = no on_accept = {} }",
            ),
        ],
    );
    let id = "fabricate_tributary_cb";
    let covert = compile_covert_actions(&stack);
    assert!(
        covert
            .actions
            .iter()
            .any(|a| a.id == id && a.executable().is_some())
    );
    assert!(
        !covert
            .actions
            .iter()
            .any(|a| a.id == "send_royal_ambassador")
    );

    let (opening, _) = OpeningWorld::load_requested(&stack, Some("1453.5.29"), None, None).unwrap();
    assert!(opening.script_diagnostics().iter().any(|d| matches!(
        d, ScriptDiagnostic::InvalidValue { key, .. } if key == "steal_modern_ideas"
    )));
    assert!(!opening.script_diagnostics().iter().any(|d| matches!(
        d, ScriptDiagnostic::UnknownStatement { key, .. }
            if matches!(key.as_str(), "has_spy_network_in" | "add_spy_network_in")
    )));

    let date = opening.start_date();
    let world = opening.into_world();
    let mut catalog = world.script_catalog().clone();
    let actions = &mut catalog.scripted_diplomatic_actions;
    assert!(!actions.contains_key(id));
    assert!(!actions.contains_key("steal_modern_ideas"));
    assert_eq!(actions["send_royal_ambassador"].category, "influence");
    assert!(
        world
            .quote_scripted_action("FRA", "ENG", "secret_visit", date, None)
            .allowed
    );

    // Even a manually assembled catalog cannot turn a paid spy action into a free envoy.
    actions.insert(id.into(), actions["secret_visit"].clone());
    let mut world = world.with_script_catalog(catalog);
    assert!(
        !world
            .quote_scripted_action("FRA", "ENG", id, date, None)
            .visible
    );
    assert_eq!(
        world.resolve_scripted_action("FRA", "ENG", id, true, date, None, None),
        Err(DiplomacyError::ScriptRequirements)
    );
}
