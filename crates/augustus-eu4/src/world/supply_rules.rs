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

pub(super) fn load(stack: &ContentStack) -> Result<LandSupplyRules, Error> {
    let mut rules = LandSupplyRules::default();
    for file in ordered_files(stack, "common/static_modifiers", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let name = key.read_str();
            let target = match name.as_ref() {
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
