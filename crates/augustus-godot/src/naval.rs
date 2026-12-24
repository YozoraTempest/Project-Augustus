// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{GameDate, ShipKind};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

pub(crate) fn sailors(world: &OpeningWorld, player: &str) -> VarDictionary {
    let mut data = VarDictionary::new();
    let (available, capacity) = world.state().sailors(player);
    data.set("available", i64::from(available));
    data.set("capacity", i64::from(capacity));
    data
}

pub(crate) fn shipyard(
    world: &OpeningWorld,
    player: &str,
    port: u32,
    date: GameDate,
) -> VarDictionary {
    let state = world.state();
    let mut data = sailors(world, player);
    data.set("port", state.port_sea(port).is_some());
    let mut offers = Array::<VarDictionary>::new();
    for kind in ShipKind::ALL {
        let mut row = VarDictionary::new();
        row.set("kind", kind.id());
        if let Some(model) = state.ship_model(player, kind) {
            row.set("name", world.display_name(&model.id).as_str());
            row.set("cost", model.cost.normalize().to_string().as_str());
            row.set("days", i64::from(model.days));
            row.set("sailors", i64::from(model.sailors));
            row.set("speed", model.speed.normalize().to_string().as_str());
        }
        match state.quote_ship(player, port, kind, date) {
            Ok(quote) => row.set("ready", quote.task.completes_on.to_string().as_str()),
            Err(error) => {
                row.set(
                    "reason",
                    crate::error_text::naval(world, player, Some(port), &error).as_str(),
                );
                row.set("code", error.error_code());
            }
        }
        offers.push(&row);
    }
    let mut queue = Array::<VarDictionary>::new();
    for order in state
        .ship_queue(port)
        .iter()
        .filter(|order| order.country == player)
    {
        let mut row = VarDictionary::new();
        row.set("id", i64::from(order.id));
        row.set("name", world.display_name(&order.model).as_str());
        row.set(
            "kind",
            state.ship_definition(&order.model).unwrap().kind.id(),
        );
        row.set("ready", order.task.completes_on.to_string().as_str());
        row.set(
            "progress",
            i64::from(order.task.progress(date).progress_permille),
        );
        queue.push(&row);
    }
    data.set("offers", &offers);
    data.set("queue", &queue);
    data
}

pub(crate) fn fleets(world: &OpeningWorld, player: &str, date: GameDate) -> Array<VarDictionary> {
    let state = world.state();
    let mut rows = Array::new();
    for (&id, fleet) in state
        .fleets()
        .iter()
        .filter(|(_, fleet)| fleet.country == player)
    {
        let mut row = VarDictionary::new();
        row.set("id", i64::from(id));
        row.set("province", i64::from(fleet.province));
        let position = |id| {
            state
                .port_anchor(id)
                .or_else(|| world.map().province_anchor(id))
                .map_or(Vector2::new(-1.0, -1.0), |[x, y]| {
                    Vector2::new(x as f32 + 0.5, y as f32 + 0.5)
                })
        };
        row.set("position", position(fleet.province));
        row.set("location", world.province_name(fleet.province).as_str());
        row.set("in_port", state.port_sea(fleet.province).is_some());
        crate::ship_assets::marker_fields(&mut row, world, fleet, state.fleet_engaged(id), player);
        row.set("retreating", fleet.retreating);
        let load = state.transport_load(id).unwrap();
        row.set("capacity", load.capacity as i64);
        row.set("loaded", load.loaded as i64);
        let mut cargo = Array::<VarDictionary>::new();
        for army in state.embarked_armies(id) {
            let mut item = VarDictionary::new();
            item.set("id", i64::from(army.id()));
            item.set("regiments", army.regiments.len() as i64);
            item.set("strength", army.strength() as i64);
            cargo.push(&item);
        }
        row.set("cargo", &cargo);
        let embark = if load.capacity > load.loaded && state.port_sea(fleet.province).is_some() {
            state.army_rows().values().find(|army| {
                army.province == fleet.province && state.quote_embark(player, id, army.id()).is_ok()
            })
        } else {
            None
        };
        row.set("embark_army", embark.map_or(0, |army| i64::from(army.id())));
        let mut ships = Array::<VarDictionary>::new();
        let mut counts = [0i64; 4];
        for (&ship_id, model) in &fleet.ships {
            let mut ship = VarDictionary::new();
            ship.set("id", i64::from(ship_id));
            ship.set("name", world.display_name(model).as_str());
            let kind = state.ship_definition(model).unwrap().kind;
            ship.set("kind", kind.id());
            let condition = fleet.ship_condition(ship_id);
            ship.set("hull", i64::from(condition.hull));
            ship.set("morale", i64::from(condition.morale));
            counts[ShipKind::ALL.iter().position(|&item| item == kind).unwrap()] += 1;
            ships.push(&ship);
        }
        row.set("ships", &ships);
        row.set("counts", &counts.into_iter().collect::<PackedInt64Array>());
        if let Some(voyage) = &fleet.movement {
            let next = position(voyage.path[0]);
            row.set("next", i64::from(voyage.path[0]));
            row.set("next_position", next);
            row.set("destination_position", next);
            row.set(
                "progress",
                i64::from(voyage.leg.progress(date).progress_permille),
            );
            row.set(
                "destination",
                world.province_name(*voyage.path.last().unwrap()).as_str(),
            );
        }
        rows.push(&row);
    }
    rows
}

pub(crate) fn embark_offer(world: &OpeningWorld, player: &str, army: u32) -> VarDictionary {
    let state = world.state();
    let mut offer = VarDictionary::new();
    let mut reason = augustus_core::NavalError::EmbarkPort;
    if let Some(unit) = state
        .army_rows()
        .get(&army)
        .filter(|unit| unit.country == player)
    {
        for (&id, _) in state
            .fleets()
            .iter()
            .filter(|(_, fleet)| fleet.country == player && fleet.province == unit.province)
        {
            match state.quote_embark(player, id, army) {
                Ok(load) => {
                    offer.set("fleet", i64::from(id));
                    offer.set("loaded", load.loaded as i64);
                    offer.set("capacity", load.capacity as i64);
                    return offer;
                }
                Err(error) => reason = error,
            }
        }
    }
    offer.set(
        "reason",
        crate::error_text::naval(world, player, None, &reason).as_str(),
    );
    offer
}

pub(crate) fn strait_blockades(world: &OpeningWorld, player: &str) -> Array<VarDictionary> {
    let state = world.state();
    let mut rows = Array::new();
    let sight = state.player_visibility();
    for (from, to, sea) in state.straits() {
        if [from, to, sea]
            .into_iter()
            .all(|id| sight.get(id as usize).copied() != Some(2))
            || !state.strait_blockaded(player, from, to)
        {
            continue;
        }
        let point = |id| {
            world
                .map()
                .province_anchor(id)
                .map(|[x, y]| Vector2::new(x as f32 + 0.5, y as f32 + 0.5))
        };
        if let Some((a, b)) = point(from).zip(point(to)) {
            let mut row = VarDictionary::new();
            row.set("from", a);
            row.set("to", b);
            row.set("sea", i64::from(sea));
            rows.push(&row);
        }
    }
    rows
}

pub(crate) fn strait_geometry(world: &OpeningWorld) -> Array<VarDictionary> {
    let mut rows = Array::new();
    for (a, b, _) in world.state().straits() {
        if let Some([from, to]) = world.map().strait_endpoints(a, b) {
            let point = |[x, y]: [u32; 2]| Vector2::new(x as f32 + 0.5, y as f32 + 0.5);
            let mut row = VarDictionary::new();
            row.set("banks", Vector2i::new(a as i32, b as i32));
            row.set("from", point(from));
            row.set("to", point(to));
            rows.push(&row);
        }
    }
    rows
}

pub(crate) fn strait_styles(world: &OpeningWorld, player: &str) -> VarDictionary {
    let state = world.state();
    let diplomacy = state.diplomacy();
    let sight = state.player_visibility();
    let mut styles = VarDictionary::new();
    for (a, b, sea) in state.straits() {
        let visible = [a, b, sea]
            .into_iter()
            .any(|id| sight.get(id as usize) == Some(&2));
        let blocked = visible && state.strait_blockaded(player, a, b);
        let protected = [a, b].into_iter().all(|id| {
            state
                .province(id)
                .and_then(|p| p.controller.as_deref())
                .is_some_and(|tag| {
                    tag == player
                        || (!state.at_war(player, tag)
                            && (diplomacy.allied(player, tag)
                                || diplomacy.subject_pair(player, tag)))
                        || state
                            .wars_of(player)
                            .any(|war| war.side_of(tag) == war.side_of(player))
                })
        });
        styles.set(
            Vector2i::new(a as i32, b as i32),
            i64::from(blocked) | (i64::from(protected) << 1),
        );
    }
    styles
}
