// SPDX-License-Identifier: GPL-3.0-only

use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

pub(crate) fn append_chances(colony: &mut VarDictionary, world: &OpeningWorld, id: u32) {
    let mut chances = Array::<VarDictionary>::new();
    for (good, chance) in world.colonial_trade_good_chances(id) {
        let mut row = VarDictionary::new();
        row.set("id", good);
        row.set("name", world.display_name(good).as_str());
        row.set("chance", chance);
        chances.push(&row);
    }
    colony.set("trade_good_chances", &chances);

    let mut latent = Array::<GString>::new();
    if let Some(history) = world.colony_history(id) {
        for good in &history.latent_trade_goods {
            latent.push(&GString::from(world.display_name(good).as_str()));
        }
    }
    colony.set("latent_trade_goods", &latent);
}
