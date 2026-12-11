// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, path::PathBuf};

use augustus_core::{BuildingDefinition, ConstructionRules, Money};
use jomini::{Windows1252Encoding, text::ValueReader};

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

struct PendingBuilding {
    cost: Option<Money>,
    months: Option<u32>,
    tax_modifier: Money,
    local_production_efficiency: Money,
    land_forcelimit: Money,
    local_regiment_cost: Money,
    regiment_recruit_speed: Money,
    fort_level: u32,
    replaces: Option<String>,
    manufactory: bool,
    slots: Money,
    path: PathBuf,
}

pub(super) fn load(
    content: &ContentRoot,
    rules: &mut ConstructionRules,
) -> Result<BTreeMap<String, BuildingDefinition>, Error> {
    let files = match content.text_files("common/buildings") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BTreeMap::new());
        }
        Err(error) => return Err(error),
    };
    let mut buildings = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.windows1252_reader().fields() {
            let id = key.read_str().into_owned();
            script::equal(&file, operator, &id)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            let mut cost = None;
            let mut months = None;
            let mut tax_modifier = Money::ZERO;
            let mut local_production_efficiency = Money::ZERO;
            let mut land_forcelimit = Money::ZERO;
            let mut local_regiment_cost = Money::ZERO;
            let mut regiment_recruit_speed = Money::ZERO;
            let mut fort_level = 0;
            let mut effects = BTreeMap::new();
            let mut replaces = None;
            let mut manufactory = false;
            let mut slots = Money::ZERO;
            for (key, operator, value) in object.fields() {
                let name = key.read_str();
                match name.as_ref() {
                    "cost" => {
                        script::equal(&file, operator, &name)?;
                        cost = Some(decimal(&value, &file)?);
                    }
                    "time" => {
                        script::equal(&file, operator, &name)?;
                        months = Some(
                            value
                                .read_scalar()
                                .ok()
                                .and_then(|value| value.to_u64().ok())
                                .and_then(|months| u32::try_from(months).ok())
                                .filter(|months| *months > 0)
                                .ok_or_else(|| {
                                    Error::invalid(
                                        &file.path,
                                        "building time must be a positive number of months",
                                    )
                                })?,
                        );
                    }
                    "make_obsolete" => {
                        script::equal(&file, operator, &name)?;
                        replaces = Some(
                            value
                                .read_string()
                                .map_err(|error| Error::invalid(&file.path, error.to_string()))?,
                        );
                    }
                    "manufactory" => {
                        script::equal(&file, operator, &name)?;
                        manufactory = true;
                    }
                    "modifier" => {
                        script::equal(&file, operator, &name)?;
                        for (key, operator, value) in value
                            .read_object()
                            .map_err(|error| Error::invalid(&file.path, error.to_string()))?
                            .fields()
                        {
                            let key = key.read_str();
                            if let Ok(decimal) = decimal(&value, &file) {
                                effects.insert(key.to_string(), decimal);
                            }
                            match key.as_ref() {
                                "local_production_efficiency" => {
                                    script::equal(&file, operator, "local_production_efficiency")?;
                                    local_production_efficiency = decimal(&value, &file)?;
                                }
                                "local_tax_modifier" => {
                                    script::equal(&file, operator, "local_tax_modifier")?;
                                    tax_modifier = decimal(&value, &file)?;
                                }
                                "land_forcelimit" => {
                                    script::equal(&file, operator, "land_forcelimit")?;
                                    land_forcelimit = decimal(&value, &file)?;
                                }
                                "local_regiment_cost" => {
                                    script::equal(&file, operator, "local_regiment_cost")?;
                                    local_regiment_cost = decimal(&value, &file)?;
                                }
                                "regiment_recruit_speed" => {
                                    script::equal(&file, operator, "regiment_recruit_speed")?;
                                    regiment_recruit_speed = decimal(&value, &file)?;
                                }
                                "fort_level" => {
                                    script::equal(&file, operator, "fort_level")?;
                                    fort_level = whole_u32(&value, &file, "fort_level")?;
                                }
                                "allowed_num_of_buildings" => {
                                    script::equal(&file, operator, "allowed_num_of_buildings")?;
                                    slots = decimal(&value, &file)?;
                                }
                                _ => (),
                            }
                        }
                    }
                    _ => (),
                }
            }
            rules.building_effects.insert(id.clone(), effects);
            let definition = PendingBuilding {
                cost,
                months,
                tax_modifier,
                local_production_efficiency,
                land_forcelimit,
                local_regiment_cost,
                regiment_recruit_speed,
                fort_level,
                replaces,
                manufactory,
                slots,
                path: file.path.clone(),
            };
            if buildings.insert(id.clone(), definition).is_some() {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate building: {id}"),
                ));
            }
        }
    }
    // 各类工场共用 manufactory 定义的费用和工期，先读完全部文件再解析继承。
    let prototype_cost = buildings
        .get("manufactory")
        .and_then(|building| building.cost);
    let prototype_months = buildings
        .get("manufactory")
        .and_then(|building| building.months);
    buildings
        .into_iter()
        .map(|(id, pending)| {
            if pending.slots != Money::ZERO {
                rules.building_slots.insert(id.clone(), pending.slots);
            }
            let cost = pending
                .cost
                .or_else(|| pending.manufactory.then_some(prototype_cost).flatten())
                .ok_or_else(|| {
                    Error::invalid(&pending.path, format!("building {id} has no cost"))
                })?;
            let months = pending
                .months
                .or_else(|| pending.manufactory.then_some(prototype_months).flatten())
                .ok_or_else(|| {
                    Error::invalid(
                        &pending.path,
                        format!("building {id} has no construction time"),
                    )
                })?;
            Ok((
                id.clone(),
                BuildingDefinition {
                    constructible: matches!(id.as_str(), "temple" | "workshop" | "fort_15th"),
                    id,
                    cost,
                    months,
                    tax_modifier: pending.tax_modifier,
                    local_production_efficiency: pending.local_production_efficiency,
                    land_forcelimit: pending.land_forcelimit,
                    local_regiment_cost: pending.local_regiment_cost,
                    regiment_recruit_speed: pending.regiment_recruit_speed,
                    fort_level: pending.fort_level,
                    replaces: pending.replaces,
                },
            ))
        })
        .collect()
}

pub(super) fn slot_rules(content: &ContentRoot) -> Result<ConstructionRules, Error> {
    let mut rules = ConstructionRules::default();
    let file = content.read("common/defines.lua")?;
    for line in String::from_utf8_lossy(&file.bytes).lines() {
        let line = line.split("--").next().unwrap_or_default();
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "MAX_BUILDING_SLOTS"
        {
            rules.slot_limit = value
                .trim()
                .trim_end_matches(',')
                .trim()
                .parse()
                .map_err(|_| Error::invalid(&file.path, "invalid MAX_BUILDING_SLOTS"))?;
            break;
        }
    }
    match content.text_files("common/static_modifiers") {
        Ok(paths) => {
            for path in paths {
                let file = content.read(path)?;
                let tape = script::parse(&file)?;
                for (key, _, value) in tape.windows1252_reader().fields() {
                    let target = match key.read_str().as_ref() {
                        "city" => &mut rules.city_slots,
                        "development" => &mut rules.slots_per_development,
                        "arctic" => &mut rules.arctic_slots,
                        _ => continue,
                    };
                    let fields = value
                        .read_object()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    for (key, _, value) in fields.fields() {
                        if key.read_str() == "allowed_num_of_buildings" {
                            *target = decimal(&value, &file)?;
                        }
                    }
                }
            }
        }
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => return Err(error),
    }
    if rules.arctic_slots != Money::ZERO {
        match content.read("map/climate.txt") {
            Ok(file) => {
                let tape = script::parse(&file)?;
                for (key, _, value) in tape.windows1252_reader().fields() {
                    if key.read_str() != "arctic" {
                        continue;
                    }
                    let ids = value
                        .read_array()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    for id in ids.values() {
                        rules
                            .arctic_provinces
                            .insert(whole_u32(&id, &file, "arctic province")?);
                    }
                }
            }
            Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
    }
    Ok(rules)
}

fn whole_u32(
    value: &ValueReader<'_, '_, Windows1252Encoding>,
    file: &ContentFile,
    label: &str,
) -> Result<u32, Error> {
    value
        .read_scalar()
        .ok()
        .and_then(|value| value.to_u64().ok())
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| {
            Error::invalid(
                &file.path,
                format!("{label} must be a non-negative integer"),
            )
        })
}

fn decimal(
    value: &ValueReader<'_, '_, Windows1252Encoding>,
    file: &ContentFile,
) -> Result<Money, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
        .parse()
        .map_err(|error| Error::invalid(&file.path, format!("invalid building decimal: {error}")))
}
