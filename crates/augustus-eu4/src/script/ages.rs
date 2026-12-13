// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, Field, ScriptDiagnostic, parse_modifier_value};
use crate::content::{ContentFile, ContentStack};
use crate::encoding::Eu4Tape;
use augustus_core::{
    AbsolutismAction, AgeAbilityDef, AgeDef, AgeObjectiveDef, AgeRules, ModifierKey, ModifierValue,
    Money, script::TriggerExpr,
};
use std::collections::BTreeMap;

fn absolutism_action(key: &str) -> Option<AbsolutismAction> {
    use AbsolutismAction::*;
    Some(match key {
        "harsh_treatment" => HarshTreatment,
        "stability" => Stability,
        "decrease_autonomy_command" | "decrease_autonomy" => DecreaseAutonomy,
        "increase_autonomy_command" | "increase_autonomy" => IncreaseAutonomy,
        "execute_rebel_acceptance_command" | "accept_rebel_demands" => AcceptRebelDemands,
        "war_exhaustion" | "reduce_war_exhaustion" => ReduceWarExhaustion,
        "strengthen_government" => StrengthenGovernment,
        "debase_currency" => DebaseCurrency,
        // Parliamentary seats are not part of the age action table.
        _ => return None,
    })
}

fn compile_age(c: &mut Compiler<'_>, f: &Field) -> AgeDef {
    let mut actions = BTreeMap::new();
    if let Some(block) = f.get("absolutism") {
        for entry in &block.fields {
            if let Some(action) = absolutism_action(&entry.key)
                && let Some(points) = entry.number::<i32>(1)
            {
                actions.insert(action, points);
            }
        }
    }
    let mut objectives = vec![];
    if let Some(block) = f.get("objectives") {
        for entry in &block.fields {
            let allow = entry
                .get("allow")
                .map_or(TriggerExpr::Always(true), |b| c.conditions(b, &[], false));
            let condition = c.conditions(entry, &["allow"], false);
            objectives.push(AgeObjectiveDef {
                id: entry.key.clone(),
                allow,
                condition,
            });
        }
    }
    let mut abilities = vec![];
    if let Some(block) = f.get("abilities") {
        for entry in &block.fields {
            let allow = entry
                .get("allow")
                .map_or(TriggerExpr::Always(true), |b| c.conditions(b, &[], false));
            let mut modifiers = vec![];
            for m in entry.get("modifier").into_iter().flat_map(|b| &b.fields) {
                if let Some(raw) = m.value.as_deref()
                    && let Some((key, value)) = parse_modifier_value(&m.key, raw)
                {
                    modifiers.push((key, value));
                }
            }
            let effects = entry
                .get("effect")
                .map_or_else(Vec::new, |e| c.effects(e, &[]));
            let ai_will_do = c.weight(entry.get("ai_will_do"));
            abilities.push(AgeAbilityDef {
                id: entry.key.clone(),
                allow,
                modifiers,
                effects,
                ai_will_do,
            });
        }
    }
    AgeDef {
        id: f.key.clone(),
        start_year: f.get("start").and_then(|s| s.number::<u16>(1)).unwrap_or(0),
        can_start: f
            .get("can_start")
            .map_or(TriggerExpr::Always(true), |x| c.conditions(x, &[], false)),
        religious_conflicts: f.yes("religious_conflicts"),
        papacy_factor_permille: f
            .get("papacy")
            .and_then(|x| x.number::<i32>(1000))
            .unwrap_or(1000),
        absolutism_actions: actions,
        objectives,
        abilities,
    }
}

/// Reads `common/ages` in declaration order plus the age-related defines and
/// static modifier sections into one rules bundle.
pub(crate) fn load(
    stack: &ContentStack,
    defines: &crate::Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<AgeRules, crate::Error> {
    let macros = Default::default();
    let mut definitions = vec![];
    for path in stack.list_files("common/ages", "txt", false)? {
        let file = stack.read(&path)?;
        if file.virtual_path.ends_with("_documentation.txt") {
            continue;
        }
        let fields = read_fields(&file, diagnostics)?;
        let mut c = Compiler {
            path: file.virtual_path.clone(),
            diagnostics,
            macros: &macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        };
        for f in fields {
            definitions.push(compile_age(&mut c, &f));
        }
    }
    let mut rules = AgeRules {
        definitions,
        ..Default::default()
    };
    let months = defines.u32("NCountry", "AGE_USHER_IN_TIME")?.unwrap_or(120);
    rules.usher_in_months = u16::try_from(months).unwrap_or(120);
    let years = defines.u32("NCountry", "GOLDEN_ERA_YEARS")?.unwrap_or(50);
    rules.golden_era_years = u16::try_from(years).unwrap_or(50);
    rules.ability_cost = defines
        .u32("NCountry", "SPLENDOR_ABILITY_COST")?
        .unwrap_or(800);
    load_static_sections(&mut rules, stack)?;
    Ok(rules)
}

/// Parses one content file into top-level fields, reporting parse failures.
fn read_fields(
    file: &ContentFile,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<Vec<Field>, crate::Error> {
    let tape = super::parse(file)?;
    match Field::read(tape.eu4_reader(), 0) {
        Ok(fields) => Ok(fields),
        Err(message) => {
            diagnostics.push(ScriptDiagnostic::File {
                path: file.virtual_path.clone(),
                message,
            });
            Ok(vec![])
        }
    }
}

/// Rounds a static modifier value to a whole number.
fn scaled(n: Money) -> i32 {
    i32::try_from(n.round()).unwrap_or(0)
}

/// Reads the age-relevant `common/static_modifiers` sections.
fn load_static_sections(rules: &mut AgeRules, stack: &ContentStack) -> Result<(), crate::Error> {
    for path in stack.list_files("common/static_modifiers", "txt", false)? {
        let file = stack.read(&path)?;
        let tape = super::parse(&file)?;
        let reader = tape.eu4_reader();
        for (section, _, value) in reader.fields() {
            let section = section.read_str();
            if !matches!(
                section.as_ref(),
                "base_values" | "num_objectives_fullfilled" | "in_golden_era" | "absolutism"
            ) {
                continue;
            }
            let Ok(body) = value.read_object() else {
                continue;
            };
            for (key, _, value) in body.fields() {
                let key = key.read_str();
                let Some(n) = value
                    .read_scalar()
                    .ok()
                    .and_then(|s| s.to_f64().ok())
                    .and_then(|f| Money::try_from(f).ok())
                else {
                    continue;
                };
                match (section.as_ref(), key.as_ref()) {
                    ("base_values", "max_absolutism") => rules.base_max_absolutism = scaled(n),
                    ("base_values", "monthly_splendor") => rules.base_monthly_splendor = scaled(n),
                    ("num_objectives_fullfilled", "monthly_splendor") => {
                        rules.objective_monthly_splendor = scaled(n)
                    }
                    ("in_golden_era" | "absolutism", _) => {
                        if let Some(parsed) = static_modifier_entry(&key, n) {
                            let target = if section.as_ref() == "in_golden_era" {
                                &mut rules.golden_era_modifiers
                            } else {
                                &mut rules.absolutism_modifiers
                            };
                            target.push(parsed);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

/// Parses one static modifier entry with the shared key and value mapping.
fn static_modifier_entry(key: &str, n: Money) -> Option<(ModifierKey, ModifierValue)> {
    let raw = n.to_string();
    parse_modifier_value(key, &raw)
}
