// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::script::trade_investments::trade_overlay;

#[test]
fn covert_actions_keep_standard_fields_and_diagnose_malformed_values() {
    let path = "common/new_diplomatic_actions/actions.txt";
    let (_dir, stack) = trade_overlay(
        &ContentStack::from_layers(vec![]),
        &[
            ("common/technologies/adm.txt", ""),
            ("common/technologies/dip.txt", ""),
            (
                path,
                "offer = { category = covert require_acceptance = yes
            is_alert = no alert_index = 17 alert_tooltip = RIVER_NOTICE
            on_decline = { flag = refused } ai_acceptance = { base = 2 } }
            notice = { category = covert require_acceptance = no on_decline = {} }",
            ),
        ],
    );
    let catalog = compile_covert_actions(&stack);
    assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
    let offer = &catalog.actions[0];
    assert_eq!(offer.require_acceptance, Some(true));
    assert_eq!(
        offer.blocks("on_decline").next().unwrap()[0]
            .value
            .as_deref(),
        Some("refused")
    );
    assert_eq!(offer.blocks("ai_acceptance").next().unwrap()[0].key, "base");
    assert!(
        offer
            .clauses
            .iter()
            .any(|c| c.key == "alert_tooltip" && c.value.as_deref() == Some("RIVER_NOTICE"))
    );

    let (_patch, patched) = trade_overlay(
        &stack,
        &[(
            path,
            "bad = { category = covert require_acceptance = no require_acceptance = maybe is_alert = maybe alert_index = many alert_tooltip = {}
            on_decline = no ai_acceptance > {} bogus = yes }",
        )],
    );
    let result = compile_covert_actions(&patched);
    assert_eq!(result.actions[0].require_acceptance, None);
    let invalid = result
        .diagnostics
        .iter()
        .map(|d| match d {
            ScriptDiagnostic::InvalidValue { key, .. } => key.as_str(),
            other => panic!("{other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        invalid,
        [
            "require_acceptance",
            "is_alert",
            "alert_index",
            "alert_tooltip",
            "on_decline",
            "ai_acceptance",
            "bogus"
        ]
    );
}

#[test]
fn covert_catalog_preserves_scopes_and_separates_technology_branches() {
    let ids = [
        "fabricate_ottoman_invasion_cb",
        "fabricate_tributary_cb",
        "steal_modern_ideas",
        "fabricate_spread_the_true_faith_cb",
        "send_royal_ambassador",
    ];
    let mut actions = String::from("public = { category = economy } ");
    for id in ids {
        actions.push_str(id);
        actions.push_str(
            " = { category = covert require_acceptance = no
            is_visible = { flag = winter } is_allowed = { FROM = { amount > 7 [[!ALT] season = rain ] } }
            on_accept = { if = { points = 4 } if = { points = 2 } }
            ai_will_do = { always = no } } ",
        );
    }
    let gates = [
        (0, "may_fabricate_claims"),
        (6, "may_steal_maps"),
        (9, "may_study_technology"),
        (12, "may_slander_merchants"),
        (15, "may_sabotage_recruitment"),
        (18, "may_sow_discontent"),
        (21, "may_sabotage_reputation"),
        (24, "may_corrupt_officials"),
        (27, "may_agitate_for_liberty"),
        (30, "may_infiltrate_administration"),
    ];
    let mut dip = String::from("ahead_of_time = { may_support_rebels = yes } ");
    for level in 0..=30 {
        dip.push_str(" technology = { port = yes may_build_flagships = yes ");
        if let Some((_, gate)) = gates.iter().find(|(n, _)| *n == level) {
            dip.push_str(&format!("{gate} = yes"));
        }
        dip.push_str(" }");
    }
    let (_dir, stack) = trade_overlay(
        &ContentStack::from_layers(vec![]),
        &[
            (
                "common/new_diplomatic_actions/00_diplomatic_actions.txt",
                &actions,
            ),
            (
                "common/technologies/adm.txt",
                "technology = { may_support_rebels = no } technology = {} technology = {} technology = { may_support_rebels = yes }",
            ),
            ("common/technologies/dip.txt", &dip),
        ],
    );
    let catalog = compile_covert_actions(&stack);
    assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
    assert!(catalog.actions.iter().map(|a| a.id.as_str()).eq(ids));
    for action in catalog.actions {
        assert_eq!(action.require_acceptance, Some(false));
        assert!(
            action.executable().is_none(),
            "unresolved parameters cannot be executed"
        );
        assert_eq!(action.blocks("is_visible").next().unwrap()[0].key, "flag");
        let from = &action.blocks("is_allowed").next().unwrap()[0];
        assert_eq!(from.key, "FROM");
        assert_eq!(from.children[0].operator, Operator::GreaterThan);
        assert_eq!(
            from.children[1].guard,
            Some(ParameterGuard::Absent("ALT".into()))
        );
        let effects = action.blocks("on_accept").next().unwrap();
        assert!(
            effects
                .iter()
                .map(|c| c.children[0].value.as_deref())
                .eq([Some("4"), Some("2")])
        );
        assert_eq!(
            action.blocks("ai_will_do").next().unwrap()[0]
                .value
                .as_deref(),
            Some("no")
        );
    }
    let caps = catalog.capabilities;
    assert_eq!(caps.unlocks.len(), 11);
    assert!(!caps.unlocked("may_support_rebels", 2, 30));
    assert!(caps.unlocked("may_support_rebels", 3, 0));
    for (level, gate) in gates {
        assert!(caps.unlocked(gate, 0, level));
        if level > 0 {
            assert!(!caps.unlocked(gate, 30, level - 1));
        }
    }
    let executable = actions.replace("amount > 7 [[!ALT] season = rain ]", "is_subject = no");
    let (_overlay, active) = trade_overlay(
        &stack,
        &[
            (
                "common/new_diplomatic_actions/00_diplomatic_actions.txt",
                &executable,
            ),
            (
                "common/static_modifiers/active.txt",
                "recruitment_sabotaged = { manpower_recovery_speed = -0.17 }",
            ),
            (
                "common/ideas/agents.txt",
                "agents = { category = DIP
                    contacts = { spy_action_cost_modifier = -0.08 }
                    bonus = { can_claim_states = yes spy_action_cost_modifier = -0.15
                              rebel_support_efficiency = 0.45 }
                }",
            ),
        ],
    );
    let loaded = compile_covert_actions(&active);
    assert_eq!(
        loaded.ideas["agents"],
        BTreeMap::from([(
            "bonus".into(),
            augustus_core::espionage::CovertPrivileges {
                claim_states: true,
                ..Default::default()
            },
        )])
    );
    assert_eq!(
        loaded.modifiers["recruitment_sabotaged"].values
            [&augustus_core::ModifierKey::ManpowerRecoverySpeed],
        augustus_core::ModifierValue::Permille(-170)
    );
    assert_eq!(loaded.actions.len(), 5);
    for action in &loaded.actions {
        let runtime = action.executable().unwrap();
        assert_eq!(runtime.accept.len(), 2);
        assert_eq!(runtime.allowed[0].children[0].key, "is_subject");
    }
    let (_patch, patched) = trade_overlay(
        &stack,
        &[(
            "common/new_diplomatic_actions/patch.txt",
            "steal_modern_ideas = { category = economy } send_royal_ambassador = { category = covert is_allowed = bad }",
        )],
    );
    let result = compile_covert_actions(&patched);
    assert_eq!(result.actions.len(), 4);
    assert!(
        matches!(&result.diagnostics[..], [ScriptDiagnostic::InvalidValue { key, .. }] if key == "is_allowed")
    );
}
