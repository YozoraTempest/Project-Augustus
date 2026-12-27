// SPDX-License-Identifier: GPL-3.0-only

use super::{AugustusSession, DispatchArg, query_cache};
use crate::{
    error_text::{BridgeCommandError, project},
    tooltip::eu4_text,
};
use augustus_core::{
    Command, GameDate, Money,
    query::{QueryRequest, QueryResponse, RivalStrength, SubjectUpgradeQuote},
};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

pub(super) fn change_rival(
    actor: String,
    get: &impl Fn(&str) -> Option<DispatchArg>,
) -> Result<Command, BridgeCommandError> {
    let slot = |name| match get(name) {
        Some(DispatchArg::Text(tag)) if tag.is_empty() || !tag.trim().is_empty() => Ok(tag),
        _ => Err(BridgeCommandError::InvalidArgument(name)),
    };
    Ok(Command::ChangeRival {
        actor,
        current: slot("current")?,
        next: slot("next")?,
    })
}

/// 使用权威报价中的日期和点数，把宿敌错误码转换成可显示的原版词条。
pub(crate) fn rival_reason(
    world: &OpeningWorld,
    actor: &str,
    target: &str,
    reason: &str,
    cost: u32,
    lock_until: Option<GameDate>,
) -> String {
    eu4_text(
        world,
        reason,
        &[
            ("COUNTRY", &world.display_name(actor)),
            ("NAME", &world.display_name(target)),
            ("COST", &cost.to_string()),
            (
                "DATE",
                &lock_until.map(|date| date.to_string()).unwrap_or_default(),
            ),
        ],
    )
    .unwrap_or_else(|| project("script.unavailable", &[]))
}

/// 为属国升级报价或执行失败生成提示；费用是升级所需的杜卡特。
pub(crate) fn subject_reason(world: &OpeningWorld, reason: &str, cost: Money) -> String {
    match reason {
        "subject_upgrade.insufficient_treasury" => eu4_text(
            world,
            "CANT_UPGRADE_SUBJECT_TYPE_NOT_ENOUGH_CASH",
            &[("COST", &cost.normalize().to_string())],
        )
        .unwrap_or_else(|| project("script.unavailable", &[])),
        "subject_upgrade.requirements"
        | "subject_upgrade.unknown"
        | "subject_upgrade.already_applied"
        | "subject_upgrade.not_applied" => eu4_text(
            world,
            "CANT_UPGRADE_SUBJECT_TYPE_NO_UPGRADES_AVAILABLE",
            &[],
        )
        .unwrap_or_else(|| project("script.unavailable", &[])),
        code => project(code, &[]),
    }
}

pub(super) fn rival_picker(session: &AugustusSession, current: &str) -> VarDictionary {
    let mut out = VarDictionary::new();
    let (Some(world), Some(actor)) = (&session.world, session.player_country.as_deref()) else {
        return out;
    };
    if session
        .room
        .as_ref()
        .is_some_and(|room| room.observer || room.controlled_country.as_deref() != Some(actor))
    {
        return out;
    }
    let current_name = world.display_name(current);
    out.set("current", current);
    out.set("current_name", current_name.as_str());
    let Some(answer) = query_cache::read(
        session,
        QueryRequest::RivalPicker {
            current: current.to_owned(),
        },
    ) else {
        out.set("loading", true);
        return out;
    };
    let QueryResponse::RivalPicker(picker) = answer.as_ref() else {
        out.set(
            "reason",
            rival_reason(world, actor, current, "NO_RIVAL_SELECTED", 0, None).as_str(),
        );
        return out;
    };
    out.set("cost", i64::from(picker.cost));
    let allowed = picker.reason.is_none();
    out.set("can_remove", !current.is_empty() && allowed);
    if let Some(date) = picker.lock_until {
        out.set("lock_until", date.to_string().as_str());
    }
    if let Some(reason) = &picker.reason {
        let text = rival_reason(
            world,
            actor,
            current,
            reason,
            picker.cost,
            picker.lock_until,
        );
        out.set("reason", text.as_str());
    }
    let mut rows = Array::<VarDictionary>::new();
    for candidate in &picker.rows {
        let name = world.display_name(&candidate.tag);
        let adj = world
            .loaded_text(&format!("{}_ADJ", candidate.tag))
            .unwrap_or(&name);
        let mut row = VarDictionary::new();
        row.set("tag", candidate.tag.as_str());
        row.set("name", name.as_str());
        row.set("opinion", candidate.opinion);
        row.set("rivalled_us", candidate.rivalled_us);
        row.set("can_select", allowed);
        for (field, value) in [("army", candidate.army), ("navy", candidate.navy)] {
            let Some(value) = value else {
                row.set(field, "—");
                continue;
            };
            let unit = field.to_ascii_uppercase();
            let (text, key, percent) = match value {
                RivalStrength::Percent(pct) => {
                    row.set(format!("{field}_pct").as_str(), pct);
                    let level = match pct {
                        -100 => "NONE",
                        ..0 => "WEAKER",
                        0 => "SAME",
                        _ => "STRONGER",
                    };
                    let label = if pct == -100 {
                        eu4_text(world, &format!("{unit}_NONE"), &[])
                    } else {
                        None
                    };
                    (
                        label.unwrap_or_else(|| format!("{pct:+}%")),
                        format!("RIVAL_{unit}_{level}"),
                        pct.unsigned_abs().to_string(),
                    )
                }
                RivalStrength::Neither => {
                    row.set(format!("{field}_none").as_str(), true);
                    (
                        eu4_text(world, &format!("{unit}_NONE"), &[]).unwrap_or_default(),
                        format!("RIVAL_{unit}_NEITHER"),
                        String::new(),
                    )
                }
                RivalStrength::PlayerAbsent => (
                    "—".into(),
                    format!("RIVAL_PLAYER_{unit}_NONE"),
                    String::new(),
                ),
            };
            row.set(field, text.as_str());
            if let Some(tip) = eu4_text(
                world,
                &key,
                &[("COUNTRY", &name), ("ADJ", adj), ("PERC", &percent)],
            ) {
                row.set(format!("{field}_tip").as_str(), tip.as_str());
            }
        }
        rows.push(&row);
    }
    out.set("rows", &rows);
    out
}

pub(super) fn subject_rows(
    world: &OpeningWorld,
    quotes: &[SubjectUpgradeQuote],
) -> Array<VarDictionary> {
    let mut rows = Array::new();
    for quote in quotes {
        let mut row = VarDictionary::new();
        let name = world.display_name(&quote.id);
        row.set("id", quote.id.as_str());
        row.set("name", name.as_str());
        row.set("active", quote.active);
        row.set("allowed", quote.reason.is_none());
        let cost = quote.cost.normalize().to_string();
        let description = if quote.active {
            "RESCIND_UPGRADE_SUBJECT_TYPE_SPECIFIC_DESC"
        } else {
            "UPGRADE_SUBJECT_TYPE_SPECIFIC_DESC"
        };
        if let Some(label) = eu4_text(
            world,
            description,
            &[("SUBJECTTYPEUPGRADE", &name), ("COST", &cost)],
        ) {
            row.set("description", label.as_str());
        }
        if let Some(reason) = &quote.reason {
            row.set("reason", subject_reason(world, reason, quote.cost).as_str());
        }
        rows.push(&row);
    }
    rows
}
