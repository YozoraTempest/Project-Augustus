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

#[cfg(test)]
#[path = "../../tests/unit/script/personalities.rs"]
mod tests;
