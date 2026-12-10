// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use augustus_core::GameDate;
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

use crate::{info::money, military};

/// 返回指定玩家在当日的侧栏行，只读取部队、交战、围城与招募队列。
pub(crate) fn outliner(world: &OpeningWorld, country: &str, date: GameDate) -> VarDictionary {
    let state = world.state();
    let mut armies = Array::<VarDictionary>::new();
    let mut combats = Array::<VarDictionary>::new();
    let mut sieges = Array::<VarDictionary>::new();
    let mut seen_combats = BTreeSet::new();
    let mut seen_provinces = BTreeSet::new();
    for army in state.armies().values().filter(|a| a.country == country) {
        let province = army.province;
        let province_id = i64::from(province);
        let province_name = world.province_name(province);
        armies.push(&godot::builtin::vdict! {
            "id" => i64::from(army.id()),
            "name" => military::army_name(world, army).as_str(),
            "province_name" => province_name.as_str(),
            "strength" => army.strength() as i64,
            "moving" => army.movement.is_some(),
        });
        if army.battle_id().is_some() && seen_combats.insert(province) {
            combats.push(&godot::builtin::vdict! {
                "province" => province_id, "province_name" => province_name.as_str(),
            });
        }
        if seen_provinces.insert(province)
            && let Some(siege) = state.province_siege_for(province, country)
        {
            sieges.push(&godot::builtin::vdict! {
                "province" => province_id, "province_name" => province_name.as_str(),
                "days" => i64::from(siege.days), "phase_days" => i64::from(state.siege_phase_days(province)),
            });
        }
    }

    let mut projects = Vec::new();
    for (&province, queue) in state.recruitments() {
        for project in queue.iter().filter(|p| p.country == country) {
            projects.push((province, project));
        }
    }
    projects.sort_by_key(|(province, project)| (project.completes_on, *province, project.id()));
    let mut recruitments = Array::<VarDictionary>::new();
    for (province, project) in projects {
        recruitments.push(&godot::builtin::vdict! {
            "id" => i64::from(project.id()), "province" => i64::from(province),
            "province_name" => world.province_name(province).as_str(),
            "kind" => military::unit_label(project.kind), "kind_id" => project.kind.id(),
            "days_remaining" => i64::from(date.days_until(project.completes_on).max(0)),
        });
    }
    godot::builtin::vdict! {
        "armies" => &armies, "combats" => &combats, "sieges" => &sieges,
        "recruitments" => &recruitments,
    }
}

pub(crate) fn info(world: &OpeningWorld, country: &str, date: GameDate) -> VarDictionary {
    let state = world.state();
    let mut info = VarDictionary::new();
    let mut armies: Array<VarDictionary> = Array::new();
    let mut strength = 0_u64;
    let mut regiment_count = 0_usize;
    // 按稳定编号列出本国军队，地图上查看其他国家不影响全国总览。
    for army in state
        .armies()
        .values()
        .filter(|army| army.country == country)
    {
        strength += army.strength();
        regiment_count += army.regiments.len();
        armies.push(&military::army_info(world, army, date, Some(country)));
    }
    let mut projects = Vec::new();
    for (&province, queue) in state.recruitments() {
        for project in queue.iter().filter(|project| project.country == country) {
            projects.push((province, project));
        }
    }
    // 优先显示即将完成的订单；同一天完成时按省份和订单编号排列。
    projects.sort_by_key(|(province, project)| (project.completes_on, *province, project.id()));
    let mut recruitments: Array<VarDictionary> = Array::new();
    for (province, project) in projects {
        recruitments.push(&military::recruitment_details(
            world,
            province,
            project,
            Some(country),
            date,
        ));
    }
    info.set("country", country);
    info.set("country_name", world.display_name(country).as_str());
    info.set("army_count", armies.len() as i64);
    info.set("regiment_count", regiment_count as i64);
    info.set("strength", strength as i64);
    info.set("recruitment_count", recruitments.len() as i64);
    info.set("manpower", &crate::manpower::info(world, country));
    let budget = state.country_monthly_budget(country).expect("国家已注册");
    info.set(
        "land_force_limit",
        state.country_land_force_limit(country).expect("国家已注册") as i64,
    );
    money(
        &mut info,
        "monthly_maintenance",
        Some(budget.army_maintenance),
    );
    money(
        &mut info,
        "base_maintenance",
        Some(budget.base_army_maintenance),
    );
    money(
        &mut info,
        "excess_maintenance",
        Some(budget.excess_army_maintenance),
    );
    info.set("armies", &armies);
    info.set("recruitments", &recruitments);
    info
}
