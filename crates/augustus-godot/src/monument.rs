// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{ConstructionError, GameDate};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

use crate::error_text::{construction, render};
use crate::text_role::Role;

/// 将实际等级、进度与同一核心报价投影到省份窗口的单个奇观条目。
pub(crate) fn append(
    site: &mut VarDictionary,
    world: &OpeningWorld,
    id: u32,
    key: &str,
    player: Option<&str>,
    date: GameDate,
) {
    let state = world.state();
    let (Some(project), Some(definition)) = (
        state.province(id).and_then(|p| p.great_projects.get(key)),
        state.great_project_definition(id, key),
    ) else {
        return;
    };
    let name = world.display_name(key);
    let kind_key = match definition.kind.as_str() {
        "canal" => "CANAL_TYPE_NAME",
        _ => "MONUMENT_TYPE_NAME",
    };
    let kind = world.display_name(kind_key);
    let quote = player.map(|tag| state.great_project_estimate(tag, id, key, date));
    site.set("tier", i64::from(project.tier.unwrap_or(0)));
    site.set(
        "can_upgrade",
        matches!(&quote, Some(Ok(estimate)) if estimate.validate().is_ok()),
    );
    site.set(
        "progress",
        project.task.map_or(-1.0, |task| {
            f64::from(task.progress(date).progress_permille) / 1000.0
        }),
    );
    let requirement_text = || {
        world
            .names()
            .project_requirement_tooltips
            .get(key)
            .and_then(|key| world.loaded_text(key))
    };
    let tooltip = if let Some(task) = project.task {
        render(
            world,
            "GREAT_PROJECT_UPGRADE_CONSTRUCTION_DESC",
            &[
                ("$TYPE$", &kind),
                ("$NAME|Y$", &Role::Highlight.paint(&name)),
                ("$DATE$", &task.completes_on.to_string()),
            ],
        )
    } else {
        match quote {
            Some(Ok(estimate)) => {
                let mut lines = Vec::new();
                let action = if project.tier.is_some() {
                    "UPGRADE_GREAT_PROJECT"
                } else {
                    "BUILD_GREAT_PROJECT"
                };
                lines.extend(render(
                    world,
                    action,
                    &[
                        ("$TYPE$", &kind),
                        ("$NAME|Y$", &Role::Highlight.paint(&name)),
                    ],
                ));
                lines.extend(render(
                    world,
                    "BUILD_GREAT_PROJECT_COST",
                    &[(
                        "$COST|Y$",
                        &Role::Highlight.paint(estimate.cost.normalize()),
                    )],
                ));
                lines.extend(render(
                    world,
                    "BUILD_GREAT_PROJECT_TIME",
                    &[(
                        "$DAYS|Y$",
                        &Role::Highlight.paint(estimate.task.progress(date).total_days),
                    )],
                ));
                if !estimate.requirements_met {
                    let requirement = requirement_text().map(str::to_owned).unwrap_or_else(|| {
                        construction(&ConstructionError::GreatProjectRequirements)
                    });
                    lines.push(Role::Negative.paint(requirement));
                }
                if estimate.available < estimate.cost {
                    let reason = construction(&ConstructionError::InsufficientFunds {
                        cost: estimate.cost,
                        available: estimate.available,
                    });
                    lines.push(Role::Negative.paint(reason));
                }
                Some(lines.join("\n"))
            }
            Some(Err(ConstructionError::AlreadyBuilt)) => render(
                world,
                "CANNOT_UPGRADE_GREAT_PROJECT_ALREADY_AT_MAX",
                &[("$TYPE$", &kind)],
            ),
            Some(Err(ConstructionError::GreatProjectRequirements)) => {
                requirement_text().map(str::to_owned).or_else(|| {
                    render(
                        world,
                        "MACRO_REQUIREMENT_NOT_FULFILLED_GREAT_PROJECT",
                        &[("$TYPE$", &kind), ("$BUILDING$", &name)],
                    )
                })
            }
            Some(Err(error)) => Some(construction(&error)),
            None => None,
        }
    };
    site.set(
        "tooltip",
        tooltip
            .as_deref()
            .filter(|text| !text.is_empty())
            .unwrap_or(&name),
    );
}
