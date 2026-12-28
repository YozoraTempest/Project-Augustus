// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use std::{collections::BTreeMap, path::Path};

use augustus_core::Country;

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

#[derive(Debug, Clone)]
pub(super) struct CountryDefinitions {
    pub states: BTreeMap<String, Country>,
    pub colors: BTreeMap<String, [u8; 3]>,
    pub order: BTreeMap<String, usize>,
    pub army_names: BTreeMap<String, Vec<String>>,
    /// 按各国声明顺序排列的历史理念组，省略时为空列表。
    pub historical_idea_groups: BTreeMap<String, Vec<String>>,
}

pub(super) type HistoricalUnits = BTreeMap<String, Vec<String>>;

pub(super) fn load(
    content: &ContentRoot,
) -> Result<(CountryDefinitions, Result<HistoricalUnits, Error>), Error> {
    let mut units = Ok(HistoricalUnits::new());
    let mut countries = CountryDefinitions {
        states: BTreeMap::new(),
        colors: BTreeMap::new(),
        order: BTreeMap::new(),
        army_names: BTreeMap::new(),
        historical_idea_groups: BTreeMap::new(),
    };
    for path in content.text_files("common/country_tags")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let tag = key.read_string();
            script::equal(&file, operator, &tag)?;
            if tag.len() != 3
                || !tag
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            {
                return Err(Error::invalid(
                    &file.path,
                    format!("invalid country tag: {tag}"),
                ));
            }
            let relative = script::content_path(&value, &file)?;
            if !Path::new(&relative).starts_with("countries") {
                return Err(Error::invalid(
                    &file.path,
                    "expected a countries/ definition path",
                ));
            }
            let definition = content.read(Path::new("common").join(relative))?;
            let tape = script::parse(&definition)?;
            let color = read_color(&definition, &tape)?;
            let army_names = read_historical_list(&definition, &tape, "army_names")?;
            if !army_names.is_empty() {
                countries.army_names.insert(tag.clone(), army_names);
            }
            let groups = read_historical_list(&definition, &tape, "historical_idea_groups")?;
            // 兵种在组装军队时才生效。先保存首个错误，保持颜色与省份历史的校验顺序。
            if let Ok(table) = &mut units {
                match read_historical_list(&definition, &tape, "historical_units") {
                    Ok(list) => {
                        table.insert(tag.clone(), list);
                    }
                    Err(error) => units = Err(error),
                }
            }
            if countries.colors.insert(tag.clone(), color).is_some() {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate country tag: {tag}"),
                ));
            }
            countries.historical_idea_groups.insert(tag.clone(), groups);
            countries.order.insert(tag.clone(), countries.states.len());
            countries.states.insert(tag.clone(), Country::new(tag));
        }
    }
    if countries.states.is_empty() {
        return Err(Error::invalid(
            content.path().join("common/country_tags"),
            "no country definitions",
        ));
    }
    Ok((countries, units))
}

/// 每个国家定义里的历史兵种，按文件顺序。没有该字段时为空名单。
pub(super) fn all_historical_units(
    content: &ContentRoot,
) -> Result<BTreeMap<String, Vec<String>>, Error> {
    let mut units = BTreeMap::new();
    for path in content.text_files("common/country_tags")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let tag = key.read_string();
            script::equal(&file, operator, &tag)?;
            if units.contains_key(&tag) {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate country tag: {tag}"),
                ));
            }
            let relative = script::content_path(&value, &file)?;
            if !Path::new(&relative).starts_with("countries") {
                return Err(Error::invalid(
                    &file.path,
                    "expected a countries/ definition path",
                ));
            }
            let definition = content.read(Path::new("common").join(relative))?;
            units.insert(
                tag,
                read_historical_list(
                    &definition,
                    &script::parse(&definition)?,
                    "historical_units",
                )?,
            );
        }
    }
    Ok(units)
}

fn read_historical_list(
    file: &ContentFile,
    tape: &jomini::TextTape<'_>,
    field: &str,
) -> Result<Vec<String>, Error> {
    let mut list = None;
    for (key, operator, value) in tape.eu4_reader().fields() {
        if key.read_str() != field {
            continue;
        }
        script::equal(file, operator, field)?;
        if list.is_some() {
            return Err(Error::invalid(&file.path, format!("duplicate {field}")));
        }
        let array = value
            .read_array()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        list = Some(
            array
                .values()
                .map(|value| {
                    value
                        .read_string()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))
                })
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    Ok(list.unwrap_or_default())
}

fn read_color(file: &ContentFile, tape: &jomini::TextTape<'_>) -> Result<[u8; 3], Error> {
    let mut color = None;
    for (key, operator, value) in tape.eu4_reader().fields() {
        if key.read_str() != "color" {
            continue;
        }
        script::equal(file, operator, "color")?;
        if color.is_some() {
            return Err(Error::invalid(&file.path, "duplicate country color"));
        }
        let values = value
            .read_array()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        let channels: Vec<_> = values
            .values()
            .map(|channel| {
                channel
                    .read_scalar()
                    .ok()
                    .and_then(|scalar| scalar.to_u64().ok())
                    .and_then(|value| u8::try_from(value).ok())
                    .ok_or_else(|| {
                        Error::invalid(&file.path, "country color component must be in 0..255")
                    })
            })
            .collect::<Result<_, _>>()?;
        color =
            Some(channels.try_into().map_err(|_| {
                Error::invalid(&file.path, "country color requires three components")
            })?);
    }
    color.ok_or_else(|| Error::invalid(&file.path, "missing country color"))
}

#[cfg(test)]
#[path = "../../tests/unit/world/countries.rs"]
mod tests;
