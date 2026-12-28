// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::text_role::Role;
use augustus_core::query::{
    ActiveDisasterRow, DisasterCandidate, DisastersOverview, QueryRequest, QueryResponse,
};
use augustus_core::script::{ScopeContext, TriggerExpr};
use augustus_core::sync::SeatSyncTarget;
use augustus_core::{DisasterDef, LedgerPolicy};
use godot::builtin::vdict;

fn disaster_name(opening: &OpeningWorld, id: &str) -> String {
    crate::tooltip::english(opening, id)
        .unwrap_or(id)
        .to_owned()
}

fn disaster_desc(opening: &OpeningWorld, id: &str) -> String {
    crate::tooltip::english(opening, &format!("{id}_desc"))
        .unwrap_or("")
        .to_owned()
}

fn progress_percent(milli: u32) -> String {
    format!("{:.1}", f64::from(milli) / 1000.0)
}

fn monthly_percent(milli: i32) -> String {
    Role::compare(milli, 0, true, Role::Plain)
        .paint(format_args!("{:+}%", f64::from(milli) / 1000.0))
}

fn condition_text(
    scripts: Option<&super::script_views::Scripts<'_>>,
    scope: &ScopeContext,
    trigger: &TriggerExpr,
) -> String {
    scripts
        .map(|scripts| scripts.condition(scope, trigger))
        .unwrap_or_default()
}

fn contribution_rows(
    opening: &OpeningWorld,
    candidate: &DisasterCandidate,
    definition: &DisasterDef,
    scripts: Option<&super::script_views::Scripts<'_>>,
    scope: &ScopeContext,
) -> (Array<VarDictionary>, Vec<String>) {
    let rules = if candidate.can_start {
        &definition.progress
    } else {
        &definition.down_progress
    };
    let mut rows = Array::<VarDictionary>::new();
    let mut lines = Vec::new();
    for contribution in &candidate.contributions {
        let mut row = vdict! {
            "monthly_milli" => i64::from(contribution.monthly_milli),
        };
        let label = match contribution.rule_index {
            Some(index) => {
                row.set("rule_index", index as i64);
                rules
                    .get(index)
                    .map(|rule| condition_text(scripts, scope, &rule.trigger))
                    .unwrap_or_default()
            }
            None => {
                row.set("rule_index", &Variant::nil());
                crate::tooltip::english(opening, "AUG_MONTHLY_DECAY")
                    .unwrap_or("")
                    .to_owned()
            }
        };
        row.set("text", label.as_str());
        rows.push(&row);
        lines.push(format!(
            "{label}: {}",
            monthly_percent(contribution.monthly_milli)
        ));
    }
    (rows, lines)
}

fn candidate_tooltip(
    opening: &OpeningWorld,
    candidate: &DisasterCandidate,
    definition: Option<&DisasterDef>,
    modifier_texts: &[String],
    reason_lines: &[String],
    scripts: Option<&super::script_views::Scripts<'_>>,
    scope: &ScopeContext,
) -> String {
    let name = disaster_name(opening, &candidate.id);
    let progress = progress_percent(candidate.progress_milli);
    let change = monthly_percent(candidate.monthly_milli);
    let mut lines = vec![Role::Highlight.paint(name)];
    if let Some(text) =
        crate::error_text::render(opening, "DISASTER_PROGRESS_WHERE", &[("$VAL$", &progress)])
    {
        lines.push(text.trim_end().to_owned());
    }
    if candidate.monthly_milli != 0 || !reason_lines.is_empty() {
        let reason = if reason_lines.is_empty() {
            crate::tooltip::english(opening, "AUG_DISASTER_NO_MONTHLY")
                .unwrap_or("")
                .to_owned()
        } else {
            reason_lines.join("\n")
        };
        if let Some(text) = crate::error_text::render(
            opening,
            "DISASTER_PROGRESS_WHY",
            &[("$INC$", &change), ("$WHY$", &reason)],
        ) {
            lines.push(text.trim_end().to_owned());
        }
    }
    if !modifier_texts.is_empty() {
        if let Some(text) = crate::error_text::render(opening, "DISASTER_WILL_GIVE", &[]) {
            lines.push(text.trim_end().to_owned());
        }
        lines.extend(modifier_texts.iter().cloned());
    }
    if let Some(definition) = definition {
        for (key, trigger) in [
            ("DISASTER_START_WHEN", &definition.can_start),
            ("DISASTER_STOP_WHEN", &definition.can_stop),
            ("DISASTER_END_WHEN", &definition.can_end),
        ] {
            let when = condition_text(scripts, scope, trigger);
            if when.is_empty() {
                continue;
            }
            if let Some(text) = crate::error_text::render(opening, key, &[("$WHEN$", &when)]) {
                lines.push(text.trim_end().to_owned());
            }
        }
    }
    lines.join("\n")
}

fn active_tooltip(
    opening: &OpeningWorld,
    active: &ActiveDisasterRow,
    definition: Option<&DisasterDef>,
    modifier_texts: &[String],
    scripts: Option<&super::script_views::Scripts<'_>>,
    scope: &ScopeContext,
) -> String {
    let name = disaster_name(opening, &active.id);
    let desc = disaster_desc(opening, &active.id);
    let mut lines = Vec::new();
    if let Some(text) = crate::error_text::render(
        opening,
        "HAS_DISASTER",
        &[("$NAME|Y$", &Role::Highlight.paint(&name))],
    ) {
        lines.push(text.trim_end().to_owned());
    } else {
        lines.push(name);
    }
    if !desc.is_empty() {
        lines.push(desc);
    }
    if !modifier_texts.is_empty() {
        if let Some(text) = crate::error_text::render(opening, "DISASTER_GIVES", &[]) {
            lines.push(text.trim_end().to_owned());
        }
        lines.extend(modifier_texts.iter().cloned());
    }
    if let Some(definition) = definition {
        let when = condition_text(scripts, scope, &definition.can_end);
        if !when.is_empty()
            && let Some(text) =
                crate::error_text::render(opening, "DISASTER_END_WHEN", &[("$WHEN$", &when)])
        {
            lines.push(text.trim_end().to_owned());
        }
    }
    lines.join("\n")
}

fn overview_data(session: &AugustusSession) -> Option<DisastersOverview> {
    let opening = session.world.as_ref()?;
    let tag = session.player_country.as_deref()?;
    let date = session.world_date(opening);
    let data = if session.room.is_some() {
        match session.query(QueryRequest::DisastersOverview).as_deref() {
            Some(QueryResponse::DisastersOverview(data)) => data.clone(),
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
            &QueryRequest::DisastersOverview,
        ) {
            QueryResponse::DisastersOverview(data) => data,
            _ => return None,
        }
    };
    Some(data)
}

pub(super) fn alert_summary(opening: &OpeningWorld, tag: &str) -> (bool, Option<String>) {
    let world = opening.state();
    let state = world.disasters();
    let active = state.active.get(tag);
    let brewing: Vec<(&str, u32)> = state
        .progress
        .get(tag)
        .into_iter()
        .flat_map(|progress| progress.iter())
        .filter_map(|(id, &milli)| (milli > 0).then_some((id.as_str(), milli)))
        .collect();
    if active.is_none() && brewing.is_empty() {
        return (false, None);
    }
    let mut lines = Vec::new();
    if let Some(heading) = crate::tooltip::english(opening, "alert_incoming_disaster_instant") {
        lines.push(heading.to_owned());
    }
    if let Some(active) = active {
        let name = disaster_name(opening, &active.id);
        if let Some(text) = crate::error_text::render(
            opening,
            "HAS_DISASTER",
            &[("$NAME|Y$", &Role::Highlight.paint(&name))],
        ) {
            lines.push(text.trim_end().to_owned());
        } else {
            lines.push(name);
        }
    }
    for (id, milli) in brewing {
        let name = disaster_name(opening, id);
        let percent = progress_percent(milli);
        let where_text =
            crate::error_text::render(opening, "DISASTER_PROGRESS_WHERE", &[("$VAL$", &percent)])
                .unwrap_or_default();
        lines.push(format!("{name} — {}", where_text.trim_end()));
    }
    (true, Some(lines.join("\n")))
}

#[derive(Clone, Copy)]
pub(super) enum Read<'a> {
    Full,
    Progress,
    Tooltip(&'a str),
}

/// 进度条只读取名称和数值；悬停时才展开对应灾难的条件和修正说明。
pub(super) fn overview(session: &AugustusSession, read: Read<'_>) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let Some(tag) = session.player_country.as_deref() else {
        return VarDictionary::new();
    };
    let Some(data) = overview_data(session) else {
        if session.room.is_some() && session.player_country.is_some() {
            return vdict! {
                "loading" => true,
                "active" => &Variant::nil(),
                "candidates" => &Array::<VarDictionary>::new(),
            };
        }
        return VarDictionary::new();
    };
    let scripts = session.scripts();
    let scope = ScopeContext::country(tag);
    let definitions = &opening.state().disaster_rules().definitions;
    let definition = |id: &str| definitions.iter().find(|definition| definition.id == id);

    let active = data
        .active
        .as_ref()
        .filter(|a| !matches!(read, Read::Tooltip(id) if id != a.id))
        .map(|active| {
            if matches!(read, Read::Progress) {
                return vdict! {
                    "id" => active.id.as_str(),
                    "name" => disaster_name(opening, &active.id).as_str(),
                    "progress_milli" => 100_000i64,
                };
            }
            let definition = definition(&active.id);
            let modifiers = definition.map_or(&[][..], |definition| &definition.modifiers);
            let modifier_texts = super::ages::modifier_lines(opening, modifiers);
            let tooltip = active_tooltip(
                opening,
                active,
                definition,
                &modifier_texts,
                scripts.as_ref(),
                &scope,
            );
            if matches!(read, Read::Tooltip(_)) {
                return vdict! {"text" => tooltip.as_str(), "read_scope" => tag};
            }
            let mut row = vdict! {
                "id" => active.id.as_str(),
                "name" => disaster_name(opening, &active.id).as_str(),
                "desc" => disaster_desc(opening, &active.id).as_str(),
                "started_on" => active.started_on.to_string().as_str(),
                "can_end" => active.can_end,
                "progress_milli" => 100_000i64,
                "modifiers" => &super::ages::modifier_rows(opening, modifiers),
                "tooltip" => tooltip.as_str(),
            };
            row.set("active", true);
            row
        });
    if matches!(read, Read::Tooltip(_))
        && let Some(document) = active
    {
        return document;
    }

    let mut candidates = Array::<VarDictionary>::new();
    for candidate in &data.candidates {
        match read {
            Read::Progress => {
                candidates.push(&vdict! {
                    "id" => candidate.id.as_str(),
                    "name" => disaster_name(opening, &candidate.id).as_str(),
                    "progress_milli" => i64::from(candidate.progress_milli),
                });
                continue;
            }
            Read::Tooltip(id) if id != candidate.id => continue,
            _ => {}
        }
        let definition = definition(&candidate.id);
        let modifiers = definition.map_or(&[][..], |definition| &definition.modifiers);
        let modifier_texts = super::ages::modifier_lines(opening, modifiers);
        let (contributions, reason_lines) = definition.map_or_else(
            || (Array::<VarDictionary>::new(), Vec::new()),
            |definition| {
                contribution_rows(opening, candidate, definition, scripts.as_ref(), &scope)
            },
        );
        let tooltip = candidate_tooltip(
            opening,
            candidate,
            definition,
            &modifier_texts,
            &reason_lines,
            scripts.as_ref(),
            &scope,
        );
        if matches!(read, Read::Tooltip(_)) {
            return vdict! {"text" => tooltip.as_str(), "read_scope" => tag};
        }
        let mut row = vdict! {
            "id" => candidate.id.as_str(),
            "name" => disaster_name(opening, &candidate.id).as_str(),
            "desc" => disaster_desc(opening, &candidate.id).as_str(),
            "progress_milli" => i64::from(candidate.progress_milli),
            "can_start" => candidate.can_start,
            "can_stop" => candidate.can_stop,
            "monthly_milli" => i64::from(candidate.monthly_milli),
            "contributions" => &contributions,
            "modifiers" => &super::ages::modifier_rows(opening, modifiers),
            "tooltip" => tooltip.as_str(),
        };
        row.set("active", false);
        if let Some(definition) = definition {
            let start = condition_text(scripts.as_ref(), &scope, &definition.can_start);
            let stop = condition_text(scripts.as_ref(), &scope, &definition.can_stop);
            let end = condition_text(scripts.as_ref(), &scope, &definition.can_end);
            row.set("start_condition", start.as_str());
            row.set("stop_condition", stop.as_str());
            row.set("end_condition", end.as_str());
        }
        candidates.push(&row);
    }

    if matches!(read, Read::Tooltip(_)) {
        return VarDictionary::new();
    }
    let mut result = vdict! {
        "loading" => false,
        "candidates" => &candidates,
    };
    match active {
        Some(active) => result.set("active", &active),
        None => result.set("active", &Variant::nil()),
    }
    result
}
