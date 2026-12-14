// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, Field, Macros, ScriptDiagnostic, declarations};
use crate::{Defines, Error, content::ContentStack};
use augustus_core::{AbsolutismAction, AgeAbilityDef, AgeDef, AgeObjectiveDef, AgeRules};

pub(crate) fn compile(
    stack: &ContentStack,
    defines: &Defines,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<AgeRules, Error> {
    let duration = |section, key| -> Result<u16, Error> {
        defines
            .u32(section, key)?
            .unwrap_or_default()
            .try_into()
            .map_err(|_| {
                Error::invalid(
                    defines.source_path(section, key),
                    format!("{key} exceeds u16"),
                )
            })
    };
    let mut rules = AgeRules {
        usher_in_months: duration("NGame", "AGE_USHER_IN_TIME")?,
        golden_era_years: duration("NCountry", "GOLDEN_ERA_YEARS")?,
        ability_cost: defines
            .u32("NCountry", "SPLENDOR_ABILITY_COST")?
            .unwrap_or_default(),
        ..Default::default()
    };
    declarations(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |c, f| {
            let apply_points = |key, target: &mut i32| {
                if let Some(value) = f.get(key).and_then(|v| v.number(1)) {
                    *target = value;
                }
            };
            match f.key.as_str() {
                "base_values" => {
                    apply_points("max_absolutism", &mut rules.base_max_absolutism);
                    apply_points("monthly_splendor", &mut rules.base_monthly_splendor);
                }
                "num_objectives_fullfilled" => {
                    apply_points("monthly_splendor", &mut rules.objective_monthly_splendor);
                }
                "in_golden_era" => rules.golden_era_modifiers = c.modifiers(f),
                "absolutism" => rules.absolutism_modifiers = c.modifiers(f),
                _ => (),
            }
        },
    );
    declarations(stack, "common/ages", macros, diagnostics, |c, f| {
        let Some(age) = definition(c, f) else {
            c.invalid(f);
            return;
        };
        if let Some(old) = rules.definitions.iter_mut().find(|a| a.id == age.id) {
            *old = age;
        } else {
            rules.definitions.push(age);
        }
    });
    Ok(rules)
}

fn definition(c: &mut Compiler<'_>, f: &Field) -> Option<AgeDef> {
    let mut absolutism_actions = std::collections::BTreeMap::new();
    for action in f.get("absolutism").into_iter().flat_map(|b| &b.fields) {
        use AbsolutismAction::*;
        let kind = match action.key.as_str() {
            "harsh_treatment" => HarshTreatment,
            "stability" => Stability,
            "decrease_autonomy_command" => DecreaseAutonomy,
            "increase_autonomy_command" => IncreaseAutonomy,
            "execute_rebel_acceptance_command" => AcceptRebelDemands,
            "war_exhaustion" => ReduceWarExhaustion,
            "strengthen_government" => StrengthenGovernment,
            "debase_currency" => DebaseCurrency,
            "automatic_seat_in_parliament" => AutomaticSeatInParliament,
            "manual_seat_in_parliament" => ManualSeatInParliament,
            _ => {
                c.unknown(action);
                continue;
            }
        };
        if let Some(n) = action.number(1) {
            absolutism_actions.insert(kind, n);
        } else {
            c.invalid(action);
        }
    }
    let objectives = f
        .get("objectives")
        .into_iter()
        .flat_map(|b| &b.fields)
        .map(|o| AgeObjectiveDef {
            id: o.key.clone(),
            allow: c.condition(o, "allow"),
            condition: c.conditions(o, &["allow"], false),
        })
        .collect();
    let abilities = f
        .get("abilities")
        .into_iter()
        .flat_map(|b| &b.fields)
        .map(|a| AgeAbilityDef {
            id: a.key.clone(),
            allow: c.condition(a, "allow"),
            modifiers: a
                .get("modifier")
                .map(|m| c.modifiers(m))
                .unwrap_or_default(),
            effects: c.effect_block(a, "effect"),
            ai_will_do: c.weight(a.get("ai_will_do")),
        })
        .collect();
    Some(AgeDef {
        id: f.key.clone(),
        start_year: f.get("start")?.number(1)?,
        can_start: c.condition(f, "can_start"),
        religious_conflicts: f.yes("religious_conflicts"),
        papacy_factor_permille: f.get("papacy").and_then(|v| v.number(1000)).unwrap_or(1000),
        absolutism_actions,
        objectives,
        abilities,
    })
}
