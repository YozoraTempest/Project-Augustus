// SPDX-License-Identifier: GPL-3.0-only

use super::script_views::Scripts;
use augustus_core::{
    GameDate, MissionDef, MissionLock, MissionNode, MissionStatus,
    script::{ScopeContext, TriggerExpr},
};
use augustus_eu4::world::OpeningWorld;
use godot::{builtin::vdict, prelude::*};
use std::collections::{BTreeMap, BTreeSet};

type Cell = (u8, u16);

// Stock arrows occupy the gap BELOW their cell. Long edges pass through empty
// cells vertically, then branch across the last gap before the destination.
fn connections(tree: &[MissionNode<'_>]) -> VarDictionary {
    let positions: BTreeMap<_, _> = tree
        .iter()
        .map(|m| (m.mission_id, (m.slot, m.position)))
        .collect();
    let mut segments = BTreeMap::<Cell, BTreeSet<&str>>::new();
    let mut mark = |x, y, part| {
        segments.entry((x, y)).or_default().insert(part);
    };
    for m in tree {
        for &(x, y) in m
            .required_missions
            .iter()
            .filter_map(|id| positions.get(id.as_str()))
        {
            if y >= m.position {
                continue;
            }
            let row = m.position - 1;
            mark(x, y, "arrow_half_top");
            for tier in y..row {
                mark(x, tier, "skip_tier");
            }
            if x == m.slot {
                mark(x, row, "arrow_half_bottom_center");
                continue;
            }
            for col in x.min(m.slot) + 1..x.max(m.slot) {
                mark(col, row, "skip_slot");
            }
            if x < m.slot {
                mark(x, row, "right_branch_out");
                mark(m.slot, row, "left_branch_in");
                mark(m.slot, row, "arrow_half_bottom_left");
            } else {
                mark(x, row, "left_branch_out");
                mark(m.slot, row, "right_branch_in");
                mark(m.slot, row, "arrow_half_bottom_right");
            }
        }
    }
    let mut result = VarDictionary::new();
    for ((slot, position), parts) in segments {
        let names: PackedStringArray = parts.into_iter().map(GString::from).collect();
        result.set(Vector2i::new(slot.into(), position.into()), &names);
    }
    result
}

fn status(value: MissionStatus) -> &'static str {
    use MissionStatus::*;
    match value {
        Completed => "completed",
        Available => "available",
        Locked(MissionLock::Prerequisite) => "prerequisite",
        Locked(MissionLock::Condition) => "condition",
        Locked(MissionLock::Blocked) => "blocked",
        Locked(MissionLock::Unknown) => "unknown",
    }
}

const BRANCH_TITLE: &str = "[Root.GetSelectableMissionTitle]";

fn mission_text(scripts: &Scripts<'_>, source: &str) -> String {
    [
        (BRANCH_TITLE, "SELECTABLE_MISSION_TITLE"),
        (
            "[Root.GetSelectableMissionDescription]",
            "SELECTABLE_MISSION_DESCRIPTION",
        ),
        ("[Root.GetLockedMissionTitle]", "LOCKED_MISSION_TITLE"),
        (
            "[Root.GetLockedMissionDescription]",
            "LOCKED_MISSION_DESCRIPTION",
        ),
    ]
    .into_iter()
    .fold(source.to_owned(), |text, (token, key)| {
        match scripts.text(key) {
            Some(value) if text.contains(token) => text.replace(token, value),
            _ => text,
        }
    })
}

fn has_targets(def: &MissionDef) -> bool {
    matches!(&def.provinces_to_highlight,
        Some(expr) if !matches!(expr, TriggerExpr::And(terms) if terms.is_empty()))
}

/// Formats only the hovered mission and only the requested part of its tooltip.
pub(super) fn tooltip(
    opening: &OpeningWorld,
    player: &str,
    part: &str,
    id: &str,
    scripts: &Scripts<'_>,
) -> Option<VarDictionary> {
    let world = opening.state();
    let def = world.mission_catalog().missions.get(id)?;
    let text = |key: &str| scripts.text(key).unwrap_or_default();
    let title = |id: &str| mission_text(scripts, text(&format!("{id}_title")));
    let mut lines = Vec::new();
    if part == "mission.details" {
        lines.push(format!("§Y{}§!", title(id)));
        lines.push(mission_text(scripts, text(&format!("{id}_desc"))));
        if world.missions().contains(player, id) {
            lines.push(text("MISSION_ALREADY_COMPLETED").into());
        }
    }
    if part != "mission.rewards" {
        for prerequisite in &def.required_missions {
            let complete = world.missions().contains(player, prerequisite);
            let key = if complete {
                "MISSION_COMPLETED"
            } else {
                "MISSION_NOT_COMPLETED"
            };
            let mark = if complete { "§G✓§!" } else { "§RX§!" };
            lines.push(format!(
                "{mark} {}",
                text(key)
                    .trim()
                    .replace("$MISSION_TITLE$", &title(prerequisite))
            ));
        }
        lines.push(scripts.condition(&ScopeContext::country(player), &def.trigger));
    }
    if part != "mission.conditions" {
        lines.push(text("REWARDS").trim().into());
        lines.push(scripts.effects(&def.effect));
    }
    if part == "mission.conditions" && has_targets(def) {
        lines.push(format!("\n§Y{}§!", text("CLICK_TO_CENTER_HIGHLIGHTED")));
    }
    let body = lines
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Some(vdict! { "text" => body.as_str(), "read_scope" => "country" })
}

pub(super) fn panel(
    opening: &OpeningWorld,
    player: &str,
    date: GameDate,
    scripts: &Scripts<'_>,
) -> VarDictionary {
    let world = opening.state();
    let catalog = world.mission_catalog();
    let tree = world.country_mission_tree(player, date);
    let mut missions = Array::<VarDictionary>::new();
    for m in &tree {
        let def = &catalog.missions[m.mission_id];
        let shield = catalog
            .series
            .iter()
            .any(|s| s.id == def.series_id && s.has_country_shield);
        let title = scripts
            .text(&format!("{}_title", m.mission_id))
            .unwrap_or(m.mission_id);
        missions.push(&vdict! {
            "mission_id" => m.mission_id,
            "slot" => m.slot,
            "position" => m.position,
            "art_key" => def.art_key.as_str(),
            "title" => mission_text(scripts, title).as_str(),
            "branching" => title.contains(BRANCH_TITLE),
            "status" => status(m.status),
            "can_complete" => m.status == MissionStatus::Available,
            "has_country_shield" => shield,
            "has_targets" => has_targets(def),
        });
    }
    vdict! { "missions" => &missions, "connections" => &connections(&tree) }
}
