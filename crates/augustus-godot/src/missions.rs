// SPDX-License-Identifier: GPL-3.0-only

use super::script_views::Scripts;
use augustus_core::{
    GameDate, MissionLock, MissionNode, MissionStatus,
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

fn status(value: MissionStatus) -> (&'static str, &'static str) {
    use MissionStatus::*;
    match value {
        Completed => ("completed", "MISSION_ALREADY_COMPLETED"),
        Available => ("available", "COMPLETE_MISSION"),
        Locked(MissionLock::Prerequisite) => ("prerequisite", "AUG_MISSION_PREREQUISITE"),
        Locked(MissionLock::Condition) => ("condition", "AUG_MISSION_CONDITION"),
        Locked(MissionLock::Blocked) => ("blocked", "AUG_MISSION_BLOCKED"),
        Locked(MissionLock::Unknown) => ("unknown", "AUG_MISSION_UNKNOWN"),
    }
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
    let scope = ScopeContext::country(player);
    let title = |id: &str| {
        scripts
            .text(&format!("{id}_title"))
            .unwrap_or(id)
            .to_owned()
    };
    let mut missions = Array::<VarDictionary>::new();
    for m in &tree {
        let def = &catalog.missions[m.mission_id];
        let shield = catalog
            .series
            .iter()
            .any(|s| s.id == def.series_id && s.has_country_shield);
        let (status, key) = status(m.status);
        let mut conditions = vec![scripts.text(key).unwrap_or_default().to_owned()];
        for id in m.required_missions {
            if !world.missions().contains(player, id) {
                conditions.push(
                    scripts
                        .text("MISSION_NOT_COMPLETED")
                        .unwrap_or_default()
                        .replace("$MISSION_TITLE$", &title(id))
                        .trim()
                        .to_owned(),
                );
            }
        }
        conditions.push(scripts.condition(&scope, &def.trigger));
        let rewards = format!(
            "{}\n{}",
            scripts.text("REWARDS").unwrap_or_default(),
            scripts.effects(&def.effect)
        );
        // An empty stock block compiles to an empty conjunction, which matches
        // every province. It contains no map target (e.g. The Crescent Fleet).
        let has_targets = matches!(&def.provinces_to_highlight,
            Some(expr) if !matches!(expr, TriggerExpr::And(terms) if terms.is_empty()));
        let required: PackedStringArray = m.required_missions.iter().map(GString::from).collect();
        missions.push(&vdict! {
            "mission_id" => m.mission_id,
            "slot" => m.slot,
            "position" => m.position,
            "art_key" => def.art_key.as_str(),
            "title" => title(m.mission_id).as_str(),
            "description" => scripts.text(&format!("{}_desc",m.mission_id)).unwrap_or_default(),
            "status" => status,
            "can_complete" => m.status == MissionStatus::Available,
            "required_missions" => &required,
            "has_country_shield" => shield,
            "has_targets" => has_targets,
            "conditions_tooltip" => conditions.join("\n").as_str(),
            "rewards_tooltip" => rewards.trim(),
        });
    }
    vdict! { "missions" => &missions, "connections" => &connections(&tree) }
}
