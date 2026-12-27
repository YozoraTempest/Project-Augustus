// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
#[ignore = "requires EU4_GAME_DIR with installed expansions"]
fn real_m6f_rule_room() {
    let game =
        std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").expect("EU4_GAME_DIR"));
    let packs = rule_packs(&game).unwrap();
    let ids = [
        "Emperor",
        "Rights of Man",
        "Cradle of Civilization",
        "Domination",
    ]
    .map(|name| {
        packs
            .iter()
            .find(|p| p.installed && p.name.trim_start_matches("Expansion - ") == name)
            .unwrap_or_else(|| panic!("Missing {name}"))
            .id
            .clone()
    });
    let rules = assemble_rules(
        &game,
        &ModCatalog::default(),
        RulesSelection {
            dlcs: ids.into(),
            ..Default::default()
        },
    )
    .unwrap();
    let declarations = crate::script::revolution::compile(&rules.stack);
    assert!(declarations.france.disaster.is_some());
    assert!(declarations.events.contains_key("french_revolution.8"));
    assert!(declarations.target_province_weights.is_some());
    assert!(!declarations.guard.training.is_empty());
    assert_eq!(declarations.war.casus_belli.len(), 2);
    assert!(declarations.war.extinguish.is_some());
    let opening = rules.opening(Some("1444.11.11"), None, None).unwrap();
    let w = opening.state();
    assert!(w.great_powers_enabled() && w.revolution_enabled());
    assert_eq!(w.trade_company_rules().investments.len(), 15);
    assert_eq!(w.trading_policy_rules().policies.len(), 9);
    assert!(w.trading_policy_rules().propagation_unit_days > 0);
    let mut rules_world = w.clone();
    let guard = rules_world.guard_rules_mut();
    assert!(guard.emperor && guard.cradle && !guard.allowed.is_empty());
    assert!(w.num_of_great_powers().unwrap() > 0);
    assert!(
        w.disaster_rules()
            .definitions
            .iter()
            .any(|d| d.id == "french_revolution")
    );
}
