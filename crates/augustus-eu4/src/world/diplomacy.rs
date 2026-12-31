// SPDX-License-Identifier: GPL-3.0-only

//! 开局当天仍有效的外交关系，以及大厅展示用的标签与图标。

mod covert;
pub(super) mod espionage;
use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
    path::PathBuf,
};

use augustus_core::{DiplomacyState, GameDate, Money, SubjectKind, SubjectTypeRules};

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

#[derive(Debug, Clone)]
pub(super) struct OpeningRelation {
    path: PathBuf,
    kind: String,
    first: String,
    second: String,
    start: Date,
    end: Option<Date>,
    subject_type: Option<String>,
    trade_league: bool,
}

impl OpeningRelation {
    pub(super) fn concerns_subject(&self, tag: &str) -> bool {
        self.second == tag && !self.trade_league
    }
}

fn load_relation_modifiers(
    stack: &crate::content::ContentStack,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
    rules: &mut augustus_core::DiplomacyRules,
) {
    use super::static_modifiers::{StaticBinding, resolve_binding};
    use augustus_core::{ModifierScope, ModifierValue};
    rules.trade_refusal_permille = 0;
    script::for_file(
        stack,
        "common/static_modifiers",
        diagnostics,
        |path, roots, diagnostics| {
            for root in roots {
                match root.key.as_str() {
                    "num_of_marriages" => rules.marriage_modifiers.clear(),
                    "trade_refusal" => rules.trade_refusal_permille = 0,
                    "total_occupation" => rules.occupation_exhaustion_per_percent = Money::ZERO,
                    _ => continue,
                }
                for field in root.fields {
                    let Some(StaticBinding::Modifier(key)) =
                        resolve_binding(&root.key, &field.key, ModifierScope::Country)
                    else {
                        continue;
                    };
                    let value = field
                        .value
                        .as_deref()
                        .filter(|_| field.op == jomini::text::Operator::Equal)
                        .and_then(|v| script::parse_modifier_value(&field.key, v));
                    if let Some((_, value)) = value {
                        if root.key == "num_of_marriages" {
                            rules.marriage_modifiers.insert(key, value);
                        } else if let ModifierValue::Permille(rate) = value {
                            rules.trade_refusal_permille = rate;
                        } else if let ModifierValue::Flat(amount) = value {
                            rules.occupation_exhaustion_per_percent = amount;
                        }
                    } else {
                        diagnostics.push(field.invalid(path.to_owned()));
                    }
                }
            }
        },
    );
}

pub(super) fn rules(
    defines: &crate::Defines,
    stack: &crate::content::ContentStack,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> Result<augustus_core::DiplomacyRules, Error> {
    use script::scaled_define_or;
    let mut rules = augustus_core::DiplomacyRules {
        peace: super::peace_rules::load(defines)?,
        covert: covert::load(defines, stack, diagnostics)?,
        ..Default::default()
    };
    load_relation_modifiers(stack, diagnostics, &mut rules);
    rules.dishonoured_alliance_days = defines
        .u32("NCountry", "DISHONOURED_ALLIANCE_DURATION")?
        .unwrap_or(rules.dishonoured_alliance_days);
    rules.normal_trust_equilibrium = scaled_define_or(
        defines,
        "NDiplomacy",
        "NORMAL_TRUST_EQUILIBRIUM",
        1,
        rules.normal_trust_equilibrium,
    )?;
    rules.rival_trust_equilibrium = scaled_define_or(
        defines,
        "NDiplomacy",
        "RIVAL_TRUST_EQUILIBRIUM",
        1,
        rules.rival_trust_equilibrium,
    )?;
    rules.subject_trust_equilibrium = scaled_define_or(
        defines,
        "NDiplomacy",
        "SUBJECT_TRUST_EQUILIBRIUM",
        1,
        rules.subject_trust_equilibrium,
    )?;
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
    rules.min_union_years = scaled_define_or(
        defines,
        "NDiplomacy",
        "INTEGRATE_UNION_MIN_YEARS",
        1,
        rules.min_union_years,
    )?;
    rules.annex_prestige_milli = scaled_define_or(
        defines,
        "NCountry",
        "ANNEX_OR_INTEGRATE_PRESTIGE",
        1000,
        rules.annex_prestige_milli,
    )?;
    rules.break_marriage_prestige_milli = scaled_define_or(
        defines,
        "NCountry",
        "BREAK_MARRIAGE_PRESTIGE_PENALTY",
        1000,
        rules.break_marriage_prestige_milli,
    )?;
    rules.break_marriage_stability = scaled_define_or(
        defines,
        "NCountry",
        "BREAK_MARRIAGE_STABILITY_PENALTY",
        1,
        rules.break_marriage_stability,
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

pub(super) fn envoy_speed(
    defines: &crate::Defines,
    section: &str,
    name: &str,
) -> Result<Option<NonZeroU32>, Error> {
    defines
        .money(section, name)?
        .map(|value| {
            value
                .checked_mul(Money::from(1000))
                .and_then(|n| u32::try_from(n).ok())
                .and_then(NonZeroU32::new)
                .ok_or_else(|| {
                    Error::invalid(
                        defines.source_path(section, name),
                        format!("{name} must be positive"),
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

#[allow(clippy::too_many_arguments)]
pub(super) fn apply<'a>(
    records: impl IntoIterator<Item = &'a OpeningRelation>,
    at: Date,
    landed: &BTreeSet<String>,
    subject_types: &BTreeMap<String, SubjectTypeRules>,
    subject_presentations: &BTreeMap<String, super::SubjectPresentation>,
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
    let mut relations: Vec<_> = records
        .into_iter()
        .filter(|r| {
            r.start <= at
                && r.end.is_none_or(|end| at < end)
                && landed.contains(&r.first)
                && landed.contains(&r.second)
        })
        .cloned()
        .collect();
    // For overlapping subject or league histories, keep the later declaration.
    relations.sort_by_key(|relation| relation.start);
    let mut tributaries = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut from_files: BTreeMap<String, Vec<DiplomaticTie>> = BTreeMap::new();
    for OpeningRelation {
        path,
        kind,
        first,
        second,
        start,
        end,
        subject_type,
        trade_league,
    } in relations.into_iter().rev()
    {
        if kind == "truce" {
            if let Some(end) = end {
                truces.push((first, second, super::game_date(end, &path)?));
            }
            continue;
        }
        if trade_league {
            if !diplomacy.add_opening_trade_league_member(&first, &second) {
                diagnostics.push(crate::ScriptDiagnostic::File {
                    path,
                    message: format!("conflicting trade league membership: {first} -> {second}"),
                });
            }
            continue;
        }
        let (key_first, key_second) =
            if matches!(kind.as_str(), "alliance" | "royal_marriage") && first > second {
                (&second, &first)
            } else {
                (&first, &second)
            };
        if !seen.insert((
            kind.clone(),
            subject_type.clone(),
            key_first.clone(),
            key_second.clone(),
        )) {
            continue;
        }
        let tributary = tributaries_enabled
            && kind == "dependency"
            && subject_type.as_deref() == Some("tributary_state");
        if tributary {
            tributaries.insert((first.clone(), second.clone()), path.clone());
        }
        let daimyo = kind == "vassal"
            && subject_types.contains_key("daimyo_vassal")
            && japanese_government(presentations.get(&first)) == Some("shogunate")
            && japanese_government(presentations.get(&second)) == Some("daimyo");
        let subject_id = match kind.as_str() {
            "vassal" if daimyo => Some("daimyo_vassal"),
            "vassal" | "march" => Some(kind.as_str()),
            "union" => Some("personal_union"),
            "dependency" => subject_type.as_deref(),
            direct if subject_types.contains_key(direct) => Some(direct),
            _ => None,
        }
        .filter(|id| !matches!(*id, "default" | "tributary_state"));
        let subject_rule = subject_id.and_then(|id| subject_types.get(id));
        let fallback_kind = subject_id.and_then(SubjectKind::from_script_name);
        if subject_rule.is_some() || fallback_kind.is_some() {
            if diplomacy.subject(&second).is_some() {
                continue;
            }
            let established_on = Some(super::game_date(start, &path)?);
            if let Some(rule) = subject_rule {
                diplomacy.add_subject_type_since(&first, &second, rule, established_on);
            } else if let Some((id, subject_kind)) = subject_id.zip(fallback_kind) {
                if id == subject_kind.script_id() {
                    diplomacy.add_subject_since(&first, &second, subject_kind, established_on);
                } else {
                    diplomacy.add_subject_type_since(
                        &first,
                        &second,
                        &SubjectTypeRules {
                            type_id: id.to_owned(),
                            kind: subject_kind,
                            takes_diplo_slot: subject_kind != SubjectKind::Colony,
                            ..SubjectTypeRules::default()
                        },
                        established_on,
                    );
                }
            }
            if diplomacy.subject(&second).is_none() {
                continue;
            }
        }
        match kind.as_str() {
            "military_access" => diplomacy.grant_military_access(&first, &second),
            "alliance" => diplomacy.add_alliance(&first, &second),
            "royal_marriage" => {
                diplomacy.add_historical_marriage(&first, &second, super::game_date(start, &path)?)
            }
            "guarantee" => diplomacy.add_guarantee(&first, &second),
            "historical_friend" => diplomacy.add_historical_friend(&first, &second),
            "historical_rival" => diplomacy.add_historical_rival(&first, &second),
            _ => {}
        }
        let (label_kind, label_type) = if daimyo
            || subject_rule.is_some()
                && !matches!(kind.as_str(), "vassal" | "march" | "union" | "dependency")
        {
            ("dependency", subject_id)
        } else {
            (kind.as_str(), subject_type.as_deref())
        };
        let (first_label, second_label) = labels(label_kind, label_type);
        let (mut first_icon, mut second_icon): (&str, &str) = icons(label_kind, label_type);
        if let Some(rule) = subject_id
            .or(tributary.then_some("tributary_state"))
            .and_then(|id| subject_presentations.get(id))
        {
            if !rule.diplomacy_overlord_sprite.is_empty() {
                first_icon = &rule.diplomacy_overlord_sprite;
            }
            if !rule.diplomacy_subject_sprite.is_empty() {
                second_icon = &rule.diplomacy_subject_sprite;
            }
        }
        let presentation_only_subject =
            kind == "dependency" && subject_rule.is_none() && fallback_kind.is_none() && !tributary;
        let allied_or_subject = matches!(
            label_kind,
            "alliance" | "vassal" | "march" | "union" | "dependency"
        );
        for (tag, other, label, icon, forward) in [
            (&first, &second, first_label, first_icon, true),
            (&second, &first, second_label, second_icon, false),
        ] {
            if !forward && matches!(kind.as_str(), "historical_friend" | "historical_rival") {
                continue;
            }
            from_files
                .entry(tag.clone())
                .or_default()
                .push(DiplomaticTie {
                    label,
                    icon: icon.to_owned(),
                    other: other.clone(),
                    allied_or_subject,
                    presentation_only_subject,
                    tooltip: relation_tip(names, label_kind, label_type, &first, &second, forward),
                });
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
    for (tag, presentation) in presentations.iter_mut() {
        if let Some(mut ties) = from_files.remove(tag) {
            ties.append(&mut presentation.diplomacy);
            presentation.diplomacy = ties;
        }
        if let Some(leader) = diplomacy.trade_league_leader(tag) {
            let label = if tag == leader {
                "LEADS_TRADE_LEAGUE"
            } else {
                "in_trade_league"
            };
            for other in diplomacy.trade_league_defenders(tag) {
                presentation.diplomacy.push(DiplomaticTie {
                    label: label.to_owned(),
                    icon: "GFX_diplomacy_tradeleague".to_owned(),
                    other: other.to_owned(),
                    allied_or_subject: false,
                    presentation_only_subject: false,
                    tooltip: names.get("SAME_TRADELEAGUE_AS").map(|text| {
                        let name = names.get(other).map_or(other, String::as_str);
                        let leader = names.get(leader).map_or(leader, String::as_str);
                        text.trim()
                            .replace("$NAME$", name)
                            .replace("$LEADER$", leader)
                    }),
                });
            }
        }
    }
    Ok((diplomacy, diagnostics))
}

pub(super) fn opening_relations(content: &ContentRoot) -> Result<Vec<OpeningRelation>, Error> {
    let files = match content.text_files("history/diplomacy") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(error),
    };
    let mut relations = Vec::new();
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
            let mut trade_league = false;
            for (key, operator, value) in object.fields() {
                let name = key.read_str();
                script::equal(&file, operator, &name)?;
                match name.as_ref() {
                    "first" => first = Some(text(&file, &value)?),
                    "second" => second = Some(text(&file, &value)?),
                    "start_date" => start = Some(date(&file, &value, "start_date")?),
                    "end_date" => end = Some(date(&file, &value, "end_date")?),
                    "subject_type" => subject_type = Some(text(&file, &value)?),
                    "trade_league" if kind == "alliance" => {
                        let value = text(&file, &value)?;
                        trade_league = match value.as_str() {
                            "1" | "yes" | "true" => true,
                            "0" | "no" | "false" => false,
                            _ => {
                                return Err(Error::invalid(
                                    &file.path,
                                    format!("invalid trade_league: {value}"),
                                ));
                            }
                        };
                    }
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
            // The interval includes its first date and excludes its last date.
            let Some(start) = start else {
                continue;
            };
            if first != second {
                relations.push(OpeningRelation {
                    path: file.path.clone(),
                    kind,
                    first,
                    second,
                    start,
                    end,
                    subject_type,
                    trade_league,
                });
            }
        }
    }
    Ok(relations)
}

fn japanese_government(presentation: Option<&CountryPresentation>) -> Option<&str> {
    presentation?
        .government_reforms
        .iter()
        .rev()
        .find_map(|reform| {
            let id = reform.strip_suffix("_legacy").unwrap_or(reform);
            matches!(id, "shogunate" | "daimyo" | "indep_daimyo").then_some(id)
        })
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
#[path = "../../tests/unit/world/diplomacy.rs"]
mod tests;
