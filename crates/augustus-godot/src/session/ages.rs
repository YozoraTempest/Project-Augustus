// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::query::{AgesOverview, QueryRequest, QueryResponse};
use augustus_core::sync::SeatSyncTarget;
use augustus_core::{LedgerPolicy, ModifierKey, ModifierValue, Money};
use godot::builtin::vdict;

fn script_key(key: ModifierKey) -> String {
    let name = format!("{key:?}");
    let mut key = String::new();
    for (index, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 {
                key.push('_');
            }
            key.push(ch.to_ascii_lowercase());
        } else {
            key.push(ch);
        }
    }
    key
}

pub(super) fn modifier_label(opening: &OpeningWorld, key: ModifierKey) -> String {
    if let Some(label_key) = crate::tooltip::modifier_key(key)
        && let Some(label) = crate::tooltip::english(opening, label_key)
    {
        return label.to_owned();
    }
    let fallback_key = format!("MODIFIER_{}", script_key(key).to_ascii_uppercase());
    if let Some(label) = crate::tooltip::english(opening, &fallback_key) {
        return label.to_owned();
    }
    script_key(key)
        .split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn modifier_text(opening: &OpeningWorld, key: ModifierKey, value: ModifierValue) -> String {
    let amount = match value {
        ModifierValue::Flat(value) => format!("{:+}", value.normalize()),
        ModifierValue::Permille(value) => format!("{:+}%", Money::new(value, 1).normalize()),
    };
    format!("{}: {amount}", modifier_label(opening, key))
}

pub(super) fn modifier_rows(
    opening: &OpeningWorld,
    modifiers: &[(ModifierKey, ModifierValue)],
) -> Array<VarDictionary> {
    modifiers
        .iter()
        .map(|&(key, value)| {
            let mut row = vdict! {
                "key" => script_key(key).as_str(),
                "text" => modifier_text(opening, key, value).as_str(),
            };
            match value {
                ModifierValue::Flat(amount) => row.set("flat", amount.to_string().as_str()),
                ModifierValue::Permille(amount) => row.set("permille", amount),
            }
            row
        })
        .collect()
}

pub(super) fn modifier_lines(
    opening: &OpeningWorld,
    modifiers: &[(ModifierKey, ModifierValue)],
) -> Vec<String> {
    modifiers
        .iter()
        .map(|&(key, value)| modifier_text(opening, key, value))
        .collect()
}

fn render(opening: &OpeningWorld, key: &str, fields: &[(&str, &str)]) -> Option<String> {
    crate::error_text::render(opening, key, fields)
}

fn overview_data(session: &AugustusSession) -> Option<(AgesOverview, bool)> {
    let opening = session.world.as_ref()?;
    let tag = session.player_country.as_deref()?;
    let date = session.world_date(opening);
    let data = if session.room.is_some() {
        match session.query(QueryRequest::AgesOverview).as_deref() {
            Some(QueryResponse::AgesOverview(data)) => data.clone(),
            Some(QueryResponse::Error(_)) | None => return None,
            _ => return None,
        }
    } else {
        let state = opening.state();
        match state.execute_query(
            &SeatSyncTarget::Country(tag.to_owned()),
            state.player_visibility(),
            LedgerPolicy::Standard,
            date,
            &QueryRequest::AgesOverview,
        ) {
            QueryResponse::AgesOverview(data) => data,
            _ => return None,
        }
    };
    let world = opening.state();
    let religious_conflicts = world
        .age_rules()
        .definitions
        .iter()
        .find(|age| age.id == data.current_age)
        .is_some_and(|age| age.religious_conflicts);
    Some((data, religious_conflicts))
}

fn splendor_tooltip(opening: &OpeningWorld, data: &AgesOverview) -> String {
    let mut lines = Vec::new();
    let total = data.monthly_splendor.total.to_string();
    if let Some(heading) = render(opening, "SPLENDOR_MONTHLY_GAIN", &[("$VAL$", &total)]) {
        lines.push(heading.trim_end().to_owned());
    }
    let base_label = crate::tooltip::english(opening, "base_values").unwrap_or("Base Value");
    let objective_label = crate::tooltip::english(opening, "num_objectives_fullfilled")
        .unwrap_or("Fulfilled Objectives");
    let modifier_label =
        crate::tooltip::english(opening, "AUG_SPLENDOR_MODIFIERS").unwrap_or("Modifiers");
    lines.push(format!("  {base_label}: {:+}", data.monthly_splendor.base));
    lines.push(format!(
        "  {objective_label}: {:+}",
        data.monthly_splendor.objectives
    ));
    lines.push(format!(
        "  {modifier_label}: {:+}",
        data.monthly_splendor.modifiers
    ));
    lines.join("\n")
}

fn golden_age_tooltip(opening: &OpeningWorld, data: &AgesOverview, effects: &str) -> String {
    let mut lines = Vec::new();
    if data.golden_age_until.is_some() {
        let until = data
            .golden_age_until
            .map(|date| date.to_string())
            .unwrap_or_default();
        if let Some(text) = render(
            opening,
            "WE_ARE_IN_A_GOLDEN_ERA",
            &[("$UNTIL|Y$", &until), ("$EFFECTS$", effects)],
        ) {
            lines.push(text);
        }
    } else if data.has_had_golden_age {
        if let Some(text) = render(opening, "ALREADY_GOLDEN_ERA", &[]) {
            lines.push(text.trim().to_owned());
        }
    } else if data.can_start_golden_age {
        let years = opening.state().age_rules().golden_era_years.to_string();
        if let Some(text) = render(
            opening,
            "GOLDEN_ERA_ENACT",
            &[("$YEARS|Y$", &years), ("$EFFECTS$", effects)],
        ) {
            lines.push(text);
        }
    } else {
        if let Some(error) = &data.golden_age_error
            && let Some(text) = Some(crate::error_text::project(error, &[]))
        {
            lines.push(text.trim().to_owned());
        }
        let years = opening.state().age_rules().golden_era_years.to_string();
        if let Some(text) = render(
            opening,
            "GOLDEN_ERA_ENACT",
            &[("$YEARS|Y$", &years), ("$EFFECTS$", effects)],
        ) {
            lines.push(text);
        }
    }
    lines.join("\n")
}

fn ability_tooltip(name: &str, modifiers: &[String], error_text: Option<&str>) -> String {
    let mut lines = vec![name.to_owned()];
    lines.extend(modifiers.iter().cloned());
    if let Some(error) = error_text {
        lines.push(error.to_owned());
    }
    lines.join("\n")
}

fn authority(opening: &OpeningWorld, data: &AgesOverview, result: &mut VarDictionary) {
    use crate::tooltip::{english, label, points_milli};

    let (kind, key, value, maximum, description) =
        if let Some((value, cap)) = data.revolutionary_zeal {
            (
                "revolutionary_zeal",
                "COUNTRY_REVOLUTIONARY_ZEAL_MODIFIER",
                i64::from(value.0),
                i64::from(cap.0),
                "MAX_REVOLUTIONARY_ZEAL_DELAYED",
            )
        } else if data.absolutism_active {
            (
                "absolutism",
                "LEDGER_GOVERNMENT_ABSOLUTISM",
                i64::from(data.absolutism_milli),
                i64::from(data.max_absolutism) * 1000,
                "ABSOLUTISM_IMPACT_TT",
            )
        } else {
            return;
        };
    let text = format!(
        "{}: {} / {}",
        label(opening, key),
        points_milli(value),
        points_milli(maximum)
    );
    result.set("authority", kind);
    result.set("value", value as f64 / 1000.0);
    result.set("maximum", maximum as f64 / 1000.0);
    result.set("authority_text", text.as_str());
    let tip = match english(opening, description) {
        Some(detail) => format!("{text}\n{detail}"),
        None => text,
    };
    result.set("authority_tooltip", tip.as_str());
}

pub(super) fn overview(session: &AugustusSession) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let Some((data, religious_conflicts)) = overview_data(session) else {
        if session.room.is_some() && session.player_country.is_some() {
            return vdict! {
                "loading" => true,
                "objectives" => &Array::<VarDictionary>::new(),
                "abilities" => &Array::<VarDictionary>::new(),
            };
        }
        return VarDictionary::new();
    };
    let rules = opening.state().age_rules();
    let golden_lines = modifier_lines(opening, &rules.golden_era_modifiers);
    let golden_effects = golden_lines.join("\n");
    let current_age_label =
        crate::tooltip::english(opening, &data.current_age).unwrap_or(data.current_age.as_str());
    let description_key = format!("{}_desc", data.current_age);
    let current_age_desc = crate::tooltip::english(opening, &description_key).unwrap_or("");

    let mut objectives = Array::<VarDictionary>::new();
    for objective in &data.objectives {
        let name_key = objective.id.as_str();
        let desc_key = format!("{}_desc", objective.id);
        let name = crate::tooltip::english(opening, name_key).unwrap_or(name_key);
        let desc = crate::tooltip::english(opening, &desc_key).unwrap_or("");
        let mut row = vdict! {
            "id" => objective.id.as_str(),
            "allowed" => objective.allowed,
            "completed" => objective.completed,
            "progress_current" => objective.progress_current,
            "progress_required" => objective.progress_required,
            "name" => name,
            "desc" => desc,
        };
        let tooltip = if desc.is_empty() {
            name.to_owned()
        } else {
            format!("{name}\n{desc}")
        };
        row.set("tooltip", tooltip.as_str());
        objectives.push(&row);
    }

    let mut abilities = Array::<VarDictionary>::new();
    for ability in &data.abilities {
        let name = crate::tooltip::english(opening, &ability.id)
            .unwrap_or(ability.id.as_str())
            .to_owned();
        let modifiers = modifier_rows(opening, &ability.modifiers);
        let modifier_texts = modifier_lines(opening, &ability.modifiers);
        let error_text = ability
            .error
            .as_deref()
            .map(|code| crate::error_text::project(code, &[]));
        let tooltip = ability_tooltip(&name, &modifier_texts, error_text.as_deref());
        let mut row = vdict! {
            "id" => ability.id.as_str(),
            "name" => name.as_str(),
            "unlocked" => ability.unlocked,
            "can_unlock" => ability.can_unlock,
            "modifiers" => &modifiers,
            "tooltip" => tooltip.as_str(),
        };
        crate::info::text(&mut row, "error", ability.error.as_deref());
        crate::info::text(&mut row, "error_text", error_text.as_deref());
        abilities.push(&row);
    }

    let mut monthly_splendor = vdict! {
        "base" => i64::from(data.monthly_splendor.base),
        "objectives" => i64::from(data.monthly_splendor.objectives),
        "modifiers" => i64::from(data.monthly_splendor.modifiers),
        "total" => i64::from(data.monthly_splendor.total),
    };
    monthly_splendor.set("tooltip", splendor_tooltip(opening, &data).as_str());
    let golden_age_tooltip = golden_age_tooltip(opening, &data, &golden_effects);
    let golden_age_error_text = data
        .golden_age_error
        .as_deref()
        .map(|code| crate::error_text::project(code, &[]));
    let transition_started = data.transition_started_on.map(|date| date.to_string());
    let golden_age_until = data.golden_age_until.map(|date| date.to_string());

    let mut result = vdict! {
        "loading" => false,
        "current_age" => data.current_age.as_str(),
        "current_age_name" => current_age_label,
        "current_age_desc" => current_age_desc,
        "absolutism_active" => data.absolutism_active,
        "absolutism_milli" => i64::from(data.absolutism_milli),
        "max_absolutism" => i64::from(data.max_absolutism),
        "splendor" => i64::from(data.splendor),
        "monthly_splendor" => &monthly_splendor,
        "has_had_golden_age" => data.has_had_golden_age,
        "can_start_golden_age" => data.can_start_golden_age,
        "golden_age_years" => i64::from(rules.golden_era_years),
        "golden_age_modifiers" => &modifier_rows(opening, &rules.golden_era_modifiers),
        "golden_age_tooltip" => golden_age_tooltip.as_str(),
        "ability_cost" => i64::from(data.ability_cost),
        "objectives" => &objectives,
        "abilities" => &abilities,
        "religious_conflicts" => religious_conflicts,
    };
    authority(opening, &data, &mut result);
    crate::info::text(
        &mut result,
        "transition_started_on",
        transition_started.as_deref(),
    );
    crate::info::number(
        &mut result,
        "remaining_months",
        data.remaining_months.map(u64::from),
    );
    crate::info::text(&mut result, "golden_age_until", golden_age_until.as_deref());
    crate::info::text(
        &mut result,
        "golden_age_error",
        data.golden_age_error.as_deref(),
    );
    crate::info::text(
        &mut result,
        "golden_age_error_text",
        golden_age_error_text.as_deref(),
    );
    result
}
