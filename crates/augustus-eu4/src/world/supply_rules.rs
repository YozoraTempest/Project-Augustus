// SPDX-License-Identifier: GPL-3.0-only

use std::io::ErrorKind;

use augustus_core::{LandSupplyRules, Money};
use jomini::text::ValueReader;

use crate::{
    Error,
    content::{ContentFile, ContentStack, ordered_files},
    encoding::{Eu4Tape, Utf8OrWindows1252},
    script,
};

use super::super::economy::parse_money;

pub(super) fn load(
    stack: &ContentStack,
    defines: &crate::Defines,
) -> Result<LandSupplyRules, Error> {
    let mut rules = LandSupplyRules {
        scorch_cost: defines.u32("NCountry", "PS_SCORCH_EARTH")?,
        scorch_months: defines.u32("NMilitary", "SCORCHED_DURATION")?,
        scorch_impact: defines.money("NMilitary", "SCORCHED_DEVASTATION_IMPACT")?,
        depot_cost: defines.u32("NMilitary", "SUPPLY_DEPOT_MIL_COST")?,
        depot_months: defines.u32("NMilitary", "SUPPLY_DEPOT_DURATION_MONTHS")?,
        ..Default::default()
    };
    for file in ordered_files(stack, "common/professionalism", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, op, value) in tape.eu4_reader().fields() {
            if key.read_str() != "supply_depot_modifier" {
                continue;
            }
            script::equal(&file, op, "supply_depot_modifier")?;
            let object = value
                .read_object()
                .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
            let enabled = object.fields().any(|(k, _, v)| {
                k.read_str() == "may_build_supply_depot" && v.read_str().is_ok_and(|v| v == "yes")
            });
            rules.depot_professionalism = if enabled {
                modifier(&file, &value, "army_professionalism")?
            } else {
                None
            };
        }
    }
    for file in ordered_files(stack, "common/static_modifiers", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let name = key.read_str();
            let target = match name.as_ref() {
                "scorched_earth" | "supply_depot_area" => {
                    script::equal(&file, operator, &name)?;
                    let rate = |key| {
                        modifier(&file, &value, key)?
                            .map(|n| {
                                n.checked_mul(Money::from(1000))
                                    .and_then(|v| i64::try_from(v.round()).ok())
                                    .ok_or_else(|| {
                                        Error::invalid(&file.path, format!("{key} out of range"))
                                    })
                            })
                            .transpose()
                    };
                    if name == "scorched_earth" {
                        rules.scorch_speed = rate("local_hostile_movement_speed")?;
                        rules.scorch_monthly =
                            modifier(&file, &value, "local_monthly_devastation")?;
                    } else {
                        rules.depot_supply = rate("supply_limit_modifier")?;
                    }
                    continue;
                }
                "land_province" => {
                    script::equal(&file, operator, &name)?;
                    if let Some(cap) = modifier(&file, &value, "max_attrition")? {
                        rules.max_attrition = cap;
                    }
                    continue;
                }
                "coastal" => &mut rules.coastal_permille,
                "non_coastal" => &mut rules.non_coastal_permille,
                "development" => &mut rules.development_permille,
                _ => continue,
            };
            script::equal(&file, operator, &name)?;
            if let Some(amount) = modifier(&file, &value, "supply_limit_modifier")? {
                *target = amount
                    .checked_mul(Money::from(1000))
                    .and_then(|value| i64::try_from(value.round()).ok())
                    .ok_or_else(|| {
                        Error::invalid(&file.path, "supply_limit_modifier out of range")
                    })?;
            }
        }
    }

    let file = match stack.read("common/technologies/mil.txt") {
        Ok(file) => file,
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(rules);
        }
        Err(error) => return Err(error),
    };
    let tape = script::parse(&file)?;
    for (level, (_, operator, value)) in tape
        .eu4_reader()
        .fields()
        .filter(|(key, _, _)| key.read_str() == "technology")
        .enumerate()
    {
        script::equal(&file, operator, "technology")?;
        if let Some(amount) = modifier(&file, &value, "supply_limit")? {
            rules.military_technology.insert(level as u32, amount);
        }
    }
    Ok(rules)
}

/// 提取一个脚本对象内指定的数值字段；省份与军科采用各自的字段名。
fn modifier(
    file: &ContentFile,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    field: &str,
) -> Result<Option<Money>, Error> {
    let object = value
        .read_object()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    let mut amount = None;
    for (key, operator, value) in object.fields() {
        if key.read_str() == field {
            script::equal(file, operator, field)?;
            let text = value
                .read_str()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            amount = Some(parse_money(&text, &file.path, field)?);
        }
    }
    Ok(amount)
}
