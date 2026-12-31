// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use augustus_core::{DiplomatTask, GameDate, MerchantAssignment, Money};
use augustus_eu4::{
    content::ContentStack,
    interface::{UiValue, parse_gui_bytes},
    world::OpeningWorld,
};
use godot::prelude::*;

use crate::{info::money, military};

/// 返回指定玩家在当日的侧栏行，只读取部队、交战、招募队列与外交官任务。
pub(crate) fn outliner(world: &OpeningWorld, country: &str, date: GameDate) -> VarDictionary {
    let state = world.state();
    let mut armies = Array::<VarDictionary>::new();
    let mut combats = Array::<VarDictionary>::new();
    let mut sieges = Array::<VarDictionary>::new();
    let mut seen_combats = BTreeSet::new();
    let mut seen_provinces = BTreeSet::new();
    for army in state.army_rows().values().filter(|a| a.country == country) {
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
                "assault_cost" => state.quote_assault(country, province).map_or(-1, i64::from),
                "assaulting" => siege.assault.is_some(),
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
            "kind" => military::localized_unit_kind(world, project.kind), "kind_id" => project.kind.id(),
            "days_remaining" => i64::from(date.days_until(project.completes_on).max(0)),
        });
    }
    let mut fleets = Array::<VarDictionary>::new();
    let mut naval_combats = Array::<VarDictionary>::new();
    let mut seen_seas = BTreeSet::new();
    for (&id, fleet) in state.fleets().iter().filter(|(_, f)| f.country == country) {
        let province = fleet.province;
        let province_name = world.province_name(province);
        fleets.push(&godot::builtin::vdict! {
            "id" => i64::from(id), "province" => i64::from(province),
            "province_name" => province_name.as_str(),
            "strength" => fleet.ships.len() as i64, "moving" => fleet.movement.is_some(),
        });
        if state.fleet_engaged(id) && seen_seas.insert(province) {
            naval_combats.push(&godot::builtin::vdict! {
                "province" => i64::from(province), "province_name" => province_name.as_str(),
            });
        }
    }
    let pool = state.diplomacy().diplomat_pool(country);
    let idle = |task: &DiplomatTask| {
        matches!(task, DiplomatTask::Idle)
            || matches!(task, DiplomatTask::Returning { arrives_on } if *arrives_on <= date)
    };
    let mut free =
        crate::session::diplomat_availability(&pool, state.diplomat_capacity(country), date);
    let mut diplomats = Array::<VarDictionary>::new();
    for (index, task) in pool.tasks().iter().enumerate() {
        let mut arrival = String::new();
        let (status, target) = if let Some(spy) = pool.spy_tasks().get(&index) {
            (crate::tooltip::spy_title(spy.mission), Some(&spy.target))
        } else if idle(task) {
            if free == 0 {
                continue;
            }
            free -= 1;
            ("ENVOY_FREE", None)
        } else {
            match task {
                DiplomatTask::Returning { arrives_on } => {
                    arrival = arrives_on.to_string();
                    ("RETURNING", None)
                }
                DiplomatTask::AnnexingSubject { subject } => ("ANNEXINTEGRATETITLE", Some(subject)),
                DiplomatTask::ImprovingRelations { target } => {
                    ("IMPROVERELATIONTITLE", Some(target))
                }
                DiplomatTask::FabricatingClaim { target_country, .. } => {
                    ("FABRICATECLAIMTITLE", Some(target_country))
                }
                DiplomatTask::Idle => unreachable!(),
            }
        };
        diplomats.push(&godot::builtin::vdict! {
            "id" => index as i64, "status" => status,
            "arrives_on" => arrival.as_str(),
            "destination" => target.map(|tag| world.display_name(tag)).unwrap_or_default().as_str(),
            "province" => target.and_then(|tag| state.country(tag)?.capital).unwrap_or_default(),
        });
    }
    for index in pool.tasks().len()..pool.tasks().len() + free {
        diplomats.push(&godot::builtin::vdict! {
            "id" => index as i64, "status" => "ENVOY_FREE", "destination" => "", "province" => 0,
            "arrives_on" => "",
        });
    }
    godot::builtin::vdict! {
        "armies" => &armies, "combats" => &combats, "sieges" => &sieges,
        "recruitments" => &recruitments, "fleets" => &fleets, "naval_combats" => &naval_combats,
        "diplomats" => &diplomats,
    }
}

/// 返回侧栏的实际商人任务和空位，金额来自当期预算或联机席位的授权响应。
pub(crate) fn outliner_merchants(
    world: &OpeningWorld,
    tag: &str,
    read_amount: impl Fn(&str, &MerchantAssignment) -> Option<Money>,
) -> Array<VarDictionary> {
    let state = world.state();
    let mut rows = Array::new();
    let Some(country) = state.country(tag) else {
        return rows;
    };
    let free = state
        .merchant_capacity(tag)
        .unwrap_or_default()
        .saturating_sub(country.busy_merchants());
    for (index, (id, assignment)) in country.merchants.iter().enumerate() {
        let steering = matches!(assignment, MerchantAssignment::Steer { .. });
        let amount = read_amount(id, assignment)
            .map(|n| n.to_string())
            .unwrap_or_default();
        let target = match assignment {
            MerchantAssignment::Collect => String::new(),
            MerchantAssignment::Steer { target } => world.display_name(target),
        };
        rows.push(&godot::builtin::vdict! {
            "id" => index as i64, "name" => world.display_name(id).as_str(),
            "amount" => amount.as_str(), "destination" => target.as_str(),
            "province" => state.trade_graph().location(id).unwrap_or_default(),
            "steering" => steering,
        });
    }
    for (index, journey) in country.merchant_journeys.iter().enumerate() {
        let (destination, province, tip, status) =
            crate::tooltip::merchant_journey(world, country.capital, journey);
        rows.push(&godot::builtin::vdict! {
            "id" => (country.merchants.len() + index) as i64, "name" => destination.as_str(),
            "status" => status, "destination" => destination.as_str(), "province" => province,
            "arrives_on" => journey.travel.completes_on.to_string().as_str(),
            "tip" => tip.as_str(), "amount" => "",
        });
    }
    for index in 0..free {
        rows.push(&godot::builtin::vdict! {
            "id" => -1 - index as i64, "name" => "", "amount" => "", "destination" => "",
            "province" => 0, "steering" => false,
        });
    }
    rows
}

/// 按加载顺序解析国家的命名池。Godot 仅在切换席位或重开时取一次。
pub(crate) fn outliner_names(stack: &ContentStack, tag: &str) -> VarDictionary {
    let mut paths = stack
        .list_files("common/country_tags", "txt", false)
        .unwrap_or_default();
    paths.sort_by_cached_key(|path| {
        stack
            .resolve(path)
            .ok()
            .and_then(|file| stack.layers().iter().position(|l| l.id == file.layer_id))
    });
    let country_path = paths.into_iter().rev().find_map(|path| {
        let file = stack.read(path).ok()?;
        let doc = parse_gui_bytes(&file.path, &file.bytes).ok()?;
        doc.properties
            .into_iter()
            .rev()
            .find_map(|field| match field.value {
                UiValue::String(path) | UiValue::Atom(path) if field.key == tag => Some(path),
                _ => None,
            })
    });
    let Some(doc) = country_path
        .and_then(|path| stack.read(format!("common/{path}")).ok())
        .and_then(|file| parse_gui_bytes(&file.path, &file.bytes).ok())
    else {
        return VarDictionary::new();
    };
    let mut result = VarDictionary::new();
    for field in doc.properties {
        if matches!(
            field.key.as_str(),
            "army_names" | "fleet_names" | "leader_names" | "ship_names"
        ) && let UiValue::Array(values) = field.value
        {
            let names: PackedStringArray = values
                .into_iter()
                .filter_map(|value| match value {
                    UiValue::String(name) | UiValue::Atom(name) => {
                        Some(GString::from(name.as_str()))
                    }
                    _ => None,
                })
                .collect();
            result.set(field.key.as_str(), &names);
        } else if field.key == "monarch_names"
            && let UiValue::Object(fields) = field.value
        {
            let names: PackedStringArray = fields
                .into_iter()
                .filter_map(|entry| {
                    let UiValue::Integer(weight) = entry.value else {
                        return None;
                    };
                    (weight > 0).then(|| {
                        GString::from(entry.key.split('#').next().unwrap_or_default().trim())
                    })
                })
                .collect();
            result.set("first_names", &names);
        }
    }
    result
}

pub(crate) fn info(world: &OpeningWorld, country: &str, date: GameDate) -> VarDictionary {
    let state = world.state();
    let mut info = VarDictionary::new();
    let mut armies: Array<VarDictionary> = Array::new();
    let mut strength = 0_u64;
    let mut regiment_count = 0_usize;
    // 按稳定编号列出本国军队，地图上查看其他国家不影响全国总览。
    for army in state
        .army_rows()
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

/// 从本局内容栈读取职业度徽章和外交科技累计值。页面打开时读取一次，缺失的表为空。
pub(crate) fn panel_rules(stack: &ContentStack) -> VarDictionary {
    let mut ranks = std::collections::BTreeMap::new();
    for path in stack
        .list_files("common/professionalism", "txt", false)
        .unwrap_or_default()
    {
        let Ok(file) = stack.read(path) else { continue };
        let Ok(doc) = parse_gui_bytes(&file.path, &file.bytes) else {
            continue;
        };
        for field in doc.properties {
            let UiValue::Object(fields) = field.value else {
                continue;
            };
            let mut sprite = None;
            let mut threshold = None;
            let mut hidden = false;
            for prop in fields {
                match (prop.key.as_str(), prop.value) {
                    ("marker_sprite", UiValue::Atom(name) | UiValue::String(name)) => {
                        sprite = Some(name)
                    }
                    ("army_professionalism", UiValue::Decimal(value)) => {
                        threshold = value.parse::<Money>().ok()
                    }
                    ("army_professionalism", UiValue::Integer(value)) => {
                        threshold = Some(Money::from(value))
                    }
                    ("hidden", UiValue::Bool(value)) => hidden = value,
                    _ => {}
                }
            }
            ranks.remove(&field.key);
            if !hidden && let (Some(level), Some(sprite)) = (threshold, sprite) {
                ranks.insert(field.key, (level, sprite));
            }
        }
    }
    let mut markers = Array::<VarDictionary>::new();
    for (name, (level, sprite)) in ranks {
        markers.push(&godot::builtin::vdict! {
            "name" => name.as_str(), "sprite" => sprite.as_str(), "level" => level.to_string(),
        });
    }
    let mut tech = Array::<VarDictionary>::new();
    if let Ok(file) = stack.read("common/technologies/dip.txt")
        && let Ok(doc) = parse_gui_bytes(&file.path, &file.bytes)
    {
        let mut morale = Money::ZERO;
        let mut width = Money::ZERO;
        let mut naval = std::collections::BTreeMap::<String, Money>::new();
        for field in doc
            .properties
            .into_iter()
            .filter(|field| field.key == "technology")
        {
            if let UiValue::Object(fields) = field.value {
                for prop in fields {
                    let value = match prop.value {
                        UiValue::Integer(value) => Money::from(value),
                        UiValue::Decimal(value) => match value.parse::<Money>() {
                            Ok(number) => number,
                            Err(_) => continue,
                        },
                        _ => continue,
                    };
                    match prop.key.as_str() {
                        "naval_morale" => morale += value,
                        "naval_engagement_width" => width += value,
                        "ship_durability" | "heavy_ship_power" | "light_ship_power"
                        | "galley_power" | "transport_power" => {
                            *naval.entry(prop.key).or_default() += value;
                        }
                        _ => {}
                    }
                }
            }
            let mut row = godot::builtin::vdict! {
                "morale" => morale.normalize().to_string(), "width" => width.normalize().to_string(),
            };
            for (key, value) in &naval {
                row.set(
                    key.as_str(),
                    (*value * Money::from(1000))
                        .normalize()
                        .to_string()
                        .as_str(),
                );
            }
            tech.push(&row);
        }
    }
    godot::builtin::vdict! { "markers" => &markers, "tech" => &tech }
}

/// 返回 `tag` 的军事总览与同组兵种型号，解锁状态与换装命令共用规则。
pub(crate) fn land_models(world: &OpeningWorld, tag: &str) -> VarDictionary {
    use augustus_core::{ModifierKey as Key, MonarchPowerKind, ShipKind, UnitKind};

    let state = world.state();
    let Some(military) = state.country_military(tag) else {
        return VarDictionary::new();
    };
    let modifier = |key| {
        state
            .country_modifier_breakdown(tag, key)
            .map_or(0, |m| m.permille_total)
    };
    let number = |amount: Money| amount.round_dp(3).normalize().to_string();
    let mut regiments = std::collections::BTreeMap::new();
    for army in state
        .army_rows()
        .values()
        .filter(|army| army.country == tag)
    {
        for regiment in &army.regiments {
            *regiments.entry(regiment.kind.id()).or_insert(0_i64) += 1;
        }
    }
    let mut kinds = VarDictionary::new();
    for kind in UnitKind::ALL {
        let mut candidates = Array::<VarDictionary>::new();
        for (model, unlocked) in state.unit_model_catalog(tag, kind) {
            let unit = &model.combat;
            candidates.push(&godot::builtin::vdict! {
                "id" => model.name.as_str(), "level" => i64::from(model.level),
                "unlocked" => unlocked,
                "fire_offensive" => i64::from(unit.offensive_fire),
                "fire_defensive" => i64::from(unit.defensive_fire),
                "shock_offensive" => i64::from(unit.offensive_shock),
                "shock_defensive" => i64::from(unit.defensive_shock),
                "morale_offensive" => i64::from(unit.offensive_morale),
                "morale_defensive" => i64::from(unit.defensive_morale),
            });
        }
        let power = match kind {
            UnitKind::Infantry => Key::InfantryPower,
            UnitKind::Cavalry => Key::CavalryPower,
            UnitKind::Artillery => Key::ArtilleryPower,
        };
        let unit = military.unit(kind);
        let entry = godot::builtin::vdict! {
            "selected" => unit.map_or("", |_| military.unit_name(kind)), "candidates" => &candidates,
            "count" => unit.and_then(|_| regiments.get(kind.id())).copied().unwrap_or_default(),
            "cost" => number(unit.map_or(Money::ZERO, |_| military::overview_cost(state, tag, kind))),
            "fire" => number(unit.map_or(Money::ZERO, |unit| unit.fire_damage)),
            "shock" => number(unit.map_or(Money::ZERO, |unit| unit.shock_damage)),
            "power" => unit.map_or(0, |_| modifier(power)),
        };
        kinds.set(kind.id(), &entry);
    }
    let mut ships = std::collections::BTreeMap::new();
    for fleet in state.fleets().values().filter(|fleet| fleet.country == tag) {
        for name in fleet.ships.values() {
            if let Some(model) = state.ship_definition(name) {
                *ships.entry(model.kind).or_insert(0_i64) += 1;
            }
        }
    }
    for (slot, kind) in [
        ("ship1", ShipKind::Heavy),
        ("ship2", ShipKind::Light),
        ("ship3", ShipKind::Galley),
        ("ship4", ShipKind::Transport),
    ] {
        let model = state.ship_model(tag, kind);
        let entry = godot::builtin::vdict! {
            "selected" => model.map_or("", |ship| ship.id.as_str()),
            "count" => ships.get(&kind).copied().unwrap_or_default(),
            "cost" => number(model.map_or(Money::ZERO, |ship| ship.cost)),
            "fire" => model.map_or(0, |ship| ship.cannons),
            "shock" => model.map_or(0, |ship| ship.hull),
        };
        kinds.set(slot, &entry);
    }
    let country = state.country(tag).expect("军事配置所属国家已注册");
    let discipline = (1000 + modifier(Key::Discipline)).max(0);
    let mut active = PackedInt64Array::new();
    let mut inactive = PackedInt64Array::new();
    for id in state.owned_land_provinces(tag) {
        let Some(province) = state.province(id) else {
            continue;
        };
        if province.controller.as_deref() == Some(tag)
            && (province.fort_mothballed
                || state
                    .province_monthly_fort_maintenance(id)
                    .is_some_and(|n| n > Money::ZERO))
        {
            if province.fort_mothballed {
                inactive.push(i64::from(id));
            } else {
                active.push(i64::from(id));
            }
        }
    }
    godot::builtin::vdict! {
        "kinds" => &kinds,
        "country" => tag,
        "unit_group" => military.unit_group.as_str(),
        "level" => i64::from(military.level),
        "dip_level" => country.technology_level(MonarchPowerKind::Dip).unwrap_or_default(),
        "morale" => number(Money::new(i64::from(state.country_morale_milli(tag)), 3)),
        "tactics" => number(military.tactics),
        "width" => i64::from(military.width),
        "discipline" => discipline,
        "defensiveness" => modifier(Key::Defensiveness),
        "siegeability" => modifier(Key::SiegeAbility),
        "cavalry_ratio" => state.allowed_cavalry_ratio(tag),
        "naval_morale_factor" => (1000 + modifier(Key::NavalMoraleModifier)).max(0),
        "land_limit" => state.country_land_force_limit(tag).unwrap_or_default() as i64,
        "naval_limit" => state.country_naval_force_limit(tag).unwrap_or_default() as i64,
        "professionalism" => number(state.army_professionalism(tag)),
        "professionalism_cap" => number(state.military_rules().max_army_professionalism),
        "active_forts" => &active, "inactive_forts" => &inactive,
    }
}
