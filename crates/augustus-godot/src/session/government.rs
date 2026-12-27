// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::text_role::Role;
use augustus_core::query::{
    GovernmentOverview, GovernmentReformView, GovernmentSummary, GovernmentTierView, QueryRequest,
    QueryResponse,
};
use augustus_core::sync::SeatSyncTarget;
use augustus_core::{
    GameDate, GovernmentRankQuote, GovernmentReformAction, GovernmentReformBlock as Block,
    LedgerPolicy, ModifierKey, ModifierValue, Money,
};
use augustus_eu4::interface::eu4_adapter::{
    government_type_icon_frame, government_type_icon_frame_source,
};
use augustus_eu4::world::OpeningWorld;
use serde_json::{Map, Value, json};

fn localized(opening: &OpeningWorld, key: &str) -> Option<String> {
    crate::tooltip::english(opening, key).map(str::to_owned)
}

fn humanize(id: &str) -> String {
    id.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn script_key(key: ModifierKey) -> String {
    use ModifierKey::*;
    match key {
        YearlyLegitimacy => "legitimacy".into(),
        YearlyPrestige => "prestige".into(),
        YearlyDevotion => "devotion".into(),
        YearlyRepublicanTradition => "republican_tradition".into(),
        YearlyHordeUnity => "horde_unity".into(),
        YearlyMeritocracy => "meritocracy".into(),
        MonthlyMandate => "imperial_mandate".into(),
        _ => serde_json::to_value(key)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default(),
    }
}

fn government_type_name(opening: &OpeningWorld, kind: &str) -> String {
    let key = format!("{kind}_name");
    localized(opening, &key)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| humanize(kind))
}

fn government_frame(kind: Option<&str>) -> (u8, &'static str) {
    match kind {
        Some(kind) => match government_type_icon_frame(kind) {
            Some(frame) => (frame, government_type_icon_frame_source(kind)),
            None => (1, "default"),
        },
        None => (1, "default"),
    }
}

fn action_kind(action: Option<GovernmentReformAction>) -> &'static str {
    match action {
        Some(GovernmentReformAction::Select) => "select",
        Some(GovernmentReformAction::Replace) => "replace",
        Some(GovernmentReformAction::Advance) => "advance",
        Some(GovernmentReformAction::AlreadySelected) => "already_selected",
        None => "",
    }
}

fn benefits_text(opening: &OpeningWorld, view: &GovernmentReformView) -> String {
    let mut lines: Vec<String> = view
        .modifiers
        .iter()
        .map(|&(key, value)| modifier_display_line(opening, key, value))
        .collect();
    if (view.conditional_effects_unknown
        || !view.unsupported_modifiers.is_empty()
        || !view.unsupported_abilities.is_empty())
        && let Some(note) = localized(opening, "AUG_GOV_LIMITED_EFFECTS")
    {
        lines.push(note);
    }
    lines.join("\n")
}

fn modifier_amount(key: ModifierKey, amount: ModifierValue) -> String {
    let (value, unit) = match (key, amount) {
        (ModifierKey::ReducedLibertyDesire, ModifierValue::Flat(value)) => (-value, "%"),
        (_, ModifierValue::Flat(value)) => (value, ""),
        (_, ModifierValue::Permille(value)) => (Money::new(value, 1), "%"),
    };
    let lower = key.lower_is_better() || key == ModifierKey::ReducedLibertyDesire;
    Role::compare(value, Money::ZERO, lower, Role::Highlight)
        .paint(format_args!("{:+}{unit}", value.normalize()))
}

fn modifier_display_line(opening: &OpeningWorld, key: ModifierKey, value: ModifierValue) -> String {
    format!(
        "{}: {}",
        super::ages::modifier_label(opening, key),
        modifier_amount(key, value)
    )
}

fn confirm_text(
    opening: &OpeningWorld,
    view: &GovernmentReformView,
    name: &str,
    cost: &str,
    benefits: &str,
) -> (String, String) {
    let title = localized(opening, "REFORM_CONFIRM_TITLE")
        .or_else(|| localized(opening, "AUG_GOV_CONFIRM_TITLE"))
        .unwrap_or_default();
    let fields: Vec<(&str, &str)> = match view.action_kind {
        Some(GovernmentReformAction::Select) => {
            vec![("REFORM", name), ("BENEFITS", benefits)]
        }
        Some(GovernmentReformAction::Replace) => vec![
            ("REFORM", name),
            ("COST", cost),
            ("BENEFITS", benefits),
            ("POTENTIAL", ""),
        ],
        Some(GovernmentReformAction::Advance) => {
            vec![("REFORM", name), ("COST", cost), ("BENEFITS", benefits)]
        }
        _ => return (title, String::new()),
    };
    let key = match view.action_kind {
        Some(GovernmentReformAction::Select) => "VACANT_REFORM_CONFIRM_DESC",
        Some(GovernmentReformAction::Replace) => "CHANGE_REFORM_CONFIRM_DESC",
        Some(GovernmentReformAction::Advance) => "ENACT_REFORM_CONFIRM_DESC",
        _ => "",
    };
    let body = crate::tooltip::eu4_text(opening, key, &fields)
        .or_else(|| crate::tooltip::eu4_text(opening, "AUG_GOV_CONFIRM_BODY", &fields))
        .unwrap_or_default();
    (title, body)
}

fn disabled_reason(opening: &OpeningWorld, code: &str) -> String {
    let key = match code {
        "government.insufficient_progress" => "ENACT_REFORM_NOT_ENOUGH_PROGRESS",
        "government.previous_tier_required" => "ENACT_PREVIOUS_LEVEL_BEFORE",
        "government.locked" => "REFORM_LEVEL_LOCKED_DESC",
        "government.not_allowed" => "NO_MANUAL_CHANGE",
        _ => return crate::error_text::government_error(code),
    };
    localized(opening, key).unwrap_or_else(|| crate::error_text::government_error(code))
}

fn enrich_reform(
    opening: &OpeningWorld,
    object: &mut Map<String, Value>,
    view: &GovernmentReformView,
) {
    let id = view.id.as_str();
    let name_key = view.name_key.as_deref().unwrap_or(id);
    let name = localized(opening, name_key)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| humanize(name_key));
    let desc_key = format!("{id}_desc");
    let raw_desc = opening.loaded_text(&desc_key).map(str::to_owned);
    let desc_missing = raw_desc.is_none();
    let desc = raw_desc
        .or_else(|| localized(opening, &desc_key))
        .or_else(|| localized(opening, "AUG_GOV_REFORM_NO_DESC"))
        .unwrap_or_default();
    let icon_sprite = view
        .icon_key
        .as_deref()
        .filter(|key| !key.trim().is_empty())
        .map(|key| format!("government_reform_{key}"))
        .unwrap_or_default();
    let disabled_reason_text = view
        .disabled_reason_code
        .as_deref()
        .map(|code| disabled_reason(opening, code))
        .unwrap_or_default();
    let cost_text = view
        .cost_milli
        .map(crate::tooltip::points_milli)
        .unwrap_or_default();
    let balance_text = crate::tooltip::points_milli(view.balance_milli.max(0));
    let benefits = benefits_text(opening, view);
    let (confirm_title, confirm_body) = confirm_text(opening, view, &name, &cost_text, &benefits);
    let modifier_rows: Vec<Value> = view
        .modifiers
        .iter()
        .map(|&(key, value)| {
            json!({
                "key": script_key(key),
                "name": super::ages::modifier_label(opening, key),
                "text": modifier_display_line(opening, key, value),
                "value_text": modifier_amount(key, value),
            })
        })
        .collect();
    let mut tip_parts = vec![name.clone()];
    if !desc.is_empty() {
        tip_parts.push(desc.clone());
    }
    if view.selected {
        if let Some(current) = localized(opening, "CURRENT_REFORM") {
            tip_parts.push(current);
        }
        if view.lock_level_when_selected == Some(true) {
            tip_parts.push(crate::error_text::government_error("government.locked"));
        }
        if !benefits.is_empty() {
            tip_parts.push(benefits.clone());
        }
    } else {
        if !disabled_reason_text.is_empty() {
            tip_parts.push(disabled_reason_text.clone());
        }
        let action = match view.action_kind {
            Some(GovernmentReformAction::Select) => "VACANT_REFORM_DESC",
            Some(GovernmentReformAction::Replace) => "CHANGE_REFORM_DESC",
            Some(GovernmentReformAction::Advance) => "ENACT_REFORM_DESC",
            _ => "",
        };
        let fields = [
            ("REFORM", name.as_str()),
            ("COST", cost_text.as_str()),
            ("BENEFITS", benefits.as_str()),
        ];
        if view.cost_milli.is_some()
            && let Some(text) = crate::tooltip::eu4_text(opening, action, &fields)
        {
            tip_parts.push(text);
        } else if !benefits.is_empty() {
            tip_parts.push(benefits.clone());
        }
        if view.lock_level_when_selected == Some(true)
            && let Some(warning) = localized(opening, "REFORM_WONT_BE_ABLE_TO_SWITCH_OUT")
        {
            tip_parts.push(warning);
        }
    }
    let tooltip = tip_parts.join("\n");
    object.insert(
        "action_kind_label".to_owned(),
        json!(action_kind(view.action_kind)),
    );
    object.insert("name".to_owned(), json!(name));
    object.insert("desc".to_owned(), json!(desc));
    object.insert("desc_missing".to_owned(), json!(desc_missing));
    object.insert("icon_sprite".to_owned(), json!(icon_sprite));
    object.insert(
        "icon_key_missing".to_owned(),
        json!(
            view.icon_key
                .as_deref()
                .is_none_or(|key| key.trim().is_empty())
        ),
    );
    object.insert(
        "disabled_reason_text".to_owned(),
        json!(disabled_reason_text),
    );
    object.insert("cost_text".to_owned(), json!(cost_text));
    object.insert("balance_text".to_owned(), json!(balance_text));
    object.insert("benefits_text".to_owned(), json!(benefits));
    object.insert("modifier_rows".to_owned(), json!(modifier_rows));
    object.insert("confirm_title".to_owned(), json!(confirm_title));
    object.insert("confirm_body".to_owned(), json!(confirm_body));
    object.insert("tooltip".to_owned(), json!(tooltip));
}

fn tier_title(opening: &OpeningWorld, tier: &GovernmentTierView) -> (String, String) {
    let name = localized(opening, &tier.tier_key)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| humanize(&tier.tier_key));
    let level = (tier.tier_index + 1).to_string();
    let title = crate::tooltip::eu4_text(
        opening,
        "REFORM_LEVEL_TITLE",
        &[("LEVEL", &level), ("NAME", &name)],
    )
    .or_else(|| {
        crate::tooltip::eu4_text(
            opening,
            "AUG_GOV_TIER_TITLE",
            &[("LEVEL", &level), ("NAME", &name)],
        )
    })
    .unwrap_or_default();
    (name, title)
}

fn tier_available(tier: &GovernmentTierView) -> bool {
    tier.selected.is_none() && tier.visible_reforms.iter().any(|item| item.can_select)
}

fn enrich_tier(
    opening: &OpeningWorld,
    object: &mut Map<String, Value>,
    tier: &GovernmentTierView,
    next: Option<usize>,
    progress: &str,
) {
    let (name, title) = tier_title(opening, tier);
    let mut lock_reason_text = tier
        .lock_reason_code
        .as_deref()
        .map(|code| disabled_reason(opening, code))
        .unwrap_or_default();
    if tier.selected.is_none() {
        let available = tier_available(tier);
        let status = if available {
            "REFORM_UPGRADES_AVAILABLE"
        } else {
            "REFORM_LEVEL_LOCKED"
        };
        let description = if available {
            localized(opening, "REFORM_UPGRADES_AVAILABLE_DESC")
        } else if next.is_some_and(|index| index < tier.tier_index) {
            localized(opening, "REFORM_LEVEL_NEEDS_PREVIOUS_DESC")
        } else if tier.visible_reforms.iter().any(|item| {
            item.disabled_reason_code.as_deref() == Some("government.insufficient_progress")
        }) {
            localized(opening, "ENACT_REFORM_NOT_ENOUGH_PROGRESS")
        } else {
            localized(opening, "REFORM_LEVEL_LOCKED_DESC")
        }
        .unwrap_or_default();
        if !available {
            lock_reason_text.clone_from(&description);
            if next == Some(tier.tier_index) && !progress.is_empty() {
                lock_reason_text.push('\n');
                lock_reason_text.push_str(progress);
            }
        }
        object.insert(
            "status_title".to_owned(),
            json!(localized(opening, status).unwrap_or_default()),
        );
        object.insert("status_description".to_owned(), json!(description));
    }
    object.insert("title".to_owned(), json!(name));
    object.insert("display_title".to_owned(), json!(title));
    object.insert("lock_reason_text".to_owned(), json!(lock_reason_text));
    if let Some(Value::Array(items)) = object.get_mut("visible_reforms") {
        for (item, view) in items.iter_mut().zip(tier.visible_reforms.iter()) {
            if let Some(map) = item.as_object_mut() {
                enrich_reform(opening, map, view);
            }
        }
    }
    if let Some(Value::Object(map)) = object.get_mut("selected")
        && let Some(view) = tier.selected.as_ref()
    {
        enrich_reform(opening, map, view);
    }
}

fn reform_date(opening: &OpeningWorld, date: GameDate) -> String {
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let month = months[usize::from(date.month() - 1)];
    crate::tooltip::eu4_text(
        opening,
        "LONG_EU3_DATE_STRING",
        &[
            ("DD", &date.day().to_string()),
            ("MONTH", crate::tooltip::label(opening, month)),
            ("YYYY", &date.year().to_string()),
        ],
    )
    .unwrap_or_else(|| date.to_string())
}

fn next_tier_text(
    opening: &OpeningWorld,
    tier_key: Option<&str>,
    expected: Option<&str>,
) -> (String, String) {
    let Some(key) = tier_key else {
        let text = localized(opening, "NO_MORE_UPGRADES")
            .or_else(|| localized(opening, "AUG_GOV_NO_MORE_TIERS"))
            .unwrap_or_default();
        let tip = localized(opening, "NO_MORE_UPGRADES_TOOLTIP").unwrap_or_default();
        return (text, tip);
    };
    let next = localized(opening, key)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| humanize(key));
    let fields = [("NEXT", expected.unwrap_or(&next))];
    let text = crate::tooltip::eu4_text(opening, "NEXT_UPGRADE_AVAILABLE", &fields)
        .or_else(|| crate::tooltip::eu4_text(opening, "AUG_GOV_NEXT_TIER", &fields))
        .unwrap_or_default();
    let tip = crate::tooltip::eu4_text(
        opening,
        "NEXT_UPGRADE_AVAILABLE_TOOLTIP",
        &[("NEXT", &next)],
    )
    .unwrap_or_default();
    (text, tip)
}

fn upgrades_available_text(opening: &OpeningWorld, count: usize) -> (String, String) {
    let count = count.to_string();
    let text = crate::tooltip::eu4_text(
        opening,
        "N_REFORM_UPGRADES_AVAILABLE",
        &[("UPGRADES", &count)],
    )
    .or_else(|| localized(opening, "REFORM_UPGRADES_AVAILABLE"))
    .or_else(|| {
        crate::tooltip::eu4_text(
            opening,
            "AUG_GOV_UPGRADES_AVAILABLE",
            &[("UPGRADES", &count)],
        )
    })
    .unwrap_or_default();
    let tip = crate::tooltip::eu4_text(
        opening,
        "N_REFORM_UPGRADES_AVAILABLE_TOOLTIP",
        &[("UPGRADES", &count)],
    )
    .or_else(|| localized(opening, "REFORM_UPGRADES_AVAILABLE_DESC"))
    .unwrap_or_default();
    (text, tip)
}

fn rank_action(
    opening: &OpeningWorld,
    level: u8,
    quote: Option<&GovernmentRankQuote>,
    block: Option<Block>,
) -> Value {
    use crate::tooltip::{eu4_text, points_milli};

    let name =
        |rank: u8| localized(opening, &format!("RANK_{rank}")).unwrap_or_else(|| rank.to_string());
    let current = name(level);
    let title = localized(opening, "UPGRADE_GOV_RANK")
        .or_else(|| localized(opening, "GOV_RANK"))
        .unwrap_or_default();
    let mut lines = vec![
        eu4_text(opening, "CURRENT_GOVERNMENT_RANK_US", &[("RANK", &current)]).unwrap_or(current),
    ];
    let mut action = json!({"title": title});
    let reason = block.or_else(|| quote.and_then(|q| q.reason));
    let restriction = match reason {
        Some(Block::RankMaximum) => localized(opening, "CANNOT_UPGRADE_RANK_MAX_RANK"),
        Some(Block::RankFixed) => localized(opening, "CANNOT_UPGRADE_RANK_DISALLOWED_BY_REFORMS"),
        Some(Block::RankHre) => localized(opening, "CANNOT_UPGRADE_RANK_HRE"),
        Some(Block::RankHreElector) => localized(opening, "CANNOT_UPGRADE_RANK_HRE_ELECTOR"),
        Some(Block::RankSubject) => quote
            .and_then(|q| q.subject_type.as_deref())
            .and_then(|id| localized(opening, &format!("{id}_title")))
            .and_then(|subject| {
                eu4_text(
                    opening,
                    "CANNOT_UPGRADE_RANK_SUBJECT",
                    &[("SUBJECTTYPE", &subject)],
                )
            })
            .or_else(|| localized(opening, "SUBJECT")),
        Some(Block::RankUndefined) => localized(opening, "CANNOT_UPGRADE_RANK_FIXED_RANK_GENERIC"),
        Some(Block::RankDevelopment | Block::RankPrestige) | None => None,
        Some(other) => Some(disabled_reason(opening, other.error_code())),
    };
    if let Some(text) = restriction {
        lines.push(text.trim_end().to_owned());
    }
    if let Some(q) = quote.filter(|q| q.current_rank == level) {
        let next = Role::Highlight.paint(name(q.next_rank));
        let target = format!("{title}: {next}");
        if reason.is_none() {
            let prompt = eu4_text(
                opening,
                "SET_GOVERNMENT_RANK",
                &[("WHO", &opening.display_name(&q.country)), ("RANK", &next)],
            )
            .unwrap_or_else(|| target.clone());
            let mut confirmation = vec![prompt];
            lines.push(
                localized(opening, "UPGRADE_GOVERNMENT")
                    .map(|label| format!("{label} {next}"))
                    .unwrap_or(target),
            );
            if q.prestige_gain_milli != 0
                && let Some(gain) = eu4_text(
                    opening,
                    "UPGRADE_GOVERNMENT_PRESTIGE",
                    &[("AMT", &points_milli(q.prestige_gain_milli.into()))],
                )
            {
                lines.push(gain.clone());
                confirmation.push(gain);
            }
            action["confirm"] = json!(confirmation.join("\n"));
            action["expected"] = json!(q);
        } else {
            lines.push(target);
        }
        for (key, current, minimum, met) in [
            (
                "development",
                q.development.to_string(),
                q.min_development.to_string(),
                q.development >= q.min_development,
            ),
            (
                "prestige",
                points_milli(q.prestige_milli.into()),
                points_milli(q.min_prestige_milli.into()),
                q.prestige_milli >= q.min_prestige_milli,
            ),
        ] {
            if !met
                && let Some(text) = eu4_text(
                    opening,
                    &format!("CANNOT_UPGRADE_RANK_NEED_{}", key.to_ascii_uppercase()),
                    &[("AMT", &minimum), ("CUR", &current)],
                )
            {
                lines.push(text.trim_end().to_owned());
            } else if let Some(label) = localized(opening, key) {
                let amount = Role::status(met).paint(current);
                lines.push(format!("{label}: {amount} / {minimum}"));
            }
        }
    }
    if let Some(description) = localized(opening, "ND_GOVERNMENT_RANK_DESC") {
        lines.push(description);
    }
    action["tip"] = json!(lines.join("\n"));
    action
}

fn summary_like(
    opening: &OpeningWorld,
    rank_name: Option<&str>,
    kind: Option<&str>,
    balance_milli: i64,
    next_cost_milli: Option<i64>,
    expected_date: Option<&str>,
    has_next_tier: bool,
) -> Map<String, Value> {
    let type_name = kind
        .map(|kind| government_type_name(opening, kind))
        .unwrap_or_default();
    let (frame, frame_source) = government_frame(kind);
    let progress_label = crate::tooltip::government_progress_label(balance_milli, next_cost_milli);
    let progress_tooltip = crate::tooltip::government_progress_tooltip(
        opening,
        balance_milli,
        next_cost_milli,
        expected_date,
        has_next_tier,
    );
    let mut map = Map::new();
    map.insert("government_type_name".to_owned(), json!(type_name));
    map.insert("government_type_icon_frame".to_owned(), json!(frame));
    map.insert(
        "government_type_icon_frame_source".to_owned(),
        json!(frame_source),
    );
    map.insert("rank_name".to_owned(), json!(rank_name.unwrap_or_default()));
    map.insert("progress_label".to_owned(), json!(progress_label));
    map.insert("progress_tooltip".to_owned(), json!(progress_tooltip));
    map.insert(
        "expand_admin_tooltip".to_owned(),
        json!(localized(opening, "EXPAND_ADMINISTRATION").unwrap_or_default()),
    );
    map
}

fn enrich_summary(
    opening: &OpeningWorld,
    tag: &str,
    date: GameDate,
    data: &GovernmentSummary,
) -> Map<String, Value> {
    let mut root = match serde_json::to_value(data) {
        Ok(Value::Object(map)) => map,
        _ => return Map::new(),
    };
    let expected = data
        .next_cost_expected_date
        .map(|day| reform_date(opening, day));
    let mut extra = summary_like(
        opening,
        opening
            .government_name_key(tag, date)
            .and_then(|key| opening.loaded_text(key)),
        data.government_kind.as_deref(),
        data.reform_progress_milli.max(0),
        data.next_cost_milli,
        expected.as_deref(),
        data.next_tier.is_some(),
    );
    let (next_text, next_tip) = next_tier_text(
        opening,
        data.next_tier.as_ref().map(|quote| quote.tier_key.as_str()),
        expected.as_deref(),
    );
    extra.insert("upgrades_next_text".to_owned(), json!(next_text));
    extra.insert("upgrades_next_tooltip".to_owned(), json!(next_tip));
    let mut tooltip_lines = Vec::new();
    if let Some(heading) = localized(opening, "GOTO_GOVERNMENT_REFORM_VIEW")
        .or_else(|| localized(opening, "AUG_GOV_TITLE"))
    {
        tooltip_lines.push(heading);
    }
    if let Some(desc) = localized(opening, "GOTO_GOVERNMENT_REFORM_VIEW_DESC")
        .or_else(|| localized(opening, "AUG_GOV_DESC"))
    {
        tooltip_lines.push(desc);
    }
    if let Some(tooltip) = extra.get("progress_tooltip").and_then(Value::as_str)
        && !tooltip.is_empty()
    {
        tooltip_lines.push(tooltip.to_owned());
    }
    extra.insert("tooltip".to_owned(), json!(tooltip_lines.join("\n")));
    root.extend(extra);
    root
}

fn enrich_overview(
    opening: &OpeningWorld,
    tag: &str,
    date: GameDate,
    data: &GovernmentOverview,
) -> Map<String, Value> {
    let mut root = match serde_json::to_value(data) {
        Ok(Value::Object(map)) => map,
        _ => return Map::new(),
    };
    let kind = data.government_kind.as_deref();
    let expected = data
        .next_cost_expected_date
        .map(|day| reform_date(opening, day));
    let balance = data.reform_progress_milli.max(0);
    let mut extra = summary_like(
        opening,
        opening
            .government_name_key(tag, date)
            .and_then(|key| opening.loaded_text(key)),
        kind,
        balance,
        data.next_cost_milli,
        expected.as_deref(),
        data.next_tier.is_some(),
    );
    let type_name = extra
        .get("government_type_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let selected_name = data
        .tiers
        .iter()
        .find_map(|tier| tier.selected.as_ref())
        .map(|selected| {
            let key = selected.name_key.as_deref().unwrap_or(selected.id.as_str());
            localized(opening, key)
                .filter(|text| !text.trim().is_empty())
                .unwrap_or_else(|| humanize(key))
        })
        .unwrap_or_default();
    let government_name = if selected_name.is_empty() {
        type_name
    } else {
        selected_name
    };
    let available_count = data
        .tiers
        .iter()
        .filter(|tier| tier_available(tier))
        .count();
    let (available_text, available_tip) = upgrades_available_text(opening, available_count);
    let (next_text, next_tip) = next_tier_text(
        opening,
        data.next_tier.as_ref().map(|quote| quote.tier_key.as_str()),
        expected.as_deref(),
    );
    extra.insert("government_name".to_owned(), json!(government_name));
    extra.insert("available_count".to_owned(), json!(available_count));
    extra.insert("upgrades_available_text".to_owned(), json!(available_text));
    extra.insert(
        "upgrades_available_tooltip".to_owned(),
        json!(available_tip),
    );
    extra.insert("upgrades_next_text".to_owned(), json!(next_text));
    extra.insert("upgrades_next_tooltip".to_owned(), json!(next_tip));
    let progress = extra
        .get("progress_tooltip")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if let Some(Value::Array(items)) = root.get_mut("tiers") {
        for (item, tier) in items.iter_mut().zip(data.tiers.iter()) {
            if let Some(map) = item.as_object_mut() {
                enrich_tier(opening, map, tier, data.current_tier, progress);
            }
        }
    }
    root.extend(extra);
    root
}

fn overview_data(session: &AugustusSession) -> Option<GovernmentOverview> {
    let opening = session.world.as_ref()?;
    let tag = session.player_country.as_deref()?;
    let date = session.world_date(opening);
    if session.room.is_some() {
        return match session.query(QueryRequest::GovernmentOverview).as_deref() {
            Some(QueryResponse::GovernmentOverview(data)) => Some((**data).clone()),
            _ => None,
        };
    }
    let state = opening.state();
    match state.execute_query(
        &SeatSyncTarget::Country(tag.to_owned()),
        state.player_visibility(),
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentOverview,
    ) {
        QueryResponse::GovernmentOverview(data) => Some(*data),
        _ => None,
    }
}

fn summary_data(session: &AugustusSession) -> Option<GovernmentSummary> {
    let opening = session.world.as_ref()?;
    let tag = session.player_country.as_deref()?;
    let date = session.world_date(opening);
    if session.room.is_some() {
        return match session.query(QueryRequest::GovernmentSummary).as_deref() {
            Some(QueryResponse::GovernmentSummary(data)) => Some((**data).clone()),
            _ => None,
        };
    }
    let state = opening.state();
    match state.execute_query(
        &SeatSyncTarget::Country(tag.to_owned()),
        state.player_visibility(),
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentSummary,
    ) {
        QueryResponse::GovernmentSummary(data) => Some(*data),
        _ => None,
    }
}

/// 改革弹窗打开时按需读取完整总览；联机未回包时返回 loading，不伪造空候选。
pub(super) fn overview(session: &AugustusSession) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let Some(tag) = session.player_country.as_deref() else {
        return VarDictionary::new();
    };
    let Some(data) = overview_data(session) else {
        if session.room.is_some() {
            return vdict! {
                "loading" => true,
                "tiers" => &VarArray::new(),
                "diagnostics" => &VarArray::new(),
            };
        }
        return VarDictionary::new();
    };
    let map = enrich_overview(opening, tag, session.world_date(opening), &data);
    super::json_dict(&Value::Object(map))
}

/// 政府页使用的轻量查询：不含候选列表。
pub(super) fn summary(session: &AugustusSession) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let Some(tag) = session.player_country.as_deref() else {
        return VarDictionary::new();
    };
    let Some(data) = summary_data(session) else {
        if session.room.is_some() {
            return vdict! { "loading" => true };
        }
        return VarDictionary::new();
    };
    let date = session.world_date(opening);
    let mut map = enrich_summary(opening, tag, date, &data);
    if let Some(level) = data.effective_rank {
        // 单机直接取同一份等级报价，避免政府页每次刷新都枚举改革候选。
        let (quote, block) = if session.room.is_some() {
            match session.query(QueryRequest::GovernmentOverview).as_deref() {
                Some(QueryResponse::GovernmentOverview(view)) if view.country == tag => {
                    (view.rank_upgrade.clone(), view.rank_upgrade_block)
                }
                _ => (None, None),
            }
        } else {
            match opening.state().quote_government_rank_upgrade(tag, date) {
                Ok(q) => (Some(q), None),
                Err(augustus_core::GovernmentError::Block(reason)) => (None, Some(reason)),
            }
        };
        map.insert(
            "rank_action".into(),
            rank_action(opening, level, quote.as_ref(), block),
        );
    }
    super::json_dict(&Value::Object(map))
}

/// 顶栏和本地当前字段读取的轻量摘要；只计算政府总览/下一费用，不枚举候选。
pub(super) fn light_summary(opening: &OpeningWorld, tag: &str, date: GameDate) -> VarDictionary {
    let state = opening.state();
    let data = match state.execute_query(
        &SeatSyncTarget::Country(tag.to_owned()),
        state.player_visibility(),
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentSummary,
    ) {
        QueryResponse::GovernmentSummary(data) => *data,
        _ => return VarDictionary::new(),
    };
    let map = enrich_summary(opening, tag, date, &data);
    super::json_dict(&Value::Object(map))
}

#[cfg(test)]
#[path = "../../tests/unit/session/government.rs"]
mod tests;
