// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::query::{
    GovernmentOverview, GovernmentReformView, GovernmentSummary, GovernmentTierView, QueryRequest,
    QueryResponse,
};
use augustus_core::sync::SeatSyncTarget;
use augustus_core::{GameDate, GovernmentReformAction, LedgerPolicy, ModifierKey};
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

fn modifier_name(opening: &OpeningWorld, key: ModifierKey) -> String {
    let fallback = script_key(key);
    if let Some(key_name) = crate::tooltip::modifier_key(key) {
        let name = crate::tooltip::label(opening, key_name);
        if !name.trim().is_empty() && name != key_name {
            return name.to_owned();
        }
    }
    humanize(&fallback)
}

fn modifier_display_line(
    opening: &OpeningWorld,
    key: ModifierKey,
    value: augustus_core::ModifierValue,
) -> String {
    format!(
        "{}: {}",
        modifier_name(opening, key),
        crate::tooltip::modifier_value_text(key, value)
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
        .map(crate::error_text::government_error)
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
                "name": modifier_name(opening, key),
                "text": modifier_display_line(opening, key, value),
                "value_text": crate::tooltip::modifier_value_text(key, value),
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
        if !benefits.is_empty() {
            tip_parts.push(benefits.clone());
        }
    } else if !disabled_reason_text.is_empty() {
        tip_parts.push(disabled_reason_text.clone());
    } else if !benefits.is_empty() {
        tip_parts.push(benefits.clone());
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

fn enrich_tier(opening: &OpeningWorld, object: &mut Map<String, Value>, tier: &GovernmentTierView) {
    let (name, title) = tier_title(opening, tier);
    let lock_reason_text = tier
        .lock_reason_code
        .as_deref()
        .map(crate::error_text::government_error)
        .unwrap_or_default();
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

fn next_tier_text(opening: &OpeningWorld, tier_key: Option<&str>) -> (String, String) {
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
    let text = crate::tooltip::eu4_text(opening, "NEXT_UPGRADE_AVAILABLE", &[("NEXT", &next)])
        .or_else(|| crate::tooltip::eu4_text(opening, "AUG_GOV_NEXT_TIER", &[("NEXT", &next)]))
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

fn expand_admin_tooltip(opening: &OpeningWorld) -> String {
    let title = localized(opening, "EXPAND_ADMINISTRATION").unwrap_or_default();
    let disabled = localized(opening, "AUG_GOV_EXPAND_ADMIN_DISABLED").unwrap_or_default();
    [title, disabled]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn summary_like(
    opening: &OpeningWorld,
    tag: &str,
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
    let rank_name = opening.country_rank_name(tag).unwrap_or("").to_owned();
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
    map.insert("rank_name".to_owned(), json!(rank_name));
    map.insert("progress_label".to_owned(), json!(progress_label));
    map.insert("progress_tooltip".to_owned(), json!(progress_tooltip));
    map.insert(
        "expand_admin_tooltip".to_owned(),
        json!(expand_admin_tooltip(opening)),
    );
    map
}

fn enrich_summary(
    opening: &OpeningWorld,
    tag: &str,
    data: &GovernmentSummary,
) -> Map<String, Value> {
    let mut root = match serde_json::to_value(data) {
        Ok(Value::Object(map)) => map,
        _ => return Map::new(),
    };
    let expected = data.next_cost_expected_date.map(|date| date.to_string());
    let mut extra = summary_like(
        opening,
        tag,
        data.government_kind.as_deref(),
        data.reform_progress_milli.max(0),
        data.next_cost_milli,
        expected.as_deref(),
        data.next_tier.is_some(),
    );
    let (next_text, next_tip) = next_tier_text(
        opening,
        data.next_tier.as_ref().map(|quote| quote.tier_key.as_str()),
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
    data: &GovernmentOverview,
) -> Map<String, Value> {
    let mut root = match serde_json::to_value(data) {
        Ok(Value::Object(map)) => map,
        _ => return Map::new(),
    };
    let kind = data.government_kind.as_deref();
    let expected = data.next_cost_expected_date.map(|date| date.to_string());
    let balance = data.reform_progress_milli.max(0);
    let mut extra = summary_like(
        opening,
        tag,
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
        .flat_map(|tier| tier.visible_reforms.iter())
        .filter(|reform| reform.can_select)
        .count();
    let (available_text, available_tip) = upgrades_available_text(opening, available_count);
    let (next_text, next_tip) = next_tier_text(
        opening,
        data.next_tier.as_ref().map(|quote| quote.tier_key.as_str()),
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
    root.extend(extra);
    if let Some(Value::Array(items)) = root.get_mut("tiers") {
        for (item, tier) in items.iter_mut().zip(data.tiers.iter()) {
            if let Some(map) = item.as_object_mut() {
                enrich_tier(opening, map, tier);
            }
        }
    }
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
    let map = enrich_overview(opening, tag, &data);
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
    let map = enrich_summary(opening, tag, &data);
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
    let map = enrich_summary(opening, tag, &data);
    super::json_dict(&Value::Object(map))
}
