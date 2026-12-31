// SPDX-License-Identifier: GPL-3.0-only

//! JSON projections of the core state for MCP observations.

use crate::{
    Army, GameDate, Money, MonthlyBudget, PeaceSheet, Province, Simulation, UnitKind, War, World,
    format_warscore_milli,
};
use serde_json::{Value, json};

use crate::script::Evaluator;
pub fn decisions(eval: Evaluator<'_>, t: &str) -> Value {
    let world = eval.world;
    let mut items: Vec<_> = world
        .script_catalog()
        .decisions
        .values()
        .filter_map(|d| {
            let (visible, enabled) = eval.decision_status(t, d);
            visible.then_some((d, enabled))
        })
        .collect();
    items.sort_by_key(|(d, _)| !d.major);
    Value::Array(
        items
            .iter()
            .map(|(d, enabled)| {
                json!({
                "id": d.id, "title_key": d.title_key, "desc_key": d.desc_key,
                "major": d.major, "can_enact": enabled
                })
            })
            .collect(),
    )
}

pub fn pending_events(eval: Evaluator<'_>, t: &str) -> Value {
    let world = eval.world;
    json!(
        world
            .script_state()
            .pending_events
            .iter()
            .filter(|p| p.target_country == t)
            .map(|p| {
                let mut v = json!(p);
                v["legal_options"] = json!(eval.legal_options(p));
                v
            })
            .collect::<Vec<_>>()
    )
}

pub fn custom_gui(
    eval: Evaluator<'_>,
    t: &str,
    names: Vec<String>,
    country: Option<&str>,
    province: Option<u32>,
) -> Value {
    let world = eval.world;
    let mut out = json!({});
    for name in names {
        if let Some(def) = world.script_catalog().custom_guis.get(&name)
            && let Ok((_, visible, enabled)) = eval.custom_gui_status(t, def, country, province)
        {
            out[name] = json!({
                "visible": visible, "enabled": enabled, "label_key": def.label_key,
                "hint_key": def.hint_key, "picture_key": def.picture_key
            });
        }
    }
    out
}

pub fn clock_report(simulation: &Simulation) -> Value {
    let clock = simulation.clock();
    json!({
        "date": clock.date().to_string(),
        "paused": clock.is_paused(),
        "speed": clock.speed().level(),
    })
}

/// 政府机制轻量摘要；仅在读取本国席位时附带，避免向他国或观察者泄露私有资源。
pub fn government_mechanics_report(
    world: &World,
    tag: &str,
    own: bool,
    date: GameDate,
) -> Option<Value> {
    if !own || world.country(tag).is_none() {
        return None;
    }
    let humans = [tag];
    let summary =
        crate::query::build_government_mechanics_summary(world, tag, date, Some(&humans), false);
    serde_json::to_value(summary).ok()
}

/// 信仰资源轻量摘要；只向当前玩家本国附带，不含焦点报价或分项明细。
pub fn faith_resources_report(world: &World, tag: &str, own: bool) -> Option<Value> {
    if !own || world.country(tag).is_none() {
        return None;
    }
    let summary = crate::query::build_faith_resources_summary(world, tag);
    serde_json::to_value(summary).ok()
}

/// 国家政策轻量摘要；只向当前玩家本国附带，不含候选列表、逐动作报价或私有明细。
pub fn policies_report(world: &World, tag: &str, own: bool, date: GameDate) -> Option<Value> {
    if !own || world.country(tag).is_none() {
        return None;
    }
    let summary = crate::query::build_policies_summary(world, tag, date);
    serde_json::to_value(summary).ok()
}

/// 政府状态报告；余额、费用、分项与预计日期仅向本国座位给出。
pub fn government_report(
    world: &World,
    tag: &str,
    own: bool,
    date: GameDate,
) -> Result<Value, String> {
    if world.country(tag).is_none() {
        return Err("Unknown country".to_owned());
    }
    if own {
        return Ok(json!(crate::query::build_government_summary(
            world, tag, date
        )));
    }
    let government = world.government(tag);
    Ok(json!({
        "country": tag,
        "has_government_content": world.has_government_content(),
        "government_kind": government.map(|government| government.kind.clone()),
        "base_rank": government.map(|government| government.base_rank),
        "effective_rank": world.effective_rank(tag),
        "reform_level": world.reform_level(tag),
        "tier_count": government.map(|government| government.tier_count()),
        "legacy": government.and_then(|government| government.legacy.clone()),
        "slots": government.map(|government| government.slots.clone()),
    }))
}

pub fn country_report(world: &World, tag: &str, name: &str) -> Result<Value, String> {
    let country = world.country(tag).ok_or("Unknown country")?;
    let budget = world.country_monthly_budget(tag).map(budget_value);
    let wars: Vec<_> = world.wars_of(tag).map(war_value).collect();
    let truces: Vec<_> = world
        .truces_of(tag)
        .map(|truce| {
            json!({
                "countries": truce.countries(),
                "until": truce.until().to_string(),
            })
        })
        .collect();
    Ok(json!({
        "tag": country.tag(),
        "name": name,
        "capital": country.capital,
        "treasury": money(country.finances.treasury()),
        "monarch_power": country.monarch_power,
    "institutions":world.institutions().country_embraced.get(tag),
    "institution_origins":world.institutions().origins,
        "stability": country.stability,
        "current_age":world.ages().current_age,
        "transition_started_on":world.ages().transition_started_on,
        "age":world.ages().countries.get(tag).cloned().unwrap_or_default(),
        "absolutism_milli":country.absolutism_milli,
        "max_absolutism":world.max_absolutism(tag),
        "absolutism_active":world.is_absolutism_active(),
        "active_disaster":world.disasters().active.get(tag),
        "disaster_progress":world.disasters().progress.get(tag),
        "overextension_permille": world.country_overextension_permille(tag),
        "army_maintenance_permille": country.finances.army_maintenance_permille(),
        "loans": country.finances.loans(),
        "bankrupt_until": country.finances.bankrupt_until(),
        "manpower": world.country_manpower(tag).map(|summary| json!({
            "available": summary.available,
            "capacity": summary.capacity,
            "monthly_recovery": summary.monthly_recovery,
        })),
        "land_force_limit": world.country_land_force_limit(tag),
        "military": world.country_military(tag).map(|military| json!({
            "level": military.level,
            "technology_group": military.technology_group,
            "unit_group": military.unit_group,
            "infantry_unit": military.infantry_unit,
            "cavalry_unit": military.cavalry_unit,
            "max_morale": money(military.max_morale),
            "tactics": money(military.tactics),
            "width": military.width,
            "infantry_fire": money(military.infantry.fire_damage),
            "infantry_shock": money(military.infantry.shock_damage),
            "cavalry_fire": military.cavalry.as_ref().map(|unit| money(unit.fire_damage)),
            "cavalry_shock": military.cavalry.as_ref().map(|unit| money(unit.shock_damage)),
        })),
        "budget": budget,
        "last_month_settlement": country.finances.last_settlement(),
        "wars": wars,
        "truces": truces,
    }))
}

pub fn colonies(world: &World, tag: &str) -> Value {
    let rules = world.colony_rules();
    let state = world.colonies();
    let active: Vec<_> = state
        .active_colonies
        .iter()
        .filter(|(_, c)| c.owner == tag)
        .map(|(&id, c)| {
            json!({
            "province_id": id,
            "progress": c,
            "annual_growth": world.colony_annual_growth(id),
            "placement_chance_bp": world.placement_chance_bp(id),
            "trade_good": world.province(id).and_then(|p|p.trade_good.as_ref()),
            })
        })
        .collect();
    let targets: Vec<_> = world
        .colonial_targets(tag)
        .into_iter()
        .map(|(id, d)| json!({"province_id":id,"distance":d,"natives":world.native_population(id)}))
        .collect();
    let capacity = world.colonist_capacity(tag);
    let tasks = state.tasks(tag);
    json!({
    "tag": tag,
    "native_policy":world.native_policy(tag),
    "capacity": capacity,
    "free": capacity.saturating_sub(tasks.len() as u32),
    "tasks": tasks,
    "range": world.effective_colonial_range(tag),
    "active_colonies": active,
    "maintenance": money(world.colony_maintenance(tag)),
    "targets": targets,
    "native_groups": rules.native_groups.len(),
    "colonial_regions": rules.regions.values().collect::<std::collections::BTreeSet<_>>().len()
    })
}
pub fn province_report(
    world: &World,
    id: u32,
    name: &str,
    date: GameDate,
) -> Result<Value, String> {
    let province = world.province(id).ok_or("Unknown province")?;
    let mut report = json!({
        "id": id,
        "name": name,
        "kind": province_kind(province),
        "owner": province.owner,
        "controller": province.controller,
        "is_city": world.is_city(id),
        "trade_good": province.trade_good,
        "culture": province.culture,
        "religion": province.religion,
        "colony": world.colonies().active_colonies.get(&id),
        "native_population": world.native_population(id),
        "colonial_region": world.colony_rules().regions.get(&id),
        "institution_progress": world.institutions().province_progress.get(&id),
        "development": {
            "tax": province.development.tax,
            "production": province.development.production,
            "manpower": province.development.manpower,
        },
        "buildings": province.buildings,
        "cores": province.cores,
        "coring": province.coring,
        "local_autonomy_milli": province.local_autonomy_milli,
        "effective_autonomy_milli": world.province_effective_autonomy_milli(id),
        "tax": world.province_monthly_tax(id).map(money),
        "production": world.province_monthly_production(id).map(money),
        "fort_maintenance": world.province_monthly_fort_maintenance(id).map(money),
        "construction": province.construction.as_ref().map(|project| json!({
            "building": project.building,
            "country": project.country,
            "completes_on": project.completes_on.to_string(),
        })),
        "occupation": province.occupation.as_ref().map(|progress| json!({
            "occupier": progress.occupier,
            "days": progress.days,
        })),
        "fort_level": world.province_fort_level(id),
        "garrison": province.garrison,
        "garrison_cap": world.province_garrison_cap(id),
        "fort_mothballed": province.fort_mothballed,
        "siege_required_men": world.siege_required_men(id),
        "besieging_men": world.besieging_men(id),
        "siege": province.siege.as_ref().map(|progress| json!({
            "besieger": progress.besieger,
            "days": progress.days,
            "phase_days": world.siege_phase_days(id),
            "status": progress.status,
            "breaches": progress.breaches,
            "last_roll": progress.last_roll,
            "last_result": progress.last_result.map(|result| result.label()),
        })),
        "combat": world.province_combat_status(id),
        "recruitment": world.recruitment_queue(id).iter().map(|order| json!({
            "id": order.id(),
            "country": order.country,
            "kind": order.kind.id(),
            "started_on": order.started_on.to_string(),
            "completes_on": order.completes_on.to_string(),
            "progress": order.progress(date),
        })).collect::<Vec<_>>(),
    });
    report["building_fort_levels"] = json!(world.building_fort_levels(id));
    report["garrison_growth_rate"] = json!(world.garrison_growth_rate(id));
    Ok(report)
}

pub fn army_report(world: &World, id: u32, date: GameDate) -> Result<Value, String> {
    let army = world.army_rows().get(&id).ok_or("Unknown army")?;
    Ok(army_value(world, army, date))
}

pub fn armies_report(world: &World, tag: Option<&str>, date: GameDate) -> Result<Value, String> {
    if let Some(tag) = tag {
        world.country(tag).ok_or("Unknown country")?;
    }
    let armies: Vec<_> = world
        .army_rows()
        .values()
        .filter(|army| tag.is_none_or(|tag| army.country == tag))
        .map(|army| army_value(world, army, date))
        .collect();
    Ok(json!({ "armies": armies }))
}

pub fn battle_report(world: &World, id: u32) -> Result<Value, String> {
    let battle = world.battle(id).ok_or("Unknown battle")?;
    Ok(battle_value(battle))
}

pub fn battles_report(world: &World) -> Value {
    json!({
        "battles": world.battles().values().map(battle_value).collect::<Vec<_>>(),
    })
}

pub fn peace_report(
    world: &World,
    country: &str,
    enemy: &str,
    date: GameDate,
) -> Result<Value, crate::PeaceError> {
    world
        .peace_sheet(country, enemy, date)
        .map(|sheet| peace_value(&sheet))
}

fn army_value(world: &World, army: &Army, date: GameDate) -> Value {
    let military = world.country_military(&army.country);
    let max_morale = military
        .and_then(|military| military.morale_milli())
        .or_else(|| world.military_rules().combat.morale_milli());
    let (infantry, infantry_strength) = army.composition(UnitKind::Infantry);
    let (cavalry, cavalry_strength) = army.composition(UnitKind::Cavalry);
    let (artillery, artillery_strength) = army.composition(UnitKind::Artillery);
    json!({
        "id": army.id(),
        "country": army.country,
        "province": army.province,
        "strength": army.strength(),
        "military_level": military.map(|military| military.level),
        "unit_group": military.map(|military| &military.unit_group),
        "morale": max_morale.map(|max| army.average_morale(max)),
        "regiments": army.regiments.iter().map(|regiment| json!({
            "kind": regiment.kind.id(),
            "unit": regiment.unit,
            "strength": regiment.strength,
        })).collect::<Vec<_>>(),
        "infantry": { "regiments": infantry, "strength": infantry_strength },
        "cavalry": { "regiments": cavalry, "strength": cavalry_strength },
        "artillery": { "regiments": artillery, "strength": artillery_strength },
        "retreating": army.is_retreating(),
        "exiled": army.is_exiled(),
        "battle_id": army.battle_id(),
        "combat": world.army_combat_status(army.id()),
        "movement": army.movement.as_ref().map(|movement| json!({
            "destination": movement.destination(),
            "arrives_on": movement.arrives_on().to_string(),
            "days_remaining": movement.days_remaining(date),
        })),
    })
}

pub(super) fn battle_value(battle: &crate::Battle) -> Value {
    json!({
        "id": battle.id(),
        "province": battle.province(),
        "started_on": battle.started_on().to_string(),
        "elapsed_days": battle.elapsed_days(),
        "attacker_armies": battle.side_armies(0),
        "defender_armies": battle.side_armies(1),
        "attacker_losses": battle.strength_lost(0),
        "defender_losses": battle.strength_lost(1),
    })
}

pub(super) fn war_value(war: &War) -> Value {
    json!({
        "id": war.id(),
        "attacker": war.attacker(),
        "defender": war.defender(),
        "started_on": war.started_on().to_string(),
    })
}

pub(super) fn peace_value(sheet: &PeaceSheet) -> Value {
    json!({
        "score": format_warscore_milli(sheet.score.total_milli),
        "score_milli": sheet.score.total_milli,
        "battle_score": format_warscore_milli(sheet.score.battle_milli),
        "occupation_score": format_warscore_milli(sheet.score.occupation_milli),
        "white_peace": {
            "accepted": sheet.white_peace.accepted,
            "reason": sheet.white_peace.reason,
            "truce_until": sheet.white_peace.truce_until.to_string(),
        },
        "provinces": sheet.provinces.iter().map(|province| json!({
            "id": province.province,
            "development": province.development,
            "cost": format_warscore_milli(province.cost_milli),
            "capital": province.capital,
            "controlled_by_offerer": province.controlled_by_offerer,
        })).collect::<Vec<_>>(),
    })
}

fn budget_value(budget: MonthlyBudget) -> Value {
    json!({
           "tax": money(budget.tax),
           "production": money(budget.production),
           "colony_maintenance":money(budget.colony_maintenance),
           "missionary_maintenance":money(budget.missionary_maintenance),
    "advisor_salaries":money(budget.advisor_salaries),
    "fort_maintenance": money(budget.fort_maintenance),
           "loan_interest": money(budget.loan_interest),
           "army_maintenance": money(budget.army_maintenance),
           "balance": money(budget.balance()),
       })
}

fn province_kind(province: &Province) -> &'static str {
    use crate::ProvinceKind;
    match province.kind {
        ProvinceKind::Land => "land",
        ProvinceKind::Sea => "sea",
        ProvinceKind::Lake => "lake",
        ProvinceKind::Wasteland => "wasteland",
    }
}

fn money(value: Money) -> String {
    value.to_string()
}
