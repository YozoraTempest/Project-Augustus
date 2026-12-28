// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{ConstructionError, GameDate, Money, ProvinceKind, World};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

use crate::info::{money, text};
use crate::text_role::Role;
use crate::tooltip::fill_eu4;

/// 三类工程各取当前队首，按入队顺序倒取街格。工期区间为 [开工日, 完工日)。
pub(crate) fn map_work(
    state: &World,
    province: u32,
    land: &augustus_core::Province,
    date: GameDate,
) -> impl Iterator<Item = (&'static str, &'static str, f64)> {
    let building = land
        .construction
        .as_ref()
        .filter(|p| p.started_on <= date && date < p.completes_on)
        .map(|p| {
            (
                p.site_order,
                f64::from(p.progress(date).progress_permille) / 10.0,
            )
        });
    let army = state
        .recruitment_queue(province)
        .first()
        .filter(|p| p.started_on <= date && date < p.completes_on)
        .map(|p| (p.site_order, p.progress(date)));
    let naval = state
        .ship_queue(province)
        .first()
        .filter(|p| p.task.started_on <= date && date < p.task.completes_on)
        .map(|p| {
            (
                p.site_order,
                f64::from(p.task.progress(date).progress_permille) / 10.0,
            )
        });
    let mut jobs = [
        ("construction_building", "construction", building),
        ("construction_military", "army", army),
        ("construction_navalmilitary", "naval", naval),
    ];
    if army.is_some() || naval.is_some() {
        jobs.sort_by_key(|job| std::cmp::Reverse(job.2.map(|p| p.0)));
    }
    jobs.into_iter()
        .filter_map(|(model, kind, task)| Some((model, kind, task?.1)))
}

pub(crate) fn construction_info(
    world: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
) -> VarDictionary {
    construction_view(world, id, player, date, true)
}

/// 返回省份 `id` 在 `date` 的槽位和当前工程；未启用的省份返回空字典。完整报价只供选建筑时查询。
pub(crate) fn construction_overview(
    world: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
) -> VarDictionary {
    construction_view(world, id, player, date, false)
}

fn construction_view(
    world: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
    include_options: bool,
) -> VarDictionary {
    let mut info = VarDictionary::new();
    let state = world.state();
    let Some(province) = state.province(id).filter(|province| {
        province.kind == ProvinceKind::Land && state.province_monthly_tax(id).is_some()
    }) else {
        return info;
    };
    info.set("province_name", world.province_name(id).as_str());
    let names: Vec<_> = province
        .buildings
        .iter()
        .map(|id| GString::from(world.building_name(id).as_str()))
        .collect();
    info.set("buildings", &PackedStringArray::from(names.as_slice()));
    let capacity = state
        .province_building_slot_capacity(id)
        .unwrap_or_default();
    let thresholds = state.province_building_slot_requirements(id);
    let mut requirements: Array<i64> = Array::new();
    for requirement in &thresholds {
        requirements.push(*requirement);
    }
    info.set("slot_capacity", capacity as i64);
    info.set("slot_count", thresholds.len() as i64);
    info.set("slot_requirements", &requirements);
    info.set(
        "next_slot_development",
        thresholds.get(capacity).copied().unwrap_or(0),
    );
    let project = province.construction.as_ref();
    if let Some(project) = project {
        let mut details = VarDictionary::new();
        details.set("id", project.building.as_str());
        details.set("order_id", i64::from(province.construction_order_id));
        details.set("name", world.building_name(&project.building).as_str());
        if let Some(refund) = player.and_then(|country| {
            state
                .quote_cancel_construction(country, id, &project.building, date)
                .ok()
        }) {
            details.set("refund_permille", i64::from(refund.permille));
            details.set("refund", refund.money.normalize().to_string().as_str());
        }
        details.set(
            "replaces",
            state
                .construction_replacement(id, &project.building)
                .unwrap_or(""),
        );
        details.set("started_on", project.started_on.to_string().as_str());
        details.set("completes_on", project.completes_on.to_string().as_str());
        let progress = project.progress(date);
        details.set("days_remaining", i64::from(progress.remaining_days));
        details.set("progress", f64::from(progress.progress_permille) / 10.0);
        info.set("project", &details);
    } else {
        info.set("project", &Variant::nil());
    }
    if !include_options {
        return info;
    }
    let mut options: Array<VarDictionary> = Array::new();
    for definition in state.building_definitions().values() {
        let mut option = VarDictionary::new();
        option.set("id", definition.id.as_str());
        option.set("name", world.building_name(&definition.id).as_str());
        option.set("category", category(&definition.id));
        option.set(
            "replaces",
            state
                .construction_replacement(id, &definition.id)
                .unwrap_or(""),
        );
        let terms = state.construction_terms(id, definition, date);
        let months = terms.map(|(_, end)| {
            let span = i64::from(end.year() - date.year()) * 12 + i64::from(end.month())
                - i64::from(date.month());
            span + i64::from(end.day() > date.day())
        });
        option.set("months", months.unwrap_or_default());
        money(
            &mut option,
            "monthly_maintenance",
            Some(
                Money::from(definition.fort_level)
                    * state.economy_rules().fort_maintenance_per_level,
            ),
        );
        option.set(
            "effects",
            &building_effects(world, &definition.id, definition.fort_level),
        );
        option.set(
            "tax_bonus",
            format!(
                "{}%",
                (definition.tax_modifier() * Money::from(100)).normalize()
            )
            .as_str(),
        );
        money(&mut option, "cost", terms.map(|(cost, _)| cost));
        let before = state.province_monthly_tax(id);
        let after = state.province_monthly_tax_after_building(id, &definition.id);
        money(&mut option, "tax_before", before);
        money(&mut option, "tax_after", after);
        money(
            &mut option,
            "tax_gain",
            before.zip(after).map(|(before, after)| after - before),
        );
        text(
            &mut option,
            "completes_on",
            terms.map(|(_, end)| end.to_string()).as_deref(),
        );
        let loc = |key| world.loaded_text(key).unwrap_or_default();
        let name = world.building_name(&definition.id);
        let province_name = world.province_name(id);
        let (status, reason) = if province.buildings.contains(&definition.id) {
            ("built", loc("BUILDING_BUILT").to_owned())
        } else if project.is_some_and(|p| p.building == definition.id) {
            (
                "constructing",
                loc("MACRO_ARE_BUILDING")
                    .replace("$BUILDING$", &name)
                    .replace("$PROVINCE$", &province_name),
            )
        } else if state.building_is_obsolete(id, &definition.id) {
            (
                "obsolete",
                crate::error_text::render(
                    world,
                    "BUILDING_BLOCKED_WRONG_OBSOLETE",
                    &[("$NAME$", &name)],
                )
                .unwrap_or_else(|| {
                    crate::error_text::construction(&ConstructionError::AlreadyBuilt)
                }),
            )
        } else if let Some(country) = player {
            match state.quote_construction(country, id, &definition.id, date) {
                Ok(_) => ("available", String::new()),
                Err(error) => {
                    let status = if matches!(error, ConstructionError::InsufficientFunds { .. }) {
                        "unaffordable"
                    } else {
                        "unavailable"
                    };
                    (
                        status,
                        error_reason(world, country, id, &definition.id, &error),
                    )
                }
            }
        } else {
            (
                "unavailable",
                crate::error_text::project("construction.start_game", &[]),
            )
        };
        option.set("status", status);
        option.set("can_build", status == "available");
        option.set("reason", reason.as_str());
        options.push(&option);
    }
    info.set("options", &options);
    info
}

/// 将国家在指定省份建造该建筑时的失败原因写成玩家提示。
pub(crate) fn error_reason(
    world: &OpeningWorld,
    country: &str,
    id: u32,
    building: &str,
    error: &ConstructionError,
) -> String {
    let loc = |key: &str| world.loaded_text(key).unwrap_or_default();
    let name = world.building_name(building);
    let province_name = world.province_name(id);
    let province = world.state().province(id);
    match error {
        ConstructionError::InsufficientFunds { cost, available } => format!(
            "{}\n{}",
            fill_eu4(
                loc("BUILD_BUILDING_COST_TOO_HIGH"),
                &[("COST", &cost.normalize().to_string())],
            ),
            loc("LEDGER_TREASURY_TIP").replace("$VAL$", &available.normalize().to_string())
        ),
        ConstructionError::NotOwnedAndControlled
            if province.and_then(|p| p.owner.as_deref()) != Some(country) =>
        {
            loc("MACRO_NOT_OWNER")
                .replace("$LAND$", &world.display_name(country))
                .replace("$PROVINCE$", &province_name)
        }
        ConstructionError::NotOwnedAndControlled => {
            loc("MACRO_NOT_CONTROLLED").replace("$PROV$", &province_name)
        }
        ConstructionError::UnavailableBuilding => {
            loc("MACRO_REQUIREMENT_NOT_FULFILLED").replace("$BUILDING$", &name)
        }
        ConstructionError::AlreadyConstructing => {
            let current = province
                .and_then(|p| p.construction.as_ref())
                .map_or_else(String::new, |project| {
                    world.building_name(&project.building)
                });
            loc("MACRO_ARE_BUILDING")
                .replace("$BUILDING$", &current)
                .replace("$PROVINCE$", &province_name)
        }
        ConstructionError::NoBuildingSlots => format!("{}: 0", loc("BUILDING_SLOTS_REMAINING")),
        ConstructionError::Technology { branch, level } => {
            let key = ["adm_tech", "dip_tech", "mil_tech"][*branch];
            fill_eu4(
                loc("MACRO_WRONG_TECH"),
                &[
                    ("BUILDING", &name),
                    ("TECH", loc(key)),
                    ("LEVEL", &level.to_string()),
                ],
            )
        }
        ConstructionError::NotPlayerConstruction => loc("CANNOT_CANCEL_OTHERS_BUILDING").replace(
            "$OTHER$",
            &province
                .and_then(|p| p.construction.as_ref())
                .map_or_else(String::new, |project| world.display_name(&project.country)),
        ),
        _ => crate::error_text::construction(error),
    }
}

fn building_effects(world: &OpeningWorld, building: &str, fort_level: u32) -> PackedStringArray {
    let mut lines = Vec::new();
    if let Some(effects) = world.state().construction_effects(building) {
        for (key, value) in effects {
            if *value == Money::ZERO {
                continue;
            }
            let upper = key.to_ascii_uppercase();
            let label = world
                .loaded_text(&upper)
                .or_else(|| world.loaded_text(&format!("MODIFIER_{upper}")))
                .unwrap_or(key);
            let percentage = key.ends_with("_modifier")
                || matches!(
                    key.as_str(),
                    "local_production_efficiency"
                        | "local_defensiveness"
                        | "local_missionary_strength"
                        | "local_regiment_cost"
                        | "regiment_recruit_speed"
                        | "local_development_cost"
                        | "local_ship_cost"
                        | "ship_recruit_speed"
                );
            let magnitude = if percentage {
                format!("{:.1}%", (value.abs() * Money::from(100)).round_dp(1))
            } else {
                value.abs().normalize().to_string()
            };
            let sign = if *value < Money::ZERO { "-" } else { "+" };
            let cost =
                key.ends_with("_cost") || key.ends_with("_speed") || key == "local_governing_cost";
            let amount = Role::compare(*value, Money::ZERO, cost, Role::Highlight)
                .paint(format_args!("{sign}{magnitude}"));
            lines.push(GString::from(format!("{label}: {amount}").as_str()));
        }
    }
    if fort_level > 0
        && let Some(text) = world.loaded_text("FORT_DESCRIPTION")
    {
        lines.push(GString::from(format!("\n{text}").as_str()));
    }
    PackedStringArray::from(lines.as_slice())
}

fn category(id: &str) -> &'static str {
    match id {
        "temple" | "cathedral" => "tax",
        "workshop" | "counting_house" => "production",
        "marketplace" | "trade_depot" | "stock_exchange" => "trade",
        "courthouse" | "town_hall" | "university" => "government",
        "barracks" | "training_fields" | "regimental_camp" | "conscription_center" => "army",
        "shipyard" | "grand_shipyard" | "dock" | "drydock" => "navy",
        "fort_15th" | "fort_16th" | "fort_17th" | "fort_18th" | "coastal_defence"
        | "naval_battery" => "fort",
        "manufactory"
        | "wharf"
        | "weapons"
        | "textile"
        | "plantations"
        | "tradecompany"
        | "farm_estate"
        | "mills"
        | "furnace"
        | "ramparts"
        | "soldier_households"
        | "impressment_offices"
        | "state_house" => "manufactory",
        _ if id.starts_with("native_") => "native",
        _ => "other",
    }
}
