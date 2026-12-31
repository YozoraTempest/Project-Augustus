// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::{collections::BTreeMap, path::PathBuf};

use augustus_core::{BuildingDefinition, ConstructionRules, Money};
use jomini::text::ValueReader;

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

struct PendingBuilding {
    cost: Option<Money>,
    months: Option<u32>,
    modifiers: super::economy::ModifierValues,
    local_regiment_cost: Money,
    regiment_recruit_speed: Money,
    fort_level: u32,
    replaces: Option<String>,
    gated: bool,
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
        for (key, operator, value) in tape.eu4_reader().fields() {
            let id = key.read_str().into_owned();
            script::equal(&file, operator, &id)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            let mut cost = None;
            let mut months = None;
            let mut modifiers = BTreeMap::new();
            let mut local_regiment_cost = Money::ZERO;
            let mut regiment_recruit_speed = Money::ZERO;
            let mut fort_level = 0;
            let mut effects = BTreeMap::new();
            let mut replaces = None;
            let mut goods = std::collections::BTreeSet::new();
            let mut gated = false;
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
                    "potential" | "build_trigger" => gated = true,
                    "manufactory" => {
                        script::equal(&file, operator, &name)?;
                        for good in value
                            .read_array()
                            .map_err(|err| Error::invalid(&file.path, err.to_string()))?
                            .values()
                        {
                            let name = good
                                .read_str()
                                .map_err(|err| Error::invalid(&file.path, err.to_string()))?;
                            if name != "all" {
                                goods.insert(name.into_owned());
                            }
                        }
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
                            if key.starts_with("local_has_")
                                && let Ok(text) = value.read_string()
                                && let Some((kind, amount)) =
                                    script::parse_modifier_value(&key, &text)
                            {
                                script::equal(&file, operator, &key)?;
                                modifiers.insert(kind, amount);
                            } else if let Ok(decimal) = decimal(&value, &file) {
                                effects.insert(key.to_string(), decimal);
                                if let Some((kind, amount)) =
                                    script::parse_modifier_value(&key, &decimal.to_string())
                                {
                                    script::equal(&file, operator, &key)?;
                                    modifiers.insert(kind, amount);
                                }
                            }
                            match key.as_ref() {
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
                                    // ConstructionRules already adds the building's own slot grant.
                                    modifiers
                                        .remove(&augustus_core::ModifierKey::AllowedNumOfBuildings);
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
            if manufactory {
                rules.manufactories.insert(id.clone(), goods);
            }
            let definition = PendingBuilding {
                cost,
                months,
                modifiers,
                local_regiment_cost,
                regiment_recruit_speed,
                fort_level,
                replaces,
                gated,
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
                    constructible: (pending.manufactory
                        && !pending.gated
                        && rules.city_manufactories.is_some())
                        || matches!(id.as_str(), "temple" | "workshop" | "fort_15th"),
                    id,
                    cost,
                    months,
                    modifiers: pending.modifiers,
                    local_regiment_cost: pending.local_regiment_cost,
                    regiment_recruit_speed: pending.regiment_recruit_speed,
                    fort_level: pending.fort_level,
                    replaces: pending.replaces,
                },
            ))
        })
        .collect()
}

pub(super) fn slot_rules(
    content: &ContentRoot,
    defines: &crate::Defines,
) -> Result<ConstructionRules, Error> {
    let mut rules = ConstructionRules::default();
    if let Some(limit) = defines.u32("NEconomy", "MAX_BUILDING_SLOTS")? {
        rules.slot_limit = limit;
    }
    rules.trade_center_slots = defines.u32("NEconomy", "COT_BUILDING_SLOTS")?.unwrap_or(0);
    for file in content.ordered_text_files("common/static_modifiers") {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.eu4_reader().fields() {
            let block = key.read_str();
            if block == "city" {
                rules.city_manufactories = None;
            }
            let target = match block.as_ref() {
                "city" => &mut rules.city_slots,
                "development" => &mut rules.slots_per_development,
                "arctic" => &mut rules.arctic_slots,
                _ => continue,
            };
            let fields = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            for (key, _, value) in fields.fields() {
                if key.read_str() == "allowed_num_of_manufactories" && block == "city" {
                    rules.city_manufactories = Some(decimal(&value, &file)?);
                } else if key.read_str() == "allowed_num_of_buildings" {
                    *target = decimal(&value, &file)?;
                }
            }
        }
    }
    if rules.arctic_slots != Money::ZERO {
        match content.read("map/climate.txt") {
            Ok(file) => {
                let tape = script::parse(&file)?;
                for (key, _, value) in tape.eu4_reader().fields() {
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
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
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
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
) -> Result<Money, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
        .parse()
        .map_err(|error| Error::invalid(&file.path, format!("invalid building decimal: {error}")))
}
