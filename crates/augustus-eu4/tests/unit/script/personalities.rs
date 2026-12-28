// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn real_leader_personalities() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let Some(root) = std::env::var_os("EU4_GAME_DIR").or_else(|| std::env::var_os("EU4_DIR"))
    else {
        return;
    };
    for (preset, enabled) in [
        (RulesPreset::PureFiles, false),
        (RulesPreset::Base1375Free, true),
    ] {
        let mounted = assemble_rules(
            std::path::Path::new(&root),
            &ModCatalog::default(),
            preset.selection(),
        )
        .unwrap();
        assert_eq!(
            crate::script::enabled_dlcs(&mounted.stack, &mut Vec::new()).contains("Rights of Man"),
            enabled
        );
    }
    let stack = ContentStack::single_base(root);
    let mut diagnostics = Vec::new();
    let rules = compile(
        &stack,
        &Macros::default(),
        &Defines::load(&stack).unwrap(),
        &mut diagnostics,
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(rules.gain_permille, 200);
    assert_eq!(rules.entries.len(), 35);
    let mut counts = [0; 3];
    for t in rules.entries.values() {
        let r = &t.chance.allow;
        counts[if r.blocked {
            2
        } else {
            usize::from(r.admiral.unwrap())
        }] += 1;
        if r.blocked {
            for admiral in [true, false] {
                let ctx = augustus_core::leaders::LeaderContext {
                    admiral,
                    ..Default::default()
                };
                assert_eq!(t.chance.weight(|rule| ctx.matches(rule)), 0);
            }
        }
        assert!(!t.effects.is_empty());
    }
    assert_eq!(counts, [15, 16, 4]);
    assert_eq!(
        rules.entries["prize_hunter_personality"].effects["capture_ship_chance"],
        200
    );
}

#[test]
fn leader_personality_fraction_and_conditional_weights() {
    use augustus_core::leaders::LeaderContext;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("common/leader_personalities");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(
        path.join("traits.txt"),
        r#"
        scout = {
            allow = { is_admiral = no cavalry_fraction = 0.3 }
            chance = { factor = 2 modifier = { factor = 0.5 infantry_fraction = 0.7 } }
            movement_speed = 0.10
        }
    "#,
    )
    .unwrap();
    let (catalog, _) = crate::compile_script_catalog(&ContentStack::single_base(dir.path()));
    let rule = &catalog.leader_traits.entries["scout"].chance;
    for (cav, expected) in [(2, 0), (3, 1000), (4, 2000)] {
        let ctx = LeaderContext {
            units: [("cavalry", cav), ("infantry", 10 - cav)].into(),
            ..Default::default()
        };
        assert_eq!(rule.weight(|r| ctx.matches(r)), expected);
    }
}
