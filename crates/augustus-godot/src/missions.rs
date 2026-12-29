// SPDX-License-Identifier: GPL-3.0-only

use super::script_views::Scripts;
use crate::text_role::Role;
use augustus_core::{
    GameDate, MissionDef, MissionLock, MissionNode, MissionStatus, World,
    script::{Evaluator, ScopeContext, TriggerExpr},
};
use augustus_eu4::world::OpeningWorld;
use godot::{builtin::vdict, prelude::*};
use std::collections::{BTreeMap, BTreeSet};

type Cell = (u8, u16);
type Links = BTreeMap<Cell, BTreeSet<&'static str>>;

/// 同一版任务树的选中分支、任务状态和连线。工作线程返回的是普通数据，控件由主线程装配。
pub(super) struct Tree {
    rows: Vec<(String, Cell, MissionStatus, bool)>,
    links: Links,
}

// Stock arrows occupy the gap BELOW their cell. Long edges pass through empty
// cells vertically, then branch across the last gap before the destination.
fn connections(tree: &[MissionNode<'_>]) -> Links {
    let positions: BTreeMap<_, _> = tree
        .iter()
        .map(|m| (m.mission_id, (m.slot, m.position)))
        .collect();
    let mut segments = Links::new();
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
    segments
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
    if !source.contains("[Root.") {
        return source.to_owned();
    }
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
        lines.push(Role::Highlight.paint(title(id)));
        lines.push(mission_text(scripts, text(&format!("{id}_desc"))));
        if world.missions().contains(player, id) {
            lines.push(text("MISSION_ALREADY_COMPLETED").into());
        }
    }
    if part != "mission.rewards" {
        for prerequisite in &def.required_missions {
            let complete = world.missions().contains(player, prerequisite);
            let (key, symbol) = if complete {
                ("MISSION_COMPLETED", "✓")
            } else {
                ("MISSION_NOT_COMPLETED", "X")
            };
            let mark = Role::status(complete).paint(symbol);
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
        let hint = Role::Highlight.paint(text("CLICK_TO_CENTER_HIGHLIGHTED"));
        lines.push(format!("\n{hint}"));
    }
    let body = lines
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Some(vdict! { "text" => body.as_str(), "read_scope" => "country" })
}

pub(super) fn read(world: &World, player: &str, date: GameDate) -> Tree {
    let catalog = world.mission_catalog();
    let players = [player];
    let tree = Evaluator::new(world, date, Some(&players)).mission_tree(player);
    let mut rows = Vec::with_capacity(tree.len());
    for m in &tree {
        let def = &catalog.missions[m.mission_id];
        let shield = catalog
            .series
            .iter()
            .any(|s| s.id == def.series_id && s.has_country_shield);
        rows.push((
            m.mission_id.to_owned(),
            (m.slot, m.position),
            m.status,
            shield,
        ));
    }
    Tree {
        rows,
        links: connections(&tree),
    }
}

pub(super) fn panel(opening: &OpeningWorld, tree: Tree, scripts: &Scripts<'_>) -> VarDictionary {
    let catalog = opening.state().mission_catalog();
    let mut missions = Array::<VarDictionary>::new();
    for (id, (slot, position), state, shield) in tree.rows {
        let def = &catalog.missions[&id];
        let title = scripts.text(&format!("{id}_title")).unwrap_or(&id);
        missions.push(&vdict! {
            "mission_id" => id.as_str(),
            "slot" => slot,
            "position" => position,
            "art_key" => def.art_key.as_str(),
            "title" => mission_text(scripts, title).as_str(),
            "branching" => title.contains(BRANCH_TITLE),
            "status" => status(state),
            "can_complete" => state == MissionStatus::Available,
            "has_country_shield" => shield,
            "has_targets" => has_targets(def),
        });
    }
    let mut links = VarDictionary::new();
    for ((slot, position), parts) in tree.links {
        let names: PackedStringArray = parts.into_iter().map(GString::from).collect();
        links.set(Vector2i::new(slot.into(), position.into()), &names);
    }
    vdict! { "missions" => &missions, "connections" => &links }
}
