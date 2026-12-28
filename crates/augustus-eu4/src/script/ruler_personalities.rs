// SPDX-License-Identifier: GPL-3.0-only
use super::{
    ScriptDiagnostic,
    compiler::{Compiler, Field, Macros},
    declarations,
    event_modifiers::parse_personality_modifier,
    scaled_define_or,
};
use crate::{Defines, content::ContentStack};
use augustus_core::court::{Chance, Personalities, Personality, Role};

fn chance(c: &mut Compiler<'_>, f: &Field) -> Chance {
    let field = f.get("chance");
    let base = field
        .and_then(|b| b.get("factor").unwrap_or(b).number(1000))
        .unwrap_or(1000);
    let factors = field
        .into_iter()
        .flat_map(|b| b.named("modifier"))
        .map(|m| {
            (
                c.conditions(m, &["factor"], false),
                m.get("factor")
                    .and_then(|n| n.number(1000))
                    .unwrap_or_default(),
            )
        })
        .collect();
    Chance {
        allow: c.condition(f, "allow"),
        base,
        factors,
    }
}

pub(super) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    defines: &Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Personalities {
    let number =
        |key, default| scaled_define_or(defines, "NCountry", key, 1, default).unwrap_or(default);
    let mut rules = Personalities {
        extra: number("MAX_EXTRA_PERSONALITIES", 2),
        first: number("FIRST_EXTRA_PERSONALITY", 10),
        interval: number("YEARS_PER_EXTRA_PERSONALITY", 15),
        ..Default::default()
    };
    declarations(
        stack,
        "common/ruler_personalities",
        macros,
        diagnostics,
        |c, f| {
            let mut d = Personality {
                common: chance(c, f),
                roles: Default::default(),
                modifiers: Default::default(),
                ai: Default::default(),
                war_priority: f.get("war_priority").map(|field| c.weight(Some(field))),
                metadata: Default::default(),
                national: Default::default(),
            };
            for (key, role) in [
                ("ruler_allow", Role::Ruler),
                ("heir_allow", Role::Heir),
                ("consort_allow", Role::Consort),
            ] {
                if let Some(job) = f.get(key) {
                    d.roles.insert(role, chance(c, job));
                }
            }
            for item in &f.fields {
                let Some(value) = &item.value else { continue };
                let key = item.key.as_str();
                let target = if matches!(
                    key,
                    "nation_designer_cost" | "static" | "custom_ai_explanation" | "immortal"
                ) {
                    &mut d.metadata
                } else if key.ends_with("_multiplier")
                    || key.starts_with("wants_")
                    || key.ends_with("_acceptance")
                    || matches!(
                        key,
                        "fair_fights"
                            | "gift_chance"
                            | "other_ai_peace_term_bonus"
                            | "peace_desire"
                            | "random_insults"
                            | "razing"
                            | "send_warning_desire"
                            | "underestimate_ae"
                            | "war_priority"
                            | "lower_autonomy"
                            | "knowledge_sharing"
                    )
                {
                    &mut d.ai
                } else {
                    if let Some((k, v)) = parse_personality_modifier(key, value) {
                        d.modifiers.insert(k, v);
                    }
                    &mut d.national
                };
                target.insert(key.into(), value.clone());
            }
            rules.entries.insert(f.key.clone(), d);
        },
    );
    rules
}

#[cfg(test)]
#[path = "../../tests/unit/script/ruler_personalities.rs"]
mod tests;
