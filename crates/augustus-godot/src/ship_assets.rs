// SPDX-License-Identifier: GPL-3.0-only

use crate::soldier_assets::SoldierAssets;
use augustus_core::Fleet;
use augustus_eu4::{assets::ships::representative, world::OpeningWorld};
use godot::prelude::*;

fn model_name<'a>(world: &'a OpeningWorld, fleet: &Fleet) -> Option<&'a str> {
    representative(fleet, |name| world.state().ship_definition(name)).map(|ship| ship.id.as_str())
}

pub(crate) fn spec(assets: &SoldierAssets, world: &OpeningWorld, id: u32) -> Option<VarDictionary> {
    let fleet = world.state().fleets().get(&id)?;
    let country = world.state().country(&fleet.country)?;
    assets.ship_spec(country, model_name(world, fleet)?)
}

fn identity(row: &mut VarDictionary, world: &OpeningWorld, fleet: &Fleet) {
    row.set("country", fleet.country.as_str());
    if let Some(model) = model_name(world, fleet) {
        row.set("model_key", format!("{}:{model}", fleet.country).as_str());
    }
}

pub(crate) fn marker_fields(
    row: &mut VarDictionary,
    world: &OpeningWorld,
    fleet: &Fleet,
    engaged: bool,
    player: &str,
) {
    identity(row, world, fleet);
    row.set(
        "stance",
        crate::military::country_stance(world, Some(player), &fleet.country).name(),
    );
    row.set("engaged", engaged);
    let state = if engaged {
        // Only the player's group is selectable. Show one opposing fleet across the battle.
        let state = world.state();
        if let Some((&id, enemy)) = state.fleets().iter().find(|(_, other)| {
            other.province == fleet.province
                && !other.retreating
                && state.at_war(&fleet.country, &other.country)
        }) {
            let mut opponent = VarDictionary::new();
            opponent.set("id", i64::from(id));
            identity(&mut opponent, world, enemy);
            opponent.set(
                "stance",
                crate::military::country_stance(world, Some(player), &enemy.country).name(),
            );
            opponent.set("ships", enemy.ships.len() as i64);
            let morale = if enemy.ships.is_empty() {
                0.0
            } else {
                let total: u32 = enemy
                    .ships
                    .keys()
                    .map(|ship| enemy.ship_condition(*ship).morale)
                    .sum();
                f64::from(total) / (enemy.ships.len() as f64 * 1_000.0)
            };
            opponent.set("morale", morale);
            row.set("opponent", &opponent);
        }
        "attack"
    } else if fleet.movement.is_some() {
        "walk"
    } else {
        "idle"
    };
    row.set("model_state", state);
}
