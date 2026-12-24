// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{EventKind, SimulationEvent, UnitKind};
use augustus_eu4::world::OpeningWorld;
use serde_json::{Value, json};

pub(super) fn involves_player(event: &EventKind, player: Option<&str>) -> bool {
    matches!(event, EventKind::BattleEnded { countries, .. }
        if player.is_some_and(|tag| countries.iter().any(|country| country == tag)))
}

pub(super) fn report(world: &OpeningWorld, event: &SimulationEvent, player: &str) -> Option<Value> {
    let EventKind::BattleEnded {
        battle_id,
        province,
        side_countries,
        winner_side,
        losses,
        ..
    } = &event.kind
    else {
        return None;
    };
    let ours = side_countries
        .iter()
        .position(|countries| countries.iter().any(|tag| tag == player))?;
    let sides = [ours, 1 - ours].map(|side| {
        json!({
            "countries": country_rows(world, &side_countries[side]),
            "losses": losses[side],
        })
    });
    Some(json!({
        "id": battle_id,
        "province": province,
        "province_name": world.province_name(*province),
        "date": event.date.to_string(),
        "won": winner_side.map(|side| usize::from(side) == ours),
        "sides": sides,
    }))
}

pub(super) fn active(world: &OpeningWorld, player: &str, army_id: u32) -> Option<Value> {
    let state = world.state();
    let army = state
        .army_rows()
        .get(&army_id)
        .filter(|army| army.country == player)?;
    let battle = state.battle(army.battle_id()?)?;
    let morale = state.battle_morale(battle.id())?;
    let side = |index: usize| {
        let mut countries = Vec::new();
        let mut strength = [0_u64; 3];
        for army in battle
            .side_armies(index)
            .iter()
            .filter_map(|id| state.army_rows().get(id))
        {
            if !countries.contains(&army.country) {
                countries.push(army.country.clone());
            }
            for (slot, kind) in [UnitKind::Infantry, UnitKind::Cavalry, UnitKind::Artillery]
                .into_iter()
                .enumerate()
            {
                strength[slot] += army.composition(kind).1;
            }
        }
        json!({
            "countries": country_rows(world, &countries),
            "strength": strength,
            "morale": morale[index].0,
            "max_morale": morale[index].1,
        })
    };
    Some(json!({
        "id": battle.id(),
        "province_name": world.province_name(battle.province()),
        "fire_phase": battle.is_fire_phase(),
        "attacker": side(1),
        "defender": side(0),
    }))
}

fn country_rows(world: &OpeningWorld, tags: &[String]) -> Vec<Value> {
    tags.iter()
        .map(|tag| json!({"tag": tag, "name": world.display_name(tag)}))
        .collect()
}
