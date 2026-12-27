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

#[test]
fn implicit_mini_opening_is_pure_but_explicit_free_preset_is_strict() {
    let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/mini_eu4");
    let mount =
        |preset: RulesPreset| assemble_rules(&game, &ModCatalog::default(), preset.selection());
    let rules = mount(RulesPreset::for_installation(&game)).unwrap();
    let opening = rules.opening(None, None, None).unwrap();
    assert_eq!(
        opening.state().rules_selection(),
        &RulesSelection::default()
    );
    let error = mount(RulesPreset::Base1375Free).err().unwrap().to_string();
    assert!(
        error.contains("dlc004") && error.contains("missing DLC descriptor"),
        "{error}"
    );
}

#[test]
fn free_1375_mounts_only_builtin_rules() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path();
    let names = [
        "Star and Crescent",
        "American Dream",
        "Purple Phoenix",
        "Art of War",
        "Women in History",
        "Common Sense",
        "Rights of Man",
    ];
    let paid = ["Dharma", "Wealth of Nations", "Emperor", "Domination"];
    for (id, name) in FREE_ARCHIVES.into_iter().zip(names).chain(
        ["dlc/a.zip", "dlc/b.zip", "dlc/c.zip", "dlc/d.zip"]
            .into_iter()
            .zip(paid),
    ) {
        let path = game.join(id);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path.with_extension("dlc"),
            format!(r#"name = "{name}" archive = "{id}""#),
        )
        .unwrap();
        fs::write(path, b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0").unwrap();
    }
    let mount =
        |preset: RulesPreset| assemble_rules(game, &ModCatalog::default(), preset.selection());
    let rules = mount(RulesPreset::for_installation(game)).unwrap();
    assert_eq!(rules.selection.dlcs, FREE_ARCHIVES);
    let enabled = crate::script::enabled_dlcs(&rules.stack, &mut vec![]);
    assert!(names.into_iter().all(|name| enabled.contains(name)));
    assert!(paid.into_iter().all(|name| !enabled.contains(name)));
    fs::remove_file(game.join(FREE_ARCHIVES[0])).unwrap();
    for preset in [
        RulesPreset::for_installation(game),
        RulesPreset::Base1375Free,
    ] {
        let error = mount(preset).err().unwrap().to_string();
        assert!(error.contains("dlc004"), "{error}");
    }
    let pure = mount(RulesPreset::PureFiles).unwrap();
    assert_eq!(pure.selection, RulesSelection::default());
    assert!(crate::script::enabled_dlcs(&pure.stack, &mut vec![]).is_empty());
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC"]
fn free_1375_real_opening() {
    let game = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &game,
        &ModCatalog::default(),
        RulesPreset::for_installation(&game).selection(),
    )
    .unwrap();
    assert_eq!(rules.selection.dlcs, FREE_ARCHIVES);
    let opening = rules.opening(None, None, None).unwrap();
    let enabled = &opening.state().script_catalog().enabled_dlcs;
    for name in [
        "Star and Crescent",
        "American Dream",
        "Purple Phoenix",
        "Art of War",
        "Women in History",
        "Common Sense",
        "Rights of Man",
    ] {
        assert!(enabled.contains(name), "{name}");
    }
    for name in ["Dharma", "Wealth of Nations", "Emperor", "Domination"] {
        assert!(!enabled.contains(name), "{name}");
    }
    assert!(opening.state().great_powers_enabled());
    assert!(!opening.state().revolution_enabled());
}

#[test]
#[ignore = "requires EU4_GAME_DIR with installed 1.37.5 expansions"]
fn m7_real_presets_and_paid_port_center_controls() {
    use augustus_core::CapitalAction::*;
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let packs = rule_packs(&root).unwrap();
    for (preset, addon) in [
        (RulesPreset::PureFiles, None),
        (RulesPreset::Base1375Free, None),
        (RulesPreset::Base1375Free, Some("Wealth of Nations")),
        (RulesPreset::Base1375Free, Some("Dharma")),
    ] {
        let mut selection = preset.selection();
        if let Some(name) = addon {
            selection.dlcs.push(
                packs
                    .iter()
                    .find(|p| p.installed && p.name.trim_start_matches("Expansion - ") == name)
                    .unwrap()
                    .id
                    .clone(),
            );
        }
        let rules = assemble_rules(&root, &ModCatalog::default(), selection.clone()).unwrap();
        let mut opening = rules.opening(Some("1444.11.11"), None, None).unwrap();
        let w = opening.state_mut();
        assert_eq!(w.rules_selection(), &selection);
        assert_eq!(
            w.great_powers_enabled(),
            matches!(preset, RulesPreset::Base1375Free)
        );
        assert!(w.capital_action_enabled(MoveCapital));
        assert_eq!(
            w.capital_action_enabled(MoveTradePort),
            addon == Some("Wealth of Nations")
        );
        assert_eq!(
            w.capital_action_enabled(UpgradeTradeCenter),
            addon == Some("Dharma")
        );
        assert!(w.trade_center_ids().any(|&id| w.trade_center_level(id) > 0));
        let old = w.country("FRA").unwrap().capital.unwrap();
        assert_eq!(w.main_trade_port("FRA"), Some(old));
        let next = w.owned_land_provinces("FRA").find(|&id| id != old).unwrap();
        w.set_capital("FRA", next).unwrap();
        assert_eq!(w.main_trade_port("FRA"), Some(next));
        eprintln!(
            "{preset:?} {addon:?} packs={} FRA {old}->{next}",
            selection.dlcs.len()
        );
    }
}
