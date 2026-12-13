// SPDX-License-Identifier: GPL-3.0-only

//! 开局奇观的国家驻军规模。
//!
//! 只读取 `date` 不晚于 1444.11.11 的项目，取其 `starting_tier` 对应档的
//! `country_modifiers.garrison_size`。产出「奇观所在省份 → 千分比」。
//! 同一省份有多处时相加。1444 只有马里恩堡一处，加法沿用引擎写入时的相加，没有第二处实测。
//!
//! 理念、政体改革、特权、事件和省份 `local_garrison_size` 不读。
//! 这些来源当前没有加载器，1444 开局也不生效。

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::{BTreeMap, BTreeSet};

use augustus_core::Money;
use jomini::{common::Date, text::ValueReader};

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

#[derive(Debug, Default)]
pub(super) struct Projects {
    pub garrisons: BTreeMap<u32, i32>,
    pub sites: BTreeMap<u32, Vec<(String, u32)>>,
}

pub(super) fn load(content: &ContentRoot, opening: Date) -> Result<Projects, Error> {
    let files = match content.text_files("common/great_projects") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Projects::default());
        }
        Err(error) => return Err(error),
    };
    let mut seen = BTreeSet::new();
    let mut projects = Projects::default();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let id = key.read_str().into_owned();
            script::equal(&file, operator, &id)?;
            if !seen.insert(id.clone()) {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate great project: {id}"),
                ));
            }
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            let mut start = None;
            let mut built = None;
            let mut starting_tier = None;
            let mut tiers: BTreeMap<u32, Option<i32>> = BTreeMap::new();
            for (key, operator, value) in object.fields() {
                let name = key.read_str();
                if let Some(tier) = name
                    .strip_prefix("tier_")
                    .and_then(|tier| tier.parse().ok())
                {
                    script::equal(&file, operator, &name)?;
                    tiers.insert(tier, tier_garrison(&value, &file)?);
                    continue;
                }
                match name.as_ref() {
                    "start" => {
                        script::equal(&file, operator, &name)?;
                        start = Some(whole_u32(&value, &file, "start")?);
                    }
                    "date" => {
                        script::equal(&file, operator, &name)?;
                        let text = value
                            .read_string()
                            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                        built = Some(Date::parse(text.as_bytes()).map_err(|_| {
                            Error::invalid(&file.path, format!("{id} has an invalid date"))
                        })?);
                    }
                    "starting_tier" => {
                        script::equal(&file, operator, &name)?;
                        starting_tier = Some(whole_u32(&value, &file, "starting_tier")?);
                    }
                    _ => (),
                }
            }
            let start = start
                .ok_or_else(|| Error::invalid(&file.path, format!("{id} has no start province")))?;
            let built =
                built.ok_or_else(|| Error::invalid(&file.path, format!("{id} has no date")))?;
            let starting_tier = starting_tier
                .ok_or_else(|| Error::invalid(&file.path, format!("{id} has no starting tier")))?;
            projects
                .sites
                .entry(start)
                .or_default()
                .push((id.clone(), if built > opening { 0 } else { starting_tier }));
            // 晚于开局才建成的项目不参与 1444 驻军。
            if built > opening {
                continue;
            }
            let garrison = tiers.get(&starting_tier).ok_or_else(|| {
                Error::invalid(&file.path, format!("{id} is missing tier_{starting_tier}"))
            })?;
            let Some(permille) = *garrison else {
                continue;
            };
            if permille == 0 {
                continue;
            }
            projects
                .garrisons
                .entry(start)
                .and_modify(|total: &mut i32| *total = total.saturating_add(permille))
                .or_insert(permille);
        }
    }
    Ok(projects)
}

/// 只取该档 `country_modifiers.garrison_size`。没有这项时返回 None。
fn tier_garrison(
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
) -> Result<Option<i32>, Error> {
    let mut garrison = None;
    for (key, operator, value) in value
        .read_object()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
        .fields()
    {
        if key.read_str() != "country_modifiers" {
            continue;
        }
        script::equal(file, operator, "country_modifiers")?;
        for (key, operator, value) in value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?
            .fields()
        {
            if key.read_str() != "garrison_size" {
                continue;
            }
            script::equal(file, operator, "garrison_size")?;
            garrison = Some(permille(&value, file)?);
        }
    }
    Ok(garrison)
}

fn permille(
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
) -> Result<i32, Error> {
    let amount: Money = value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
        .parse()
        .map_err(|error| Error::invalid(&file.path, format!("invalid garrison_size: {error}")))?;
    // 引擎把 1.0 存成 1000。0.15 是 150。小数向零截断。
    let scaled = (amount * Money::from(1_000)).trunc();
    i32::try_from(scaled)
        .map_err(|_| Error::invalid(&file.path, "garrison_size is outside the supported range"))
}

fn whole_u32(
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
    label: &str,
) -> Result<u32, Error> {
    value
        .read_scalar()
        .ok()
        .and_then(|value| value.to_u64().ok())
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0 || label == "starting_tier")
        .ok_or_else(|| Error::invalid(&file.path, format!("{label} must be an integer")))
}
