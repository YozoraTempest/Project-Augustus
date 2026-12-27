// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use augustus_core::{Money, SubjectUpgradeRules};

use crate::{
    Error, ScriptDiagnostic,
    content::{ContentStack, ordered_files},
    encoding::Eu4Tape,
    script::{self, Compiler, Field, Macros},
};

/// Compiles declarations from the effective content stack in file precedence order.
pub(super) fn load(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<BTreeMap<String, SubjectUpgradeRules>, Error> {
    let mut upgrades = BTreeMap::new();
    for file in ordered_files(stack, "common/subject_type_upgrades", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        let fields = Field::read(tape.eu4_reader(), 0)
            .map_err(|message| Error::invalid(&file.path, message))?;
        let mut compiler = Compiler {
            path: file.virtual_path,
            diagnostics,
            macros,
            calls: Vec::new(),
            depth: 0,
            macro_budget: None,
        };
        for definition in fields {
            let invalid_block = |key: &str| {
                Error::invalid(&file.path, format!("{key} must be a subject upgrade block"))
            };
            if definition.non_object {
                return Err(invalid_block(&definition.key));
            }
            let mut rules = SubjectUpgradeRules::default();
            for field in &definition.fields {
                if field.key == "cost" {
                    let cost = field
                        .value
                        .as_deref()
                        .and_then(|raw| raw.parse::<Money>().ok())
                        .filter(|cost| *cost >= Money::ZERO)
                        .ok_or_else(|| {
                            Error::invalid(&file.path, "subject upgrade cost must be nonnegative")
                        })?;
                    rules.cost = cost;
                    continue;
                }
                match field.key.as_str() {
                    "can_upgrade_trigger"
                    | "effect"
                    | "removed_effect"
                    | "modifier_overlord"
                    | "modifier_subject"
                        if field.non_object =>
                    {
                        return Err(invalid_block(&field.key));
                    }
                    "can_upgrade_trigger" => {
                        rules.can_upgrade_trigger = Some(compiler.conditions(field, &[], false));
                    }
                    "effect" => rules.effect = compiler.effects(field, &[]),
                    "removed_effect" => rules.removed_effect = compiler.effects(field, &[]),
                    "modifier_overlord" | "modifier_subject" => {
                        let (values, unhandled, liberty_desire) =
                            if field.key == "modifier_overlord" {
                                (
                                    &mut rules.modifier_overlord,
                                    &mut rules.unhandled_modifier_overlord,
                                    &mut rules.liberty_desire_overlord,
                                )
                            } else {
                                (
                                    &mut rules.modifier_subject,
                                    &mut rules.unhandled_modifier_subject,
                                    &mut rules.liberty_desire_subject,
                                )
                            };
                        for modifier in &field.fields {
                            if modifier.key == "liberty_desire" {
                                *liberty_desire = super::economy::parse_money(
                                    modifier.value.as_deref().unwrap_or_default(),
                                    &file.path,
                                    &modifier.key,
                                )?;
                                continue;
                            }
                            if let Some((key, value)) =
                                modifier.value.as_deref().and_then(|value| {
                                    script::parse_modifier_value(&modifier.key, value)
                                })
                            {
                                values.insert(key, value);
                            } else {
                                if let Some(value) = &modifier.value {
                                    unhandled.insert(modifier.key.clone(), value.clone());
                                }
                                compiler.unknown(modifier);
                            }
                        }
                    }
                    _ => compiler.unknown(field),
                }
            }
            upgrades.insert(definition.key, rules);
        }
    }
    Ok(upgrades)
}
