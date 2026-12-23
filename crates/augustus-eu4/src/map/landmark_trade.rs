// SPDX-License-Identifier: GPL-3.0-only

use super::{Landmark, Landmarks, Object, definitions, field, objects, string};
use crate::{Error, content::ContentStack, encoding::Eu4Tape, script, world::OpeningWorld};
use std::collections::BTreeMap;

/// Resolve trade hubs and control polylines from the active trade-network declarations.
pub(super) fn populate(
    index: &mut Landmarks,
    stack: &ContentStack,
    world: &OpeningWorld,
) -> Result<(), Error> {
    for name in [
        "CAPITAL_INDICATOR_HEIGHT",
        "PORT_SHIP_OFFSET",
        "SHIP_IN_PORT_SCALE",
        "TRADE_GOODS_SPEED",
        "DRAW_TRADEROUTES_CUTOFF",
        "DRAW_TRADEROUTES_CUTOFF_TRADE_MAPMODE",
    ] {
        if let Some(value) = world.defines().f32("NGraphics", name).ok().flatten() {
            index.graphics.insert(name.into(), value);
        }
    }
    let map = world.map();
    let size = map.summary();
    let mut hubs = BTreeMap::new();
    let mut outgoing = BTreeMap::new();
    for file in definitions(stack, "common/tradenodes", "txt", |_| true)? {
        let tape = script::parse(&file)?;
        for (name, _, value) in tape.eu4_reader().fields() {
            let Ok(node) = value.read_object() else {
                continue;
            };
            let Some(province) =
                string(&node, "location").and_then(|value| value.parse::<u32>().ok())
            else {
                continue;
            };
            let Some([x, z]) = map.province_anchor(province) else {
                continue;
            };
            let point = [x as f32 + 0.5, z as f32 + 0.5];
            let name = name.read_string();
            hubs.insert(
                name.clone(),
                (
                    province,
                    point,
                    string(&node, "inland").as_deref() == Some("yes"),
                ),
            );
            let mut edges = Vec::new();
            for edge in objects(&node, "outgoing") {
                let Some(destination) = string(&edge, "name") else {
                    continue;
                };
                edges.push((
                    destination,
                    controls(&edge, size.width as f32, size.height as f32),
                ));
            }
            outgoing.insert(name, edges);
        }
    }
    for (name, (province, [x, z], inland)) in &hubs {
        let sea = world
            .state()
            .province(*province)
            .is_some_and(|province| province.kind == augustus_core::ProvinceKind::Sea);
        let model = if *inland || !sea {
            "tradenode_terrain"
        } else {
            "tradenode"
        };
        if let Some(model_def) = index.models.get(model) {
            index
                .tiles
                .entry(((*x / 128.) as i32, (*z / 128.) as i32))
                .or_default()
                .push(Landmark {
                    model: model.into(),
                    host: i64::from(*province),
                    site: [*x, *z, 0., 0.],
                    landmark_scale: model_def.scale,
                    ambient: true,
                });
        }
        if let Some(edges) = outgoing.remove(name) {
            for (destination, points) in edges {
                if let Some((_, end, _)) = hubs.get(&destination) {
                    let mut route = Vec::with_capacity(points.len() + 2);
                    route.push([*x, *z]);
                    route.extend(points);
                    route.push(*end);
                    route.dedup();
                    index.routes.push(route);
                }
            }
        }
    }
    Ok(())
}

fn controls(edge: &Object<'_, '_>, width: f32, height: f32) -> Vec<[f32; 2]> {
    let Some(array) = field(edge, "control").and_then(|value| value.read_array().ok()) else {
        return Vec::new();
    };
    let mut values = array.values();
    let mut points = Vec::new();
    let coordinate =
        |value: jomini::text::ValueReader<'_, '_, crate::encoding::Utf8OrWindows1252>| {
            value
                .read_string()
                .ok()?
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
        };
    while let (Some(x), Some(y)) = (values.next(), values.next()) {
        if let (Some(x), Some(y)) = (coordinate(x), coordinate(y)) {
            points.push([x.rem_euclid(width), height - y]);
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::controls;
    use crate::encoding::Eu4Tape;

    #[test]
    fn authored_trade_control_updates_the_map_point() {
        let first = jomini::TextTape::from_slice(b"control = { 101 80 broken 4 4 72 }").unwrap();
        let moved = jomini::TextTape::from_slice(b"control = { 102 80 broken 4 4 72 }").unwrap();
        assert_eq!(
            controls(&first.eu4_reader(), 100., 100.),
            [[1., 20.], [4., 28.]]
        );
        assert_eq!(
            controls(&moved.eu4_reader(), 100., 100.),
            [[2., 20.], [4., 28.]]
        );
    }
}
