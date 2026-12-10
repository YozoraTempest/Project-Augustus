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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use augustus_core::{Country, SubjectKind};

    use crate::content::ContentRoot;

    use super::{CountryPresentation, apply};

    #[test]
    fn start_date_is_included_and_end_date_has_already_ended() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "augustus-diplomacy-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("history/diplomacy")).unwrap();
        fs::write(
            root.join("history/diplomacy/sample.txt"),
            r#"
                guarantee = { first = TUR second = RAG start_date = 1444.11.11 end_date = 1500.1.1 }
                alliance = { first = FRA second = CAS start_date = 1444.1.1 end_date = 1450.1.1 }
                royal_marriage = { first = FRA second = CAS start_date = 1440.1.1 end_date = 1444.11.11 }
                vassal = { first = TUR second = WAL start_date = 1440.1.1 end_date = 1443.1.1 }
                march = { first = AAA second = BBB start_date = 1444.11.11 }
                union = { first = AAA second = CCC start_date = 1444.1.1 }
                dependency = { subject_type = appanage first = AAA second = DDD start_date = 1444.1.1 }
                dependency = { subject_type = tributary_state first = MNG second = DAI start_date = 1444.1.1 end_date = 1500.1.1 }
            "#,
        )
        .unwrap();
        let countries = BTreeMap::from([
            ("AAA".to_owned(), Country::new("AAA")),
            ("BBB".to_owned(), Country::new("BBB")),
            ("CCC".to_owned(), Country::new("CCC")),
            ("DDD".to_owned(), Country::new("DDD")),
            ("TUR".to_owned(), Country::new("TUR")),
            ("RAG".to_owned(), Country::new("RAG")),
            ("FRA".to_owned(), Country::new("FRA")),
            ("CAS".to_owned(), Country::new("CAS")),
            ("WAL".to_owned(), Country::new("WAL")),
            ("MNG".to_owned(), Country::new("MNG")),
            ("DAI".to_owned(), Country::new("DAI")),
        ]);
        let mut presentations = countries
            .keys()
            .cloned()
            .map(|tag| (tag, CountryPresentation::default()))
            .collect();
        let diplomacy = apply(
            &ContentRoot::new(&root),
            jomini::common::Date::from_ymd(1444, 11, 11),
            &countries,
            &mut presentations,
            &BTreeMap::from([
                (
                    "TAG_IS_LESSER_SUBJECT".into(),
                    "$SUBJECT$ is a $SUBJECTTYPE$ of $OVERLORD$.".into(),
                ),
                ("tributary_state_title".into(), "Tributary State".into()),
                ("MNG".into(), "Ming".into()),
                ("DAI".into(), "Dai Viet".into()),
            ]),
        )
        .unwrap();
        let _ = fs::remove_dir_all(&root);
        let tur: Vec<_> = presentations
            .get("TUR")
            .unwrap()
            .diplomacy
            .iter()
            .map(|tie| tie.label.as_str())
            .collect();
        assert_eq!(tur, ["GUARANTEEING"]);
        assert_eq!(
            presentations.get("RAG").unwrap().diplomacy[0].label,
            "guaranteed"
        );
        let fra: Vec<_> = presentations
            .get("FRA")
            .unwrap()
            .diplomacy
            .iter()
            .map(|tie| tie.label.as_str())
            .collect();
        assert_eq!(fra, ["alliance"]);
        for tag in ["FRA", "CAS", "MNG", "DAI"] {
            assert!(presentations[tag].diplomacy[0].allied_or_subject);
        }
        assert!(!presentations["RAG"].diplomacy[0].allied_or_subject);
        assert_eq!(
            presentations.get("MNG").unwrap().diplomacy[0].label,
            "tributary_state_title"
        );
        assert_eq!(
            presentations.get("DAI").unwrap().diplomacy[0].label,
            "DEFAULT_OVERLORD"
        );
        for tag in ["MNG", "DAI"] {
            assert_eq!(
                presentations[tag].diplomacy[0].tooltip.as_deref(),
                Some("Dai Viet is a Tributary State of Ming.")
            );
        }
        assert!(presentations.get("WAL").unwrap().diplomacy.is_empty());
        assert!(diplomacy.allied("CAS", "FRA"));
        assert!(diplomacy.subject("WAL").is_none());
        assert!(diplomacy.subject("DAI").is_none());
        for (subject, kind) in [
            ("BBB", SubjectKind::March),
            ("CCC", SubjectKind::PersonalUnion),
            ("DDD", SubjectKind::Vassal),
        ] {
            let relation = diplomacy.subject(subject).unwrap();
            assert_eq!(relation.overlord, "AAA");
            assert_eq!(relation.kind, kind);
        }
    }
}
