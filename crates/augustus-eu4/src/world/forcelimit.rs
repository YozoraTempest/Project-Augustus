// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::BTreeMap;

use augustus_core::Money;
use jomini::text::ValueReader;

use crate::{Error, content::ContentFile, content::ContentRoot, script};

pub(super) struct ForceLimitSources {
    pub base: Money,
    pub naval_base: Money,
    pub naval_per_development: Money,
    pub per_development: Money,
    pub goods: BTreeMap<String, Money>,
}

pub(super) fn load(content: &ContentRoot) -> Result<ForceLimitSources, Error> {
    let (base, per_development, naval_base, naval_per_development) = static_limits(content)?;
    Ok(ForceLimitSources {
        base,
        naval_base,
        naval_per_development,
        per_development,
        goods: trade_goods(content)?,
    })
}

fn static_limits(content: &ContentRoot) -> Result<(Money, Money, Money, Money), Error> {
    let mut base = None;
    let mut naval_base = Money::ZERO;
    let mut naval_per_development = Money::ZERO;
    let mut per_development = None;
    let directory = content.path().join("common/static_modifiers");
    for path in content.text_files("common/static_modifiers")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let name = key.read_str().into_owned();
            // 原版基础陆军上限写在 static modifier all_nations。
            if name != "all_nations" && name != "development" {
                continue;
            }
            script::equal(&file, operator, &name)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            for (key, operator, value) in object.fields() {
                if key.read_str() == "naval_forcelimit" {
                    let amount = decimal(&value, &file)?;
                    if name == "all_nations" {
                        naval_base = amount
                    } else {
                        naval_per_development = amount
                    }
                }
                if key.read_str() != "land_forcelimit" {
                    continue;
                }
                script::equal(&file, operator, "land_forcelimit")?;
                let amount = decimal(&value, &file)?;
                match name.as_str() {
                    "all_nations" => base = Some(amount),
                    "development" => per_development = Some(amount),
                    _ => (),
                }
            }
        }
    }
    Ok((
        base.ok_or_else(|| {
            Error::invalid(directory.clone(), "missing all_nations.land_forcelimit")
        })?,
        per_development
            .ok_or_else(|| Error::invalid(directory, "missing development.land_forcelimit"))?,
        naval_base,
        naval_per_development,
    ))
}

fn trade_goods(content: &ContentRoot) -> Result<BTreeMap<String, Money>, Error> {
    let mut goods = BTreeMap::new();
    for path in content.text_files("common/tradegoods")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let id = key.read_str().into_owned();
            script::equal(&file, operator, &id)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            let mut contribution = Money::ZERO;
            for (key, operator, value) in object.fields() {
                if key.read_str() != "province" {
                    continue;
                }
                script::equal(&file, operator, "province")?;
                for (key, operator, value) in value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?
                    .fields()
                {
                    if key.read_str() != "land_forcelimit" {
                        continue;
                    }
                    script::equal(&file, operator, "land_forcelimit")?;
                    contribution = decimal(&value, &file)?;
                }
            }
            if goods.insert(id.clone(), contribution).is_some() {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate trade good: {id}"),
                ));
            }
        }
    }
    Ok(goods)
}

fn decimal(
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
) -> Result<Money, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
        .parse()
        .map_err(|error| Error::invalid(&file.path, format!("invalid land forcelimit: {error}")))
}
