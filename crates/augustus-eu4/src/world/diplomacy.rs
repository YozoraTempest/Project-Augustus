// SPDX-License-Identifier: GPL-3.0-only

//! 开局当天仍有效的外交关系，以及大厅展示用的标签与图标。

mod covert;
use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

use augustus_core::{DiplomacyState, GameDate, Money, SubjectKind};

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

pub(super) fn rules(
    defines: &crate::Defines,
    stack: &crate::content::ContentStack,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> Result<augustus_core::DiplomacyRules, Error> {
    use script::scaled_define_or;
    let mut rules = augustus_core::DiplomacyRules {
        covert: covert::load(defines, stack, diagnostics)?,
        ..Default::default()
    };
    rules.diploannex_liberty_threshold = scaled_define_or(
        defines,
        "NDiplomacy",
        "DIPLOANNEX_LIBERTY_THRESHOLD",
        1,
        rules.diploannex_liberty_threshold,
    )?;
    rules.autonomy_at_diplo_annex_milli = scaled_define_or(
        defines,
        "NEconomy",
        "AUTONOMY_AT_DIPLO_ANNEX",
        1000,
        rules.autonomy_at_diplo_annex_milli,
    )?;
    let r = &mut rules.succession;
    script::for_file(
        stack,
        "common/opinion_modifiers",
        diagnostics,
        |_, fields, _| {
            for item in fields {
                let value = match item.key.as_str() {
                    "royal_marriage" => &mut r.marriage_opinion,
                    "same_dynasty" => &mut r.dynasty_opinion,
                    _ => continue,
                };
                if let Some(points) = item.get("opinion").and_then(|f| f.number(1000)) {
                    *value = points;
                }
            }
        },
    );
    script::for_file(
        stack,
        "common/wargoal_types",
        diagnostics,
        |_, fields, _| {
            for item in fields {
                let value = match item.key.as_str() {
                    "take_capital_throne" => &mut r.claim_cost_permille,
                    "take_capital_personal_union" => &mut r.restore_cost_permille,
                    _ => continue,
                };
                if let Some(cost) = item
                    .get("attacker")
                    .and_then(|f| f.get("peace_cost_factor"))
                    .and_then(|f| f.number(1000))
                {
                    *value = cost;
                }
            }
        },
    );
    script::for_file(
        stack,
        "common/subject_types",
        diagnostics,
        |_, fields, _| {
            for item in fields.iter().filter(|f| f.key == "personal_union") {
                for (key, value) in [
                    ("has_overlords_ruler", &mut r.share_ruler),
                    ("can_be_integrated", &mut r.integrable),
                    ("can_union_break", &mut r.breakable),
                    ("transfer_subjects_when_made", &mut r.transfer_subjects),
                    ("should_quit_wars_on_activation", &mut r.quit_wars),
                    ("has_power_projection", &mut r.power_projection),
                ] {
                    if let Some(raw) = item.text(key) {
                        *value = raw == "yes";
                    }
                }
            }
        },
    );
    r.union_cost = scaled_define_or(
        defines,
        "NDiplomacy",
        "PEACE_COST_UNION",
        1000,
        r.union_cost,
    )?;
    r.integration_years = scaled_define_or(
        defines,
        "NDiplomacy",
        "INTEGRATE_UNION_MIN_YEARS",
        1,
        r.integration_years,
    )?;
    r.break_prestige = scaled_define_or(
        defines,
        "NCountry",
        "BREAK_MARRIAGE_PRESTIGE_PENALTY",
        1,
        r.break_prestige,
    )?;
    r.break_stability = scaled_define_or(
        defines,
        "NCountry",
        "BREAK_MARRIAGE_STABILITY_PENALTY",
        1,
        r.break_stability,
    )?;
    r.claim_prestige = scaled_define_or(
        defines,
        "NCountry",
        "CLAIM_THRONE_PRESTIGE_PENALTY",
        1,
        r.claim_prestige,
    )?;
    r.claim_trust = scaled_define_or(
        defines,
        "NDiplomacy",
        "CLAIM_THRONE_TRUST",
        1,
        r.claim_trust,
    )?;
    r.vote = scaled_define_or(defines, "NDiplomacy", "HRE_VOTE_ROYAL_MARRIAGE", 1, r.vote)?;
    r.liberty = scaled_define_or(
        defines,
        "NCountry",
        "LIBERTY_DESIRE_ROYAL_MARRIAGE",
        1,
        r.liberty,
    )?;
    r.queen_chance = scaled_define_or(
        defines,
        "NCountry",
        "ROYAL_MARRIAGE_QUEEN_CHANCE",
        1,
        r.queen_chance,
    )?;
    rules.min_subject_years = scaled_define_or(
        defines,
        "NDiplomacy",
        "INTEGRATE_VASSAL_MIN_YEARS",
        1,
        rules.min_subject_years,
    )?;
    rules.annex_prestige_milli = scaled_define_or(
        defines,
        "NCountry",
        "ANNEX_OR_INTEGRATE_PRESTIGE",
        1000,
        rules.annex_prestige_milli,
    )?;
    rules.high_liberty_desire = scaled_define_or(
        defines,
        "NCountry",
        "HIGH_LIBERTY_DESIRE",
        1,
        rules.high_liberty_desire,
    )?;
    rules.goal_tick_milli = scaled_define_or(
        defines,
        "NMilitary",
        "DEFAULT_WARGOAL_TICKINGWARSCORE_BONUS",
        1000,
        rules.goal_tick_milli,
    )?;
    rules.goal_cap_milli = scaled_define_or(
        defines,
        "NMilitary",
        "WARGOAL_MAX_BONUS",
        1000,
        rules.goal_cap_milli,
    )?;
    rules.colony_base_tariff_permille = scaled_define_or(
        defines,
        "NCountry",
        "BASE_TARIFF",
        1000,
        rules.colony_base_tariff_permille,
    )?;
    let mut goal = None;
    script::for_file(stack, "common/cb_types", diagnostics, |_, fields, _| {
        for cb in fields {
            if cb.key == "cb_colonial_independence_war" {
                goal = cb
                    .yes("independence")
                    .then(|| cb.text("war_goal").map(str::to_owned))
                    .flatten();
            }
        }
    });
    let base = scaled_define_or(defines, "NDiplomacy", "PEACE_COST_INDEPENDANCE", 1, 30u32)?;
    rules.independence_cost_milli = None;
    if let Some(goal) = goal {
        script::for_file(
            stack,
            "common/wargoal_types",
            diagnostics,
            |_, fields, _| {
                for def in fields.into_iter().filter(|d| d.key == goal) {
                    rules.independence_cost_milli = def.get("attacker").and_then(|a| {
                        if def.text("type") != Some("defend_capital")
                            || !a
                                .get("peace_options")?
                                .items
                                .iter()
                                .any(|id| id == "po_independence")
                        {
                            return None;
                        }
                        let factor = a
                            .get("peace_cost_factor")
                            .map_or(Some(1000), |f| f.number(1000))?;
                        base.checked_mul(factor)
                    });
                }
            },
        );
    }
    Ok(rules)
}

pub(super) fn diplomat_speed(defines: &crate::Defines) -> Result<Option<NonZeroU32>, Error> {
    defines
        .money("NDiplomacy", "DIPLOMAT_SPEED")?
        .map(|value| {
            value
                .checked_mul(Money::from(1000))
                .and_then(|n| u32::try_from(n).ok())
                .and_then(NonZeroU32::new)
                .ok_or_else(|| {
                    Error::invalid(
                        defines.source_path("NDiplomacy", "DIPLOMAT_SPEED"),
                        "DIPLOMAT_SPEED must be positive",
                    )
                })
        })
        .transpose()
}

pub(super) fn peace_cost_cap(defines: &crate::Defines) -> Result<Option<i64>, Error> {
    defines
        .i64("NDiplomacy", "MAX_WARSCORE")?
        .map(|cap| {
            cap.checked_mul(1000).filter(|n| *n >= 0).ok_or_else(|| {
                Error::invalid(
                    defines.source_path("NDiplomacy", "MAX_WARSCORE"),
                    "MAX_WARSCORE must be a non-negative integer",
                )
            })
        })
        .transpose()
}

#[derive(Default)]
pub(super) struct SubjectTypes {
    pub sprites: BTreeMap<String, String>,
    pub tributary_state: bool,
}

/// Read subject-type declarations in order, including inherited development ratios.
pub(super) fn load_subject_types(
    content: &ContentRoot,
    economy: &mut augustus_core::EconomyRules,
) -> Result<SubjectTypes, Error> {
    let mut types = SubjectTypes::default();
    let mut tribute = BTreeMap::<String, bool>::new();
    let mut ratios = BTreeMap::<String, Money>::new();
    let files = match content.text_files("common/subject_types") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(types);
        }
        Err(error) => return Err(error),
    };
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (kind, _, definition) in tape.eu4_reader().fields() {
            let Ok(definition) = definition.read_object() else {
                continue;
            };
            for (key, _, value) in definition.fields() {
                let name = kind.read_str();
                match key.read_str().as_ref() {
                    "sprite" => {
                        types
                            .sprites
                            .insert(name.into_owned(), text(&file, &value)?);
                    }
                    "copy_from" => {
                        let parent = text(&file, &value)?;
                        let sends_tribute = tribute.get(&parent).copied().unwrap_or_default();
                        tribute.insert(name.to_string(), sends_tribute);
                        let ratio = ratios.get(&parent).copied().unwrap_or_default();
                        ratios.insert(name.into_owned(), ratio);
                    }
                    "can_send_tribute" => {
                        tribute.insert(name.into_owned(), text(&file, &value)? == "yes");
                    }
                    "liberty_desire_development_ratio" => {
                        let ratio = super::economy::parse_money(
                            &text(&file, &value)?,
                            &file.path,
                            "liberty_desire_development_ratio",
                        )?;
                        ratios.insert(name.into_owned(), ratio);
                    }
                    _ => {}
                }
            }
        }
    }
    for (key, kind) in [
        ("vassal", SubjectKind::Vassal),
        ("march", SubjectKind::March),
        ("colony", SubjectKind::Colony),
        ("personal_union", SubjectKind::PersonalUnion),
    ] {
        if let Some(&ratio) = ratios.get(key).or_else(|| ratios.get("default")) {
            economy.liberty_desire_per_development.insert(kind, ratio);
        }
    }
    // Other types can inherit tribute payments without being tributary_state.
    types.tributary_state = tribute.get("tributary_state") == Some(&true);
    Ok(types)
}

pub(super) fn apply(
    content: &ContentRoot,
    at: Date,
    landed: &BTreeSet<String>,
    tributaries_enabled: bool,
    truces: &mut Vec<(String, String, GameDate)>,
    presentations: &mut BTreeMap<String, CountryPresentation>,
    names: &BTreeMap<String, String>,
) -> Result<(DiplomacyState, Vec<crate::ScriptDiagnostic>), Error> {
    let mut diagnostics = Vec::new();
    let mut diplomacy = DiplomacyState::default();
    for (tag, presentation) in presentations.iter_mut() {
        presentation
            .diplomacy
            .retain(|tie| landed.contains(tag) && landed.contains(&tie.other));
        for tie in &presentation.diplomacy {
            if tag != &tie.other {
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
            return Ok((diplomacy, diagnostics));
        }
        Err(error) => return Err(error),
    };
    let mut tributaries = BTreeMap::new();
    let mut from_files: BTreeMap<String, Vec<DiplomaticTie>> = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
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
            if first == second || !landed.contains(&first) || !landed.contains(&second) {
                continue;
            }
            let tributary = tributaries_enabled
                && kind == "dependency"
                && subject_type.as_deref() == Some("tributary_state");
            if tributary
                && tributaries
                    .insert((first.clone(), second.clone()), file.path.clone())
                    .is_some()
            {
                continue;
            }
            let subject_kind = match kind.as_str() {
                "vassal" => Some(SubjectKind::Vassal),
                "march" => Some(SubjectKind::March),
                "union" => Some(SubjectKind::PersonalUnion),
                "dependency" => subject_type.as_deref().and_then(|name| match name {
                    "appanage" | "daimyo_vassal" | "client_vassal" => Some(SubjectKind::Vassal),
                    _ => SubjectKind::from_script_name(name),
                }),
                _ => None,
            };
            if let Some(subject) = subject_kind {
                let established_on = start.map(|d| super::game_date(d, &file.path)).transpose()?;
                diplomacy.add_subject_since(&first, &second, subject, established_on);
            }
            match kind.as_str() {
                "military_access" => diplomacy.grant_military_access(&first, &second),
                "truce" => {
                    if let Some(end) = end {
                        truces.push((first, second, super::game_date(end, &file.path)?));
                    }
                    continue;
                }
                "royal_marriage" => diplomacy.add_historical_marriage(
                    &first,
                    &second,
                    super::game_date(start.unwrap_or(at), &file.path)?,
                ),
                "alliance" => diplomacy.add_alliance(&first, &second),
                "historical_friend" => diplomacy.add_historical_friend(&first, &second),
                "historical_rival" => diplomacy.add_historical_rival(&first, &second),
                _ => {}
            }
            let (first_label, second_label) = labels(&kind, subject_type.as_deref());
            let (first_icon, second_icon) = icons(&kind, subject_type.as_deref());
            let presentation_only_subject =
                kind == "dependency" && subject_kind.is_none() && !tributary;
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
    // Resolve after ordinary subjects so file order cannot change precedence.
    for ((overlord, tag), path) in tributaries {
        if diplomacy.subject(&tag).is_some() || diplomacy.subject(&overlord).is_some() {
            diagnostics.push(crate::ScriptDiagnostic::File {
                path,
                message: format!(
                    "ordinary subject history overrides tributary relationship: {overlord} -> {tag}"
                ),
            });
            continue;
        }
        if !diplomacy.add_opening_tributary(&overlord, &tag) {
            return Err(Error::invalid(
                path,
                format!("conflicting tributary relationship: {overlord} -> {tag}"),
            ));
        }
    }
    for (tag, mut ties) in from_files {
        if let Some(presentation) = presentations.get_mut(&tag) {
            ties.append(&mut presentation.diplomacy);
            presentation.diplomacy = ties;
        }
    }
    Ok((diplomacy, diagnostics))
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
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
) -> Result<String, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))
}

fn date(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
    field: &str,
) -> Result<Date, Error> {
    let text = text(file, value)?;
    Date::parse(text.as_bytes())
        .map_err(|_| Error::invalid(&file.path, format!("invalid {field}: {text}")))
}
#[cfg(test)]
#[test]
#[ignore = "requires EU4_GAME_DIR 1.37.5"]
fn real_1444_marriages_and_unions() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let game = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &game,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let opening = rules.opening(None, None, None).unwrap();
    let w = opening.state();
    let d = w.diplomacy();
    assert_eq!(w.capture_marriages_and_succession().marriages.len(), 3);
    for tag in ["TAU", "BPR", "KAL"] {
        assert!(d.married("AVA", tag));
    }
    let unions = w
        .country_tags()
        .filter(|t| {
            d.subject(t)
                .is_some_and(|s| s.kind == SubjectKind::PersonalUnion)
        })
        .count();
    assert_eq!(unions, 10);
    for (a, b) in [
        ("ARA", "NAP"),
        ("DAN", "SWE"),
        ("DAN", "NOR"),
        ("BUR", "FLA"),
        ("BUR", "BRB"),
        ("BUR", "HOL"),
    ] {
        assert!(d.senior_union_with(a, b));
        assert_eq!(w.monarch_identity(a), w.monarch_identity(b), "{a}–{b}");
        if a == "DAN" {
            assert!(w.monarch_identity(a).is_some());
        }
    }
    let r = &w.diplomacy_rules().succession;
    assert_eq!(
        (r.union_cost, r.claim_cost_permille, r.restore_cost_permille),
        (60000, 1400, 1000)
    );
    assert_eq!((r.marriage_opinion, r.dynasty_opinion), (25000, 15000));
    assert!(
        r.integrable
            && r.breakable
            && r.transfer_subjects
            && r.quit_wars
            && r.share_ruler
            && !r.power_projection
    );
    assert!(w.union_eligible("FRA"));
    assert!(!w.union_eligible("AVA"));
}
