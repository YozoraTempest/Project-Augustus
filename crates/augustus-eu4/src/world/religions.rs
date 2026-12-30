// SPDX-License-Identifier: GPL-3.0-only

//! 宗教名到 GFX_icon_religion 帧号。帧从 1 起，catholic 是第 1 帧。

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::BTreeMap;

use jomini::text::{ObjectReader, ValueReader};

use super::economy::{modifier_values, parse_money};
use super::static_modifiers::{self, StaticBinding};
use crate::{
    Error,
    content::{ContentFile, ContentStack, ordered_files},
    script,
};
use augustus_core::{ModifierKey, Money};

#[derive(Default)]
pub(super) struct Religions {
    pub icons: BTreeMap<String, u32>,
    pub rules: augustus_core::ReligionRules,
}

pub(super) fn load(
    stack: &ContentStack,
    defines: &crate::Defines,
    start_year: i16,
) -> Result<Religions, Error> {
    let mut religions = Religions::default();
    let rules = &mut religions.rules;
    rules.maintenance_start_year = start_year;
    rules.maintenance_yearly = defines
        .money("NCountry", "ADVISOR_COST_INCREASE_PER_YEAR")?
        .unwrap_or(rules.maintenance_yearly);
    rules.maintenance_dev_cap = defines
        .u32("NEconomy", "MISSIONARY_MAINTENANCE_DEVELOPMENT_CAP")?
        .unwrap_or(rules.maintenance_dev_cap);
    for (key, target) in [
        ("MISSIONARY_MAINTENANCE_FACTOR", &mut rules.maintenance_base),
        (
            "MISSIONARY_MAINTENANCE_DEVELOPMENT_FACTOR",
            &mut rules.maintenance_per_dev,
        ),
        (
            "MISSIONARY_MAINTENANCE_AUTONOMY_BASE",
            &mut rules.maintenance_autonomy_base,
        ),
        (
            "MISSIONARY_MAINTENANCE_AUTONOMY_FACTOR",
            &mut rules.maintenance_autonomy_factor,
        ),
    ] {
        if let Some(value) = defines.money("NEconomy", key)? {
            *target = value;
        }
    }
    load_static_rules(stack, &mut religions.rules)?;
    for file in ordered_files(stack, "common/religions", "txt", false) {
        let file = match file {
            Ok(file) => file,
            Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                return Ok(religions);
            }
            Err(error) => return Err(error),
        };
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let name = key.read_str();
            script::equal(&file, operator, &name)?;
            let Ok(object) = value.read_object() else {
                continue;
            };
            if object.fields().any(|(k, _, v)| {
                k.read_str() == "can_form_personal_unions" && v.read_str().is_ok_and(|v| v == "yes")
            }) {
                religions.rules.union_groups.insert(name.to_string());
            }
            read_religion(&file, &name, &object, &mut religions)?;
        }
    }
    Ok(religions)
}

fn load_static_rules(
    stack: &ContentStack,
    rules: &mut augustus_core::ReligionRules,
) -> Result<(), Error> {
    rules.tolerance_unrest = Money::ZERO;
    rules.intolerance_unrest = Money::ZERO;
    rules.intolerance_tax_permille = 0;
    // These are the ordinary country/province modifiers, not religious mechanics
    // such as councils, secondary faith, monuments or religious schools.
    for file in ordered_files(stack, "common/static_modifiers", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.eu4_reader().fields() {
            let section = key.read_str();
            if !matches!(
                section.as_ref(),
                "base_values"
                    | "development"
                    | "tolerance"
                    | "intolerance"
                    | "inverse_religious_unity"
                    | "inflation"
            ) {
                continue;
            }
            if let Ok(body) = value.read_object() {
                match section.as_ref() {
                    "inflation" => rules.maintenance_per_inflation = Money::ZERO,
                    "tolerance" => rules.tolerance_unrest = Money::ZERO,
                    "intolerance" => {
                        rules.intolerance_unrest = Money::ZERO;
                        rules.intolerance_tax_permille = 0;
                        rules.intolerance_goods_permille = 0;
                    }
                    _ => {}
                }
                for (key, operator, value) in body.fields() {
                    let key = key.read_str();
                    let number = || {
                        script::equal(&file, operator, &key)?;
                        let raw = value
                            .read_str()
                            .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                        parse_money(&raw, &file.path, &key)
                    };
                    if section == "base_values" {
                        let Some(StaticBinding::Base(kind)) =
                            static_modifiers::country(&section, &key)
                        else {
                            continue;
                        };
                        match kind {
                            ModifierKey::GlobalMissionaryStrength => {
                                rules.base_strength_permille = scaled_rate(&file, number()?, 1_000)?
                            }
                            ModifierKey::Missionaries => {
                                rules.base_missionaries = scaled_rate(&file, number()?.trunc(), 1)?
                            }
                            ModifierKey::ToleranceOwn => {
                                rules.base_tolerance[0] = scaled_rate(&file, number()?.trunc(), 1)?
                            }
                            ModifierKey::ToleranceHeretic => {
                                rules.base_tolerance[1] = scaled_rate(&file, number()?.trunc(), 1)?
                            }
                            ModifierKey::ToleranceHeathen => {
                                rules.base_tolerance[2] = scaled_rate(&file, number()?.trunc(), 1)?
                            }
                            _ => {}
                        }
                        continue;
                    }
                    match (section.as_ref(), key.as_ref()) {
                        ("inflation", "missionary_maintenance_cost") => {
                            rules.maintenance_per_inflation = number()?
                        }
                        ("development", "local_missionary_strength") => {
                            rules.strength_penalty_per_dev = scaled_rate(&file, number()?, -1_000)?
                        }
                        ("tolerance", "local_unrest") => rules.tolerance_unrest = number()?,
                        ("intolerance", "local_unrest") => rules.intolerance_unrest = number()?,
                        ("intolerance", "trade_goods_size_modifier") => {
                            rules.intolerance_goods_permille =
                                i64::from(scaled_rate(&file, number()?, 1_000)?)
                        }
                        ("intolerance", "local_tax_modifier") => {
                            rules.intolerance_tax_permille =
                                i64::from(scaled_rate(&file, number()?, 1_000)?)
                        }
                        ("inverse_religious_unity", "stability_cost_modifier") => {
                            rules.disunity_stability_permille =
                                scaled_rate(&file, number()?, 1_000)?.max(0) as u32
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(())
}

fn scaled_rate(file: &ContentFile, rate: Money, factor: i32) -> Result<i32, Error> {
    rate.checked_mul(Money::from(factor))
        .and_then(|n| n.round().try_into().ok())
        .ok_or_else(|| Error::invalid(&file.path, "religion modifier out of range"))
}

fn read_religion(
    file: &ContentFile,
    name: &str,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
    religions: &mut Religions,
) -> Result<(), Error> {
    // 组本身没有 icon。有 icon 的是宗教；组下面再扫一层，不把流派和修正当成宗教。
    if let Some(frame) = direct_icon(file, object)? {
        return insert(file, religions, name, name, frame, object);
    }
    for (key, operator, value) in object.fields() {
        let child = key.read_str();
        let Ok(body) = value.read_object() else {
            continue;
        };
        script::equal(file, operator, &child)?;
        if child == "religious_schools" {
            for (id, op, value) in body.fields() {
                let id = id.read_str();
                script::equal(file, op, &id)?;
                let Ok(school) = value.read_object() else {
                    continue;
                };
                let text = |key: &str| {
                    school
                        .fields()
                        .find(|(k, _, _)| k.read_str() == key)
                        .and_then(|(_, _, v)| v.read_str().ok().map(|s| s.into_owned()))
                };
                religions.rules.schools.insert(
                    id.into_owned(),
                    augustus_core::ReligiousSchool {
                        group: name.to_owned(),
                        picture: text("picture").unwrap_or_default(),
                        show_modifier: text("religion_sub_modifier").as_deref() != Some("no"),
                        modifiers: modifier_values(file, &school)?,
                    },
                );
            }
            continue;
        }
        if let Some(frame) = direct_icon(file, &body)? {
            insert(file, religions, name, &child, frame, &body)?;
        }
    }
    Ok(())
}

fn direct_icon(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<Option<u32>, Error> {
    let mut frame = None;
    for (key, operator, value) in object.fields() {
        if key.read_str() != "icon" {
            continue;
        }
        script::equal(file, operator, "icon")?;
        let parsed = icon_frame(file, &value)?;
        if frame.replace(parsed).is_some() {
            return Err(Error::invalid(
                &file.path,
                "religion icon is specified twice",
            ));
        }
    }
    Ok(frame)
}

fn icon_frame(
    file: &ContentFile,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
) -> Result<u32, Error> {
    let scalar = value
        .read_scalar()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    let frame = scalar
        .to_u64()
        .ok()
        .and_then(|frame| u32::try_from(frame).ok())
        .filter(|frame| *frame >= 1)
        .ok_or_else(|| Error::invalid(&file.path, "religion icon must be a frame number from 1"))?;
    Ok(frame)
}

fn insert(
    file: &ContentFile,
    religions: &mut Religions,
    group: &str,
    name: &str,
    frame: u32,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<(), Error> {
    if let Some(previous) = religions.rules.faiths.get(name)
        && previous.group != group
    {
        return Err(Error::invalid(
            &file.path,
            format!("{name}: declared in multiple religion groups"),
        ));
    }
    if let Some(previous) = religions.icons.insert(name.to_owned(), frame)
        && previous != frame
    {
        return Err(Error::invalid(
            &file.path,
            format!("{name}: conflicting religion icon"),
        ));
    }
    let mut faith = augustus_core::Faith {
        group: group.to_owned(),
        enable_date: object
            .fields()
            .find(|(k, _, _)| k.read_str() == "date")
            .map(|(_, op, v)| {
                script::equal(file, op, "date")?;
                let date = v
                    .read_str()
                    .ok()
                    .and_then(|raw| jomini::common::Date::parse(raw.as_ref()).ok())
                    .ok_or_else(|| {
                        Error::invalid(&file.path, format!("{name}: invalid religion date"))
                    })?;
                super::game_date(date, &file.path)
            })
            .transpose()?,
        ..Default::default()
    };
    if let Some((_, operator, value)) = object
        .fields()
        .find(|(key, _, _)| key.read_str() == "country")
    {
        script::equal(file, operator, "country")?;
        let modifiers = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        for (key, operator, value) in modifiers.fields() {
            let name = key.read_str();
            let (out, factor) = match name.as_ref() {
                "tolerance_own" => (&mut faith.tolerance[0], 1),
                "tolerance_heretic" => (&mut faith.tolerance[1], 1),
                "tolerance_heathen" => (&mut faith.tolerance[2], 1),
                "missionaries" => (&mut faith.missionaries, 1),
                "global_missionary_strength" => (&mut faith.strength_permille, 1000),
                "global_heretic_missionary_strength" => {
                    (&mut faith.other_strength_permille[0], 1000)
                }
                "global_heathen_missionary_strength" => {
                    (&mut faith.other_strength_permille[1], 1000)
                }
                "missionary_maintenance_cost" => (&mut faith.maintenance_permille, 1000),
                "religious_unity" => (&mut faith.unity_permille, 1000),
                _ => continue,
            };
            script::equal(file, operator, &name)?;
            let raw = value
                .read_str()
                .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
            *out = scaled_rate(file, parse_money(&raw, &file.path, &name)?, factor)?;
        }
        faith.modifiers = modifier_values(file, &modifiers)?;
    }
    if let Some((_, _, value)) = object
        .fields()
        .find(|(key, _, _)| key.read_str() == "province")
        && let Ok(province) = value.read_object()
        && let Some((_, _, strength)) = province
            .fields()
            .find(|(key, _, _)| key.read_str() == "local_missionary_strength")
    {
        let raw = strength
            .read_str()
            .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
        let rate = parse_money(&raw, &file.path, "local_missionary_strength")?;
        faith.resistance_permille = scaled_rate(file, rate, -1_000)?;
    }
    religions.rules.faiths.insert(name.to_owned(), faith);
    Ok(())
}

pub(super) fn load_imperial_and_papal_rules(
    stack: &crate::content::ContentStack,
    macros: &script::Macros,
    diagnostics: &mut Vec<script::ScriptDiagnostic>,
    hre: &mut augustus_core::HreRules,
    papacy: &mut augustus_core::PapacyRules,
) {
    script::declarations(
        stack,
        "common/religions",
        macros,
        diagnostics,
        |c, group| {
            for faith in std::iter::once(group).chain(&group.fields) {
                if faith.yes("hre_religion") {
                    hre.default_dominant_religion = faith.key.clone();
                }
                if faith.yes("hre_heretic_religion") {
                    hre.default_heretic_religion = faith.key.clone();
                }
                if let Some(block) = faith.get("papacy") {
                    papacy.religion = faith.key.clone();
                    script::papacy::actions(c, block, papacy);
                }
            }
        },
    );
    script::declarations(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |c, f| match f.key.as_str() {
            "emperor"
            | "states_in_hre"
            | "free_cities_in_hre"
            | "free_city_in_hre"
            | "member_in_hre"
            | "occupied_imperial"
            | "emperor_revoked_reform" => {
                hre.static_modifiers.insert(f.key.clone(), c.modifiers(f));
            }
            "curia_controller" => papacy.curia_controller_modifiers = c.modifiers(f),
            "bought_indulgence" => papacy.bought_indulgence_modifiers = c.modifiers(f),
            "cardinals_spread_institution" => {
                papacy.cardinals_institution_growth = f
                    .get("institution_growth")
                    .and_then(|v| v.number(1))
                    .unwrap_or_default()
            }
            _ => (),
        },
    );
}
