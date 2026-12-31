// SPDX-License-Identifier: GPL-3.0-only
use super::*;

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_military_policy_consumers() {
    let root = std::env::var_os("EU4_GAME_DIR").expect("set EU4_GAME_DIR");
    let stack = ContentStack::single_base(root);
    let (mut catalog, _) = crate::compile_script_catalog(&stack);
    let ideas = policy_idea_rules_from_stack(&stack);
    let mut rules = std::mem::take(&mut catalog.policy_rules);
    let mut report = std::mem::take(&mut catalog.policy_report);
    super::super::policies::link(&mut rules, &mut report, Some(&catalog), Some(&ideas));
    for def in rules.definitions.values() {
        for gap in &def.support.gaps {
            eprintln!(
                "policy-gap,{},{},{}",
                def.id,
                gap.code_str(),
                gap.key.as_deref().unwrap_or("")
            );
        }
        for effect in &def.modifiers {
            eprintln!(
                "policy-effect,{},{},{:?},{:?},{:?},{}",
                def.id,
                effect.key,
                effect.target,
                effect.value,
                effect.state,
                def.is_executable()
            );
        }
    }
    let def = rules.definition("the_best_defense_policy").unwrap();
    assert!(!def.is_executable());
    assert!(def.support.has_gap(
        augustus_core::PolicySupportGapCode::MissingReference,
        Some("horde_gov_ideas")
    ));
    assert_eq!(def.modifiers.len(), 2);
    for target in [
        ModifierKey::FireDamageReceived,
        ModifierKey::ShockDamageReceived,
    ] {
        assert!(def.modifiers.iter().any(|m| m.target == Some(target)
            && m.value == Some(ModifierValue::Permille(-50))
            && m.is_consumed()));
    }
}
