// SPDX-License-Identifier: GPL-3.0-only
use super::{
    ScriptDiagnostic,
    compiler::{Compiler, Field, Macros},
    declarations, scaled_define_or,
};
use crate::{Defines, content::ContentStack};
use augustus_core::leaders::{LeaderCondition, LeaderTrait, LeaderTraits, PersonalityWeight};

/// Both court and unit personalities use a base factor and ordered conditional products.
pub(super) fn weight<T: Default>(
    c: &mut Compiler<'_>,
    f: &Field,
    condition: impl Fn(&mut Compiler<'_>, &Field) -> T,
) -> PersonalityWeight<T> {
    let allow = f.get("allow").map(|a| condition(c, a)).unwrap_or_default();
    let chance = f.get("chance");
    let factor = |field: &Field| field.get("factor").unwrap_or(field).number(1000);
    let base = chance.and_then(factor).unwrap_or(1000);
    let modifiers = chance
        .into_iter()
        .flat_map(|ch| ch.named("modifier"))
        .map(|m| (condition(c, m), factor(m).unwrap_or(0)))
        .collect();
    PersonalityWeight {
        allow,
        base,
        modifiers,
    }
}

fn condition(c: &mut Compiler<'_>, f: &Field) -> LeaderCondition {
    let mut rule = LeaderCondition::default();
    for item in &f.fields {
        match item.key.as_str() {
            "factor" => {}
            "always" => rule.blocked |= item.value.as_deref() != Some("yes"),
            "is_admiral" => rule.admiral = Some(item.value.as_deref() == Some("yes")),
            key if key.ends_with("_fraction") => {
                if let Some(n) = item.number(1000) {
                    rule.fractions
                        .insert(key.trim_end_matches("_fraction").into(), n);
                } else {
                    c.invalid(item);
                    rule.blocked = true;
                }
            }
            _ => {
                c.unknown(item);
                rule.blocked = true;
            }
        }
    }
    rule
}

pub(super) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    defines: &Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> LeaderTraits {
    let mut rules = LeaderTraits {
        gain_permille: scaled_define_or(
            defines,
            "NMilitary",
            "LEADER_GAIN_PERSONALITY_BASE_CHANCE",
            10,
            200,
        )
        .unwrap_or(200),
        ..Default::default()
    };
    declarations(
        stack,
        "common/leader_personalities",
        macros,
        diagnostics,
        |c, f| {
            let chance = weight(c, f, condition);
            let effects = f
                .fields
                .iter()
                .filter(|m| !matches!(m.key.as_str(), "allow" | "chance"))
                .filter_map(|m| {
                    if let Some(n) = m.number(1000) {
                        Some((m.key.clone(), n))
                    } else {
                        c.invalid(m);
                        None
                    }
                })
                .collect();
            rules
                .entries
                .insert(f.key.clone(), LeaderTrait { chance, effects });
        },
    );
    rules
}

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
            super::enabled_dlcs(&mounted.stack, &mut Vec::new()).contains("Rights of Man"),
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
