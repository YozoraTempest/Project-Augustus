// SPDX-License-Identifier: GPL-3.0-only

//! 宗教名到 GFX_icon_religion 帧号。帧从 1 起，catholic 是第 1 帧。

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::BTreeMap;

use jomini::text::{ObjectReader, ValueReader};

use super::economy::{ModifierValues, modifier_values};
use crate::{
    Error,
    content::{ContentFile, ContentStack, ordered_files},
    script,
};

#[derive(Default)]
pub(super) struct Religions {
    pub icons: BTreeMap<String, u32>,
    pub income: BTreeMap<String, ModifierValues>,
    pub rules: augustus_core::ReligionRules,
}

pub(super) fn load(stack: &ContentStack) -> Result<Religions, Error> {
    let mut religions = Religions::default();
    load_static_rules(stack, &mut religions.rules)?;
    for file in ordered_files(stack, "common/religions", "txt", false) {
        let file = match file {
            Ok(file) => file,
            Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Religions::default());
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
    // These are the ordinary country/province modifiers, not religious mechanics
    // such as councils, secondary faith, monuments or religious schools.
    for file in ordered_files(stack, "common/static_modifiers", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.eu4_reader().fields() {
            let section = key.read_str();
            if !matches!(
                section.as_ref(),
                "base_values" | "development" | "intolerance" | "inverse_religious_unity"
            ) {
                continue;
            }
            if let Ok(body) = value.read_object() {
                for (key, _, value) in body.fields() {
                    let key = key.read_str();
                    let Some(n) = value.read_scalar().ok().and_then(|s| s.to_f64().ok()) else {
                        continue;
                    };
                    let permille = (n * 1000.0).round();
                    match (section.as_ref(), key.as_ref()) {
                        ("base_values", "missionaries") => rules.base_missionaries = n as i32,
                        ("base_values", "tolerance_own") => rules.base_tolerance[0] = n as i32,
                        ("base_values", "tolerance_heretic") => rules.base_tolerance[1] = n as i32,
                        ("base_values", "tolerance_heathen") => rules.base_tolerance[2] = n as i32,
                        ("base_values", "global_missionary_strength") => {
                            rules.base_strength_permille = permille as i32
                        }
                        ("development", "local_missionary_strength") => {
                            rules.strength_penalty_per_dev = -permille as i32
                        }
                        ("intolerance", "local_tax_modifier") => {
                            rules.intolerance_tax_permille = permille as i64
                        }
                        ("inverse_religious_unity", "stability_cost_modifier") => {
                            rules.disunity_stability_permille = permille as u32
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(())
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
    // 重复 ID 整项替换：后一声明没有 country 块时不得沿用旧收入。
    religions.income.remove(name);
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
                "tolerance_own" => (&mut faith.tolerance[0], 1.0),
                "tolerance_heretic" => (&mut faith.tolerance[1], 1.0),
                "tolerance_heathen" => (&mut faith.tolerance[2], 1.0),
                "missionaries" => (&mut faith.missionaries, 1.0),
                "global_missionary_strength" => (&mut faith.strength_permille, 1000.0),
                "global_heretic_missionary_strength" => {
                    (&mut faith.other_strength_permille[0], 1000.0)
                }
                "global_heathen_missionary_strength" => {
                    (&mut faith.other_strength_permille[1], 1000.0)
                }
                "missionary_maintenance_cost" => (&mut faith.maintenance_permille, 1000.0),
                "religious_unity" => (&mut faith.unity_permille, 1000.0),
                _ => continue,
            };
            script::equal(file, operator, &name)?;
            let number = value
                .read_scalar()
                .ok()
                .and_then(|s| s.to_f64().ok())
                .ok_or_else(|| Error::invalid(&file.path, format!("{name}: expected number")))?;
            *out = (number * factor).round() as i32;
        }
        religions.income.insert(
            name.to_owned(),
            modifier_values(file, &modifiers)?
                .into_iter()
                .filter(|(k, _)| {
                    !matches!(
                        k,
                        augustus_core::ModifierKey::ToleranceOwn
                            | augustus_core::ModifierKey::ToleranceHeretic
                            | augustus_core::ModifierKey::ToleranceHeathen
                            | augustus_core::ModifierKey::GlobalMissionaryStrength
                    )
                })
                .collect(),
        );
    }
    if let Some((_, _, value)) = object
        .fields()
        .find(|(key, _, _)| key.read_str() == "province")
        && let Ok(province) = value.read_object()
        && let Some((_, _, strength)) = province
            .fields()
            .find(|(key, _, _)| key.read_str() == "local_missionary_strength")
        && let Some(rate) = strength.read_scalar().ok().and_then(|s| s.to_f64().ok())
    {
        faith.resistance_permille = (-rate * 1000.0).round() as i32;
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
