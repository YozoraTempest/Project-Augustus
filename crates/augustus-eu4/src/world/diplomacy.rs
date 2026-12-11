// SPDX-License-Identifier: GPL-3.0-only

//! 开局当天仍有效的外交关系，以及大厅展示用的标签与图标。

use std::{collections::BTreeMap, num::NonZeroU32};

use augustus_core::{Country, DiplomacyState, Money, SubjectKind};

use super::{CountryPresentation, DiplomaticTie};
use jomini::common::Date;

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

/// 这些是 `history/diplomacy` 里实际出现的关系块。带 `first` 和 `second` 的其他块也接受。
const NAMED_RELATIONS: &[&str] = &[
    "alliance",
    "royal_marriage",
    "guarantee",
    "vassal",
    "march",
    "union",
    "dependency",
];

pub(super) fn diplomat_speed(content: &ContentRoot) -> Result<Option<NonZeroU32>, Error> {
    let file = content.read("common/defines.lua")?;
    String::from_utf8_lossy(&file.bytes)
        .lines()
        .filter_map(|line| line.split("--").next()?.split_once('='))
        .find(|(key, _)| key.trim() == "DIPLOMAT_SPEED")
        .map(|(_, value)| {
            let value = value
                .trim()
                .trim_end_matches(',')
                .trim()
                .parse::<Money>()
                .ok();
            value
                .and_then(|speed| u32::try_from(speed.checked_mul(Money::from(1000))?).ok())
                .and_then(NonZeroU32::new)
                .ok_or_else(|| Error::invalid(&file.path, "DIPLOMAT_SPEED must be positive"))
        })
        .transpose()
}

/// 读取外交定义中的战争分上限；测试内容省略该项时保留模拟默认值。
pub(super) fn peace_cost_cap(content: &ContentRoot) -> Result<Option<i64>, Error> {
    let mut cap = None;
    let mut read = |file: ContentFile, key: &str| -> Result<(), Error> {
        for (name, value) in String::from_utf8_lossy(&file.bytes)
            .lines()
            .filter_map(|line| line.split("--").next()?.split_once('='))
        {
            if name.trim() == key {
                cap = Some(
                    value
                        .trim()
                        .trim_end_matches(',')
                        .trim()
                        .parse::<i64>()
                        .ok()
                        .filter(|value| *value >= 0)
                        .and_then(|value| value.checked_mul(1_000))
                        .ok_or_else(|| {
                            Error::invalid(
                                &file.path,
                                "MAX_WARSCORE must be a non-negative integer",
                            )
                        })?,
                );
            }
        }
        Ok(())
    };
    read(content.read("common/defines.lua")?, "MAX_WARSCORE")?;
    for path in content.files("common/defines", "lua")? {
        read(content.read(path)?, "NDefines.NDiplomacy.MAX_WARSCORE")?;
    }
    Ok(cap)
}

/// 读取属国定义中的图标名；没有定义文件的测试内容包保留空表。
pub(super) fn subject_type_sprites(
    content: &ContentRoot,
) -> Result<BTreeMap<String, String>, Error> {
    let mut sprites = BTreeMap::new();
    let files = match content.text_files("common/subject_types") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(sprites);
        }
        Err(error) => return Err(error),
    };
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (kind, _, definition) in tape.windows1252_reader().fields() {
            let Ok(definition) = definition.read_object() else {
                continue;
            };
            for (key, _, value) in definition.fields() {
                if key.read_str() == "sprite" {
                    sprites.insert(kind.read_str().into_owned(), text(&file, &value)?);
                }
            }
        }
    }
    Ok(sprites)
}

pub(super) fn apply(
    content: &ContentRoot,
    at: Date,
    countries: &BTreeMap<String, Country>,
    presentations: &mut BTreeMap<String, CountryPresentation>,
    names: &BTreeMap<String, String>,
) -> Result<DiplomacyState, Error> {
    let mut diplomacy = DiplomacyState::default();
    for (tag, presentation) in presentations.iter() {
        for tie in &presentation.diplomacy {
            if tag != &tie.other
                && countries.contains_key(tag)
                && countries.contains_key(&tie.other)
            {
                match tie.label.as_str() {
                    "historical_friend" => diplomacy.add_historical_friend(tag, &tie.other),
                    "historical_rival" => diplomacy.add_historical_rival(tag, &tie.other),
                    _ => {}
                }
            }
        }
    }
    let files = match content.text_files("history/diplomacy") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(diplomacy);
        }
        Err(error) => return Err(error),
    };
    let mut from_files: BTreeMap<String, Vec<DiplomaticTie>> = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.windows1252_reader().fields() {
            let kind = key.read_str().into_owned();
            let Ok(object) = value.read_object() else {
                continue;
            };
            script::equal(&file, operator, &kind)?;
            let mut first = None;
            let mut second = None;
            let mut start = None;
            let mut end = None;
            let mut subject_type = None;
            for (key, operator, value) in object.fields() {
                let name = key.read_str();
                script::equal(&file, operator, &name)?;
                match name.as_ref() {
                    "first" => first = Some(text(&file, &value)?),
                    "second" => second = Some(text(&file, &value)?),
                    "start_date" => start = Some(date(&file, &value, "start_date")?),
                    "end_date" => end = Some(date(&file, &value, "end_date")?),
                    "subject_type" => subject_type = Some(text(&file, &value)?),
                    _ => {}
                }
            }
            let (Some(first), Some(second)) = (first, second) else {
                if NAMED_RELATIONS.contains(&kind.as_str()) {
                    return Err(Error::invalid(
                        &file.path,
                        format!("{kind} is missing first or second"),
                    ));
                }
                continue;
            };
            if !active(start, end, at) {
                continue;
            }
            if first == second
                || !countries.contains_key(&first)
                || !countries.contains_key(&second)
            {
                continue;
            }
            match (kind.as_str(), subject_type.as_deref()) {
                ("alliance", _) => diplomacy.add_alliance(&first, &second),
                ("vassal", _) | ("dependency", Some("appanage")) => {
                    diplomacy.add_subject(&first, &second, SubjectKind::Vassal);
                }
                ("march", _) => diplomacy.add_subject(&first, &second, SubjectKind::March),
                ("union", _) => diplomacy.add_subject(&first, &second, SubjectKind::PersonalUnion),
                ("historical_friend", _) => diplomacy.add_historical_friend(&first, &second),
                ("historical_rival", _) => diplomacy.add_historical_rival(&first, &second),
                _ => {}
            }
            let (first_label, second_label) = labels(&kind, subject_type.as_deref());
            let (first_icon, second_icon) = icons(&kind, subject_type.as_deref());
            let presentation_only_subject =
                kind == "dependency" && subject_type.as_deref() != Some("appanage");
            let allied_or_subject = matches!(
                kind.as_str(),
                "alliance" | "vassal" | "march" | "union" | "dependency"
            );
            for (tag, other, label, icon, forward) in [
                (&first, &second, first_label, first_icon, true),
                (&second, &first, second_label, second_icon, false),
            ] {
                from_files
                    .entry(tag.clone())
                    .or_default()
                    .push(DiplomaticTie {
                        label,
                        icon: icon.to_owned(),
                        other: other.clone(),
                        allied_or_subject,
                        presentation_only_subject,
                        tooltip: relation_tip(
                            names,
                            &kind,
                            subject_type.as_deref(),
                            &first,
                            &second,
                            forward,
                        ),
                    });
            }
        }
    }
    for (tag, mut ties) in from_files {
        if let Some(presentation) = presentations.get_mut(&tag) {
            ties.append(&mut presentation.diplomacy);
            presentation.diplomacy = ties;
        }
    }
    Ok(diplomacy)
}

fn relation_tip(
    names: &BTreeMap<String, String>,
    kind: &str,
    subject_type: Option<&str>,
    first: &str,
    second: &str,
    from_first: bool,
) -> Option<String> {
    let first = names.get(first).map(String::as_str).unwrap_or(first);
    let second = names.get(second).map(String::as_str).unwrap_or(second);
    let other = if from_first { second } else { first };
    let (key, subject) = match kind {
        "vassal" | "march" => ("TAG_IS_LESSER_SUBJECT", Some(kind)),
        "union" => ("TAG_IS_LESSER_SUBJECT", Some("personal_union")),
        "dependency" => ("TAG_IS_LESSER_SUBJECT", Some(subject_type?)),
        "alliance" => ("CW_WARNALLIES2", None),
        "royal_marriage" => ("DIPIRO_RM_WITH", None),
        "guarantee" => ("CW_WARNGUARANTEED2", None),
        _ => return None,
    };
    let mut text = names.get(key)?.trim().to_owned();
    if let Some(subject) = subject {
        text = text.replace("$SUBJECTTYPE$", names.get(&format!("{subject}_title"))?);
    }
    Some(
        text.replace("$SUBJECT$", second)
            .replace("$OVERLORD$", first)
            .replace("$NAME$", other)
            .replace("$ENEMY$", second)
            .replace("$COUNTRY$", first),
    )
}

fn icons(kind: &str, subject_type: Option<&str>) -> (&'static str, &'static str) {
    match kind {
        "alliance" => ("GFX_diplomacy_alliances", "GFX_diplomacy_alliances"),
        "royal_marriage" => ("GFX_diplomacy_royalmarriage", "GFX_diplomacy_royalmarriage"),
        "guarantee" => ("GFX_diplomacy_guaranting", "GFX_diplomacy_guaranteed"),
        "vassal" => ("GFX_diplomacy_leadvassal", "GFX_diplomacy_amvassal"),
        "march" => ("GFX_diplomacy_leadmarch", "GFX_diplomacy_weakmarch"),
        "union" => ("GFX_diplomacy_leadunions", "GFX_diplomacy_inunion"),
        "dependency" => match subject_type {
            Some("tributary_state") => ("GFX_diplomacy_leadtributary", "GFX_diplomacy_amtributary"),
            Some("appanage") => (
                "GFX_icon_diplomacy_lead_appanage",
                "GFX_icon_diplomacy_am_appanage",
            ),
            _ => ("GFX_diplomacy_leadvassal", "GFX_diplomacy_amvassal"),
        },
        _ => ("GFX_diplomacy_relations", "GFX_diplomacy_relations"),
    }
}

fn labels(kind: &str, subject_type: Option<&str>) -> (String, String) {
    match kind {
        "alliance" => ("alliance".to_owned(), "alliance".to_owned()),
        "royal_marriage" => ("royal_marriage".to_owned(), "royal_marriage".to_owned()),
        "guarantee" => ("GUARANTEEING".to_owned(), "guaranteed".to_owned()),
        "vassal" => ("vassal_title".to_owned(), "DEFAULT_OVERLORD".to_owned()),
        "march" => ("march_title".to_owned(), "DEFAULT_OVERLORD".to_owned()),
        "union" => (
            "PERSONAL_UNION".to_owned(),
            "personal_union_title".to_owned(),
        ),
        "dependency" => (
            subject_type
                .map(|name| format!("{name}_title"))
                .unwrap_or_else(|| "dependency".to_owned()),
            "DEFAULT_OVERLORD".to_owned(),
        ),
        other => (other.to_owned(), other.to_owned()),
    }
}

/// `start_date` 当天算在内，`end_date` 当天已经结束。没写开始日期的不算生效。
fn active(start: Option<Date>, end: Option<Date>, at: Date) -> bool {
    let Some(start) = start else {
        return false;
    };
    start <= at && end.is_none_or(|end| end > at)
}

fn text(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, jomini::Windows1252Encoding>,
) -> Result<String, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))
}

fn date(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, jomini::Windows1252Encoding>,
    field: &str,
) -> Result<Date, Error> {
    let text = text(file, value)?;
    Date::parse(text.as_bytes())
        .map_err(|_| Error::invalid(&file.path, format!("invalid {field}: {text}")))
}
