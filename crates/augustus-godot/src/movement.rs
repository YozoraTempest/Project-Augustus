// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Army, ArmyMovement, GameDate, MilitaryRules, UnitKind, World};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

/// 路段会触发战斗，或在敌方控制的终点停驻时标为进攻；迷雾中的敌军不通过箭头暴露。
pub(crate) fn attack_legs(state: &World, army: &Army, movement: &ArmyMovement) -> Vec<u8> {
    let sight = state.player_visibility();
    let mut flags = vec![0; movement.legs().len()];
    if army.is_retreating() || army.is_exiled() {
        return flags;
    }
    for (index, leg) in movement
        .legs()
        .iter()
        .enumerate()
        .skip(movement.leg_index())
    {
        let final_leg = index + 1 == movement.legs().len();
        let control_enemy = final_leg
            && state
                .province(leg.to)
                .and_then(|p| p.controller.as_deref())
                .is_some_and(|tag| state.at_war(&army.country, tag));
        let enemy_army = (sight.is_empty() || sight.get(leg.to as usize) == Some(&2))
            && state.armies().values().any(|other| {
                other.province == leg.to
                    && !other.is_retreating()
                    && !other.is_exiled()
                    && state.at_war(&army.country, &other.country)
            });
        flags[index] = u8::from(control_enemy || enemy_army);
    }
    flags
}

pub(crate) fn details(
    world: &OpeningWorld,
    movement: &ArmyMovement,
    date: GameDate,
) -> VarDictionary {
    let mut info = VarDictionary::new();
    let current = movement.current_leg();
    info.set("from", i64::from(current.from));
    info.set("to", i64::from(current.to));
    info.set("from_name", world.province_name(current.from).as_str());
    info.set("to_name", world.province_name(current.to).as_str());
    info.set("destination", i64::from(movement.destination()));
    info.set(
        "destination_name",
        world.province_name(movement.destination()).as_str(),
    );
    info.set("started_on", movement.started_on().to_string().as_str());
    info.set("arrives_on", movement.arrives_on().to_string().as_str());
    info.set("days_remaining", i64::from(movement.days_remaining(date)));
    info.set("progress", movement.progress(date) * 100.0);
    info.set("leg_index", movement.leg_index() as i64);
    info.set("leg_progress", current.progress(date) * 100.0);
    info.set(
        "leg_days",
        i64::from(current.started_on.days_until(current.arrives_on)),
    );
    info.set("leg_arrives_on", current.arrives_on.to_string().as_str());
    let mut route: Array<VarDictionary> = Array::new();
    for leg in movement.legs() {
        let mut details = VarDictionary::new();
        details.set("from_name", world.province_name(leg.from).as_str());
        details.set("to_name", world.province_name(leg.to).as_str());
        details.set("from_position", anchor(world, leg.from));
        details.set("to_position", anchor(world, leg.to));
        route.push(&details);
    }
    info.set("route", &route);
    info
}

pub(crate) fn anchor(world: &OpeningWorld, province: u32) -> Vector2 {
    let [x, y] = world
        .map()
        .province_anchor(province)
        .expect("军队省份存在于地图");
    Vector2::new(x as f32 + 0.5, y as f32 + 0.5)
}

pub(crate) fn neighbors(world: &OpeningWorld, province: u32) -> Array<VarDictionary> {
    let mut neighbors = Array::new();
    if let Some(connections) = world.state().land_neighbors(province) {
        // 邻省列表没有选定军队，天数按步兵速度估算。具体命令使用该军队的最慢兵种。
        let speed = world.state().military_rules().speed(UnitKind::Infantry);
        for (&id, &distance) in connections {
            let mut info = VarDictionary::new();
            info.set("province", i64::from(id));
            info.set("name", world.province_name(id).as_str());
            info.set(
                "days",
                i64::from(MilitaryRules::travel_days(distance, speed)),
            );
            info.set("position", anchor(world, id));
            neighbors.push(&info);
        }
    }
    neighbors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_bridge::tests::{date, world};
    use serde_json::json;

    #[test]
    fn only_attacks_the_hostile_stop_and_retreat_stays_non_attack() {
        let date = date();
        let mut world = world(3);
        let march: ArmyMovement = serde_json::from_value(json!({
            "leg_index": 0,
            "legs": [
                {"from": 1, "to": 2, "started_on": date, "arrives_on": date.checked_add_days(1).unwrap()},
                {"from": 2, "to": 3, "started_on": date.checked_add_days(1).unwrap(), "arrives_on": date.checked_add_days(2).unwrap()}
            ]
        })).unwrap();
        let army = |retreating| -> Army {
            serde_json::from_value(json!({
                "id": 1, "country": "BBB", "province": 1,
                "regiments": [], "retreating": retreating
            }))
            .unwrap()
        };
        assert_eq!(attack_legs(&world, &army(false), &march), [0, 0]);
        world.declare_war("BBB", "AAA", date).unwrap();
        assert_eq!(attack_legs(&world, &army(false), &march), [0, 1]);
        assert_eq!(attack_legs(&world, &army(true), &march), [0, 0]);
    }
}
