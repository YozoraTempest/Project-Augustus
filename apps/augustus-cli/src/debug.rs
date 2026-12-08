// SPDX-License-Identifier: GPL-3.0-only

//! 把核心世界整理成调试服务使用的 JSON。命令仍调用玩家使用的接口。

use augustus_core::{
    Army, Command, DayAdvance, GameDate, Money, MonthlyBudget, PeaceSheet, Province, Simulation,
    UnitKind, War, World, format_warscore_milli,
};
use serde_json::{Value, json};

pub fn clock_report(simulation: &Simulation) -> Value {
    let clock = simulation.clock();
    json!({
        "date": clock.date().to_string(),
        "paused": clock.is_paused(),
        "speed": clock.speed().multiplier(),
    })
}

pub fn country_report(world: &World, tag: &str, name: &str) -> Result<Value, String> {
    let country = world.country(tag).ok_or("请选择有效的国家")?;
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
        "stability": country.stability,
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
        "wars": wars,
        "truces": truces,
    }))
}

pub fn province_report(
    world: &World,
    id: u32,
    name: &str,
    date: GameDate,
) -> Result<Value, String> {
    let province = world.province(id).ok_or("请选择有效的省份")?;
    Ok(json!({
        "id": id,
        "name": name,
        "kind": province_kind(province),
        "owner": province.owner,
        "controller": province.controller,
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
            "phase_days": world.siege_phase_days(),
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
    }))
}

pub fn army_report(world: &World, id: u32, date: GameDate) -> Result<Value, String> {
    let army = world.armies().get(&id).ok_or("请选择有效的军队")?;
    Ok(army_value(world, army, date))
}

pub fn armies_report(world: &World, tag: Option<&str>, date: GameDate) -> Result<Value, String> {
    if let Some(tag) = tag {
        world.country(tag).ok_or("请选择有效的国家")?;
    }
    let armies: Vec<_> = world
        .armies()
        .values()
        .filter(|army| tag.is_none_or(|tag| army.country == tag))
        .map(|army| army_value(world, army, date))
        .collect();
    Ok(json!({ "armies": armies }))
}

pub fn battle_report(world: &World, id: u32) -> Result<Value, String> {
    let battle = world.battle(id).ok_or("没有这场战斗")?;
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
) -> Result<Value, String> {
    world
        .peace_sheet(country, enemy, date)
        .map(|sheet| peace_value(&sheet))
        .map_err(|error| error.to_string())
}

pub fn declare_war(
    world: &mut World,
    player: &str,
    defender: &str,
    date: GameDate,
) -> Result<Value, String> {
    world
        .execute(
            Command::DeclareWar {
                attacker: player.to_owned(),
                defender: defender.to_owned(),
            },
            date,
        )
        .map_err(|error| format!("{}: {}", error.error_code(), error))?;
    Ok(json!({ "ok": true }))
}

pub fn move_army(
    world: &mut World,
    player: &str,
    id: u32,
    destination: u32,
    date: GameDate,
) -> Result<Value, String> {
    world
        .execute(
            Command::MoveArmy {
                country: player.to_owned(),
                army_id: id,
                destination,
            },
            date,
        )
        .map_err(|error| format!("{}: {}", error.error_code(), error))?;
    Ok(json!({ "ok": true }))
}

pub fn stop_army(
    world: &mut World,
    player: &str,
    id: u32,
    date: GameDate,
) -> Result<Value, String> {
    world
        .execute(
            Command::StopArmy {
                country: player.to_owned(),
                army_id: id,
            },
            date,
        )
        .map_err(|error| format!("{}: {}", error.error_code(), error))?;
    Ok(json!({ "ok": true }))
}

pub fn retreat_army(
    world: &mut World,
    player: &str,
    id: u32,
    date: GameDate,
) -> Result<Value, String> {
    world
        .execute(
            Command::RetreatArmy {
                country: player.to_owned(),
                army_id: id,
            },
            date,
        )
        .map_err(|error| format!("{}: {}", error.error_code(), error))?;
    Ok(json!({ "ok": true }))
}

pub fn recruit(
    world: &mut World,
    player: &str,
    province: u32,
    kind: &str,
    date: GameDate,
) -> Result<Value, String> {
    let kind = match kind {
        "infantry" => UnitKind::Infantry,
        "cavalry" => UnitKind::Cavalry,
        _ => return Err("请选择步兵或骑兵".to_owned()),
    };
    world
        .execute(
            Command::StartRecruitment {
                country: player.to_owned(),
                province,
                kind,
            },
            date,
        )
        .map_err(|error| format!("{}: {}", error.error_code(), error))?;
    Ok(json!({ "ok": true }))
}

pub fn cancel_recruitment(
    world: &mut World,
    player: &str,
    province: u32,
    order_id: u32,
    date: GameDate,
) -> Result<Value, String> {
    world
        .execute(
            Command::CancelRecruitment {
                country: player.to_owned(),
                province,
                order_id: u64::from(order_id),
            },
            date,
        )
        .map_err(|error| format!("{}: {}", error.error_code(), error))?;
    Ok(json!({ "ok": true }))
}

pub fn make_peace(
    world: &mut World,
    player: &str,
    enemy: &str,
    provinces: &[u32],
    date: GameDate,
) -> Result<Value, String> {
    world
        .execute(
            Command::MakePeace {
                proposer: player.to_owned(),
                target: enemy.to_owned(),
                provinces: provinces.to_owned(),
            },
            date,
        )
        .map_err(|error| format!("{}: {}", error.error_code(), error))?;
    Ok(json!({ "ok": true }))
}

pub fn advance(
    simulation: &mut Simulation,
    world: &mut World,
    days: u32,
    player: &str,
) -> DayAdvance {
    simulation.advance_days(world, days, Some(player))
}

fn army_value(world: &World, army: &Army, date: GameDate) -> Value {
    let military = world.country_military(&army.country);
    let max_morale = military
        .and_then(|military| military.morale_milli())
        .or_else(|| world.military_rules().combat.morale_milli());
    let (infantry, infantry_strength) = army.composition(UnitKind::Infantry);
    let (cavalry, cavalry_strength) = army.composition(UnitKind::Cavalry);
    json!({
        "id": army.id(),
        "country": army.country,
        "province": army.province,
        "strength": army.strength(),
        "military_level": military.map(|military| military.level),
        "unit_group": military.map(|military| &military.unit_group),
        "morale": max_morale.map(|max| army.average_morale(max)),
        "regiments": army.regiments.iter().map(|regiment| json!({
            "kind": match regiment.kind {
                UnitKind::Infantry => "infantry",
                UnitKind::Cavalry => "cavalry",
            },
            "unit": regiment.unit,
            "strength": regiment.strength,
        })).collect::<Vec<_>>(),
        "infantry": { "regiments": infantry, "strength": infantry_strength },
        "cavalry": { "regiments": cavalry, "strength": cavalry_strength },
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

fn battle_value(battle: &augustus_core::Battle) -> Value {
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

fn war_value(war: &War) -> Value {
    json!({
        "id": war.id(),
        "attacker": war.attacker(),
        "defender": war.defender(),
        "started_on": war.started_on().to_string(),
    })
}

fn peace_value(sheet: &PeaceSheet) -> Value {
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
        "fort_maintenance": money(budget.fort_maintenance),
        "loan_interest": money(budget.loan_interest),
        "army_maintenance": money(budget.army_maintenance),
        "balance": money(budget.balance()),
    })
}

fn province_kind(province: &Province) -> &'static str {
    use augustus_core::ProvinceKind;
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use augustus_core::{
        BuildingDefinition, CombatRules, Country, Development, GameDate, LandConnection,
        ManpowerRules, MilitaryRules, Money, Province, ProvinceKind, SAVE_SCHEMA_VERSION,
        SaveCodec, SaveCodecError, Simulation, World,
    };

    use super::{country_report, declare_war, move_army};

    fn rules() -> MilitaryRules {
        MilitaryRules {
            infantry_cost: Money::from(10),
            cavalry_cost: Money::from(25),
            infantry_days: 60,
            cavalry_days: 90,
            infantry_speed: Money::from(1),
            cavalry_speed: Money::from(1),
            recruitment_full_refund_progress: Money::new(1, 1),
            land_maintenance_factor: Money::ZERO,
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ZERO,
            supply_base: 6,
            base_land_forcelimit: Money::ZERO,
            development_land_forcelimit: Money::ZERO,
            land_forcelimit_extra_cost_factor: Money::ZERO,
            goods_land_forcelimit: BTreeMap::new(),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ZERO,
            starting_army_size_at_war: Money::ZERO,
            manpower: ManpowerRules {
                base_capacity: 1_000,
                per_development: 0,
                recovery_months: 10,
                minimum_monthly: 1,
                infantry_cost: 1_000,
                cavalry_cost: 1_000,
            },
            combat: CombatRules::baseline(),
        }
    }

    fn owned(tag: &str) -> Province {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.to_owned());
        province.controller = Some(tag.to_owned());
        province.development = Development {
            tax: Some(1),
            production: Some(1),
            manpower: Some(1),
        };
        province
    }

    fn sample() -> (World, Simulation) {
        let world = World::new(
            [Country::new("AAA"), Country::new("BBB")],
            BTreeMap::from([(1, owned("AAA")), (2, owned("BBB"))]),
            [1, 2],
            Vec::<BuildingDefinition>::new(),
            rules(),
            Vec::<LandConnection>::new(),
        )
        .unwrap();
        let simulation = Simulation::new(GameDate::new(1444, 11, 11).unwrap());
        (world, simulation)
    }

    #[test]
    fn save_codec_rejects_unknown_schema() {
        let error = SaveCodec::decode_json(br#"{"schema_version":42}"#).unwrap_err();
        assert!(matches!(
            error,
            SaveCodecError::UnsupportedSchemaVersion {
                found: 42,
                expected: SAVE_SCHEMA_VERSION
            }
        ));
    }

    #[test]
    fn country_query_and_illegal_commands_do_not_need_eu4_files() {
        let (mut world, simulation) = sample();
        let date = simulation.clock().date();
        let country = country_report(&world, "AAA", "Aaa").unwrap();
        assert_eq!(country["tag"], "AAA");
        assert_eq!(country["name"], "Aaa");
        assert_eq!(country["treasury"], "0");
        assert!(country_report(&world, "ZZZ", "缺失").is_err());

        let error = move_army(&mut world, "AAA", 9, 2, date).unwrap_err();
        assert_eq!(error, "movement.unknown_army: unknown army");
        let error = declare_war(&mut world, "AAA", "AAA", date).unwrap_err();
        assert_eq!(error, "war.self_target: attacker and defender must differ");
        assert!(world.wars_of("AAA").next().is_none());
    }
}
