// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use augustus_core::ProvinceKind;
use augustus_eu4::{
    content::ContentStack,
    interface::{UiField, UiValue, fx::FxSource, parse_gui_bytes},
    world::OpeningWorld,
};
use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

use super::political_map::PALETTE_WIDTH;

#[derive(Default)]
pub(super) struct TradeMap {
    source: Option<TradeSource>,
    player: String,
    cores: Vec<u32>,
    range: f32,
    palette: Option<Gd<ImageTexture>>,
}

#[derive(Default)]
struct TradeSource {
    nodes: BTreeMap<String, NodeArt>,
    arrow: String,
    route_normal: String,
    terrain_route: String,
    route_effect: VarDictionary,
    routes: Array<VarDictionary>,
}

#[derive(Default)]
struct NodeArt {
    location: u32,
    color: Option<[u8; 3]>,
    outgoing: BTreeMap<String, Vec<Vector2>>,
}

fn fields(value: &UiValue) -> Option<&[UiField]> {
    match value {
        UiValue::Object(fields) => Some(fields),
        _ => None,
    }
}

fn property<'a>(fields: &'a [UiField], name: &str) -> Option<&'a UiValue> {
    fields
        .iter()
        .find(|field| field.key.eq_ignore_ascii_case(name))
        .map(|field| &field.value)
}

fn scalar(value: &UiValue) -> Option<&str> {
    match value {
        UiValue::String(value) | UiValue::Atom(value) | UiValue::Decimal(value) => Some(value),
        _ => None,
    }
}

fn number(value: &UiValue) -> Option<f32> {
    match value {
        UiValue::Integer(value) => Some(*value as f32),
        value => scalar(value)?.parse().ok(),
    }
}

fn array(value: &UiValue) -> Option<&[UiValue]> {
    match value {
        UiValue::Array(values) => Some(values),
        _ => None,
    }
}

impl TradeSource {
    fn read(content: &ContentStack) -> Self {
        let mut source = Self::default();
        for path in content
            .list_files("common/tradenodes", "txt", false)
            .unwrap_or_default()
        {
            let Ok(file) = content.read(path) else {
                continue;
            };
            let Ok(doc) = parse_gui_bytes(&file.path, &file.bytes) else {
                continue;
            };
            for entry in doc.properties {
                let Some(node) = fields(&entry.value) else {
                    continue;
                };
                let Some(UiValue::Integer(location)) = property(node, "location") else {
                    continue;
                };
                let Ok(location) = u32::try_from(*location) else {
                    continue;
                };
                let color = property(node, "color").and_then(array).and_then(|values| {
                    let [
                        UiValue::Integer(r),
                        UiValue::Integer(g),
                        UiValue::Integer(b),
                    ] = values
                    else {
                        return None;
                    };
                    Some([
                        u8::try_from(*r).ok()?,
                        u8::try_from(*g).ok()?,
                        u8::try_from(*b).ok()?,
                    ])
                });
                let mut outgoing = BTreeMap::new();
                for branch in node.iter().filter(|field| field.key == "outgoing") {
                    let Some(branch) = fields(&branch.value) else {
                        continue;
                    };
                    let Some(name) = property(branch, "name").and_then(scalar) else {
                        continue;
                    };
                    let positions = property(branch, "control")
                        .and_then(array)
                        .unwrap_or_default();
                    let control = positions
                        .chunks_exact(2)
                        .filter_map(|pair| Some(Vector2::new(number(&pair[0])?, number(&pair[1])?)))
                        .collect();
                    outgoing.insert(name.to_owned(), control);
                }
                source.nodes.insert(
                    entry.key,
                    NodeArt {
                        location,
                        color,
                        outgoing,
                    },
                );
            }
        }
        for (index, node) in source.nodes.values_mut().enumerate() {
            // Some nodes omit a palette entry; separate them without tinting political ownership.
            node.color.get_or_insert_with(|| {
                let color = Color::from_hsv((index as f64 * 0.618_033_989).fract(), 0.42, 0.76);
                [
                    (color.r * 255.0) as u8,
                    (color.g * 255.0) as u8,
                    (color.b * 255.0) as u8,
                ]
            });
        }
        if let Ok(file) = content.read("interface/traderoutes.gfx")
            && let Ok(doc) = parse_gui_bytes(&file.path, &file.bytes)
            && let Some(route) = doc
                .roots
                .iter()
                .find(|node| node.type_key.eq_ignore_ascii_case("tradeRouteType"))
        {
            let value = |key| property(&route.properties, key).and_then(scalar);
            source.arrow = value("textureFile").unwrap_or_default().to_owned();
            source.route_normal = value("textureFile2").unwrap_or_default().to_owned();
            source.terrain_route = value("textureFile3").unwrap_or_default().to_owned();
            if let Some(effect) = value("effect")
                .and_then(|path| FxSource::load(content, &path.replace('\\', "/")).ok())
            {
                source.route_effect = route_effect_parameters(&effect);
            }
        }
        source
    }

    fn routes(&self, world: &OpeningWorld) -> Array<VarDictionary> {
        let mut routes = Array::new();
        let map = world.map();
        let height = map.summary().height as f32;
        let anchor = |id| {
            map.province_anchor(id)
                .map(|[x, y]| Vector2::new(x as f32 + 0.5, y as f32 + 0.5))
        };
        for (id, node) in &self.nodes {
            let Some(from) = anchor(node.location) else {
                continue;
            };
            for (to_id, control) in &node.outgoing {
                let Some(to) = self.nodes.get(to_id).and_then(|node| anchor(node.location)) else {
                    continue;
                };
                let points = std::iter::once(from)
                    .chain(control.iter().map(|p| Vector2::new(p.x, height - p.y)))
                    .chain(std::iter::once(to))
                    .collect::<Vec<_>>();
                let mut row = VarDictionary::new();
                row.set("source", id.as_str());
                row.set("target", to_id.as_str());
                row.set("points", &PackedVector2Array::from(points.as_slice()));
                routes.push(&row);
            }
        }
        routes
    }
}

impl TradeMap {
    pub(super) fn snapshot(
        &mut self,
        world: &OpeningWorld,
        player: &str,
        content: &ContentStack,
        refresh: bool,
    ) -> VarDictionary {
        let mut result = VarDictionary::new();
        let first = self.source.is_none();
        if first {
            let mut source = TradeSource::read(content);
            source.routes = source.routes(world);
            for (key, name) in [
                ("terrain_cutoff", "DRAW_TRADEROUTES_CUTOFF"),
                ("trade_cutoff", "DRAW_TRADEROUTES_CUTOFF_TRADE_MAPMODE"),
            ] {
                if let Some(value) = world.defines().i64("NGraphics", name).ok().flatten() {
                    source.route_effect.set(key, value);
                }
            }
            let light_axis = |name| {
                world
                    .defines()
                    .f64("NGraphics", name)
                    .ok()
                    .flatten()
                    .map(|v| v as f32)
            };
            if let (Some(x), Some(y), Some(z)) = (
                light_axis("LIGHT_DIRECTION_X"),
                light_axis("LIGHT_DIRECTION_Y"),
                light_axis("LIGHT_DIRECTION_Z"),
            ) {
                source
                    .route_effect
                    .set("light_direction", Vector3::new(x, y, z).normalized());
            }
            self.source = Some(source);
        }
        let source = self.source.as_ref().unwrap();
        result.set("routes", &source.routes);
        result.set("arrow", source.arrow.as_str());
        result.set("route_normal", source.route_normal.as_str());
        result.set("terrain_route", source.terrain_route.as_str());
        result.set("route_effect", &source.route_effect);
        result.set(
            "flags",
            world
                .defines()
                .i64("NGraphics", "MAX_TRADE_NODE_FLAGS_SHOWN")
                .ok()
                .flatten()
                .unwrap_or(-1),
        );
        if !refresh {
            return result;
        }
        {
            let state = world.state();
            let map = world.map();
            let range = state.merchant_range(player) as f32;
            let cores: Vec<_> = state
                .province_entries()
                .filter_map(|(&id, province)| {
                    (province.owner.as_deref() == Some(player) && province.cores.contains(player))
                        .then_some(id)
                })
                .collect();
            if self.palette.is_none()
                || self.player != player
                || cores != self.cores
                || range != self.range
            {
                self.player = player.to_owned();
                self.cores = cores;
                self.range = range;
                let anchors: Vec<_> = self
                    .cores
                    .iter()
                    .filter_map(|&id| map.province_anchor(id))
                    .collect();
                let size = (map.defined_province_ids().last().copied().unwrap_or(0) as usize + 1)
                    .next_multiple_of(PALETTE_WIDTH);
                let mut colors = vec![[0u8; 4]; size];
                for (&id, province) in state.province_entries() {
                    if id as usize >= colors.len() {
                        continue;
                    }
                    if province.kind == ProvinceKind::Wasteland {
                        // 荒地只使用棋盘遮罩，保留底图颜色，不归入任何贸易节点。
                        colors[id as usize][3] = 253;
                        continue;
                    }
                    if province.kind != ProvinceKind::Land {
                        continue;
                    }
                    let Some(node) = state
                        .trade_graph()
                        .province_node(id)
                        .and_then(|key| source.nodes.get(key))
                    else {
                        continue;
                    };
                    let Some([r, g, b]) = node.color else {
                        continue;
                    };
                    let out = !player.is_empty()
                        && map.province_anchor(id).is_some_and(|point| {
                            !anchors
                                .iter()
                                .any(|&anchor| in_range(point, anchor, map.summary().width, range))
                        });
                    colors[id as usize] = [r, g, b, if out { 254 } else { 255 }];
                }
                if let Some(image) = Image::create_from_data(
                    PALETTE_WIDTH as i32,
                    (size / PALETTE_WIDTH) as i32,
                    false,
                    Format::RGBA8,
                    &PackedByteArray::from(colors.as_flattened()),
                ) {
                    self.palette = ImageTexture::create_from_image(&image);
                }
            }
        }
        if let Some(palette) = &self.palette {
            result.set("palette", palette);
        }
        result
    }
}

fn parse_fx_number(code: &str, prefix: &str) -> Option<f32> {
    let code = code.split_once(prefix)?.1.trim_start();
    let end = code
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
        .unwrap_or(code.len());
    code[..end].parse().ok()
}

/// 从源效果提取线路半宽、端点淡出、材质重复率和箭头移动速度。
fn route_effect_parameters(source: &FxSource) -> VarDictionary {
    let mut parameters = VarDictionary::new();
    for code in source.shared_code() {
        for (key, marker) in [
            ("fade_in", "TRADEROUTE_FADE_START"),
            ("fade_out", "TRADEROUTE_FADE_END"),
        ] {
            if let Some((_, tail)) = code.split_once(marker)
                && let Some(value) = parse_fx_number(tail, "=")
            {
                parameters.set(key, value);
            }
        }
    }
    if let Some(program) = crate::fx::Programs(source).trade_route_lighting() {
        parameters.set("lighting_source", program.as_str());
    }
    for (key, value) in route_strip_parameters(source) {
        if let Some(value) = value {
            parameters.set(key, value);
        }
    }
    parameters
}

fn route_strip_parameters(source: &FxSource) -> [(&'static str, Option<f32>); 4] {
    // EU4 1.37.5: the route constructor at 0x13FFC41 sets vInfo.y to 1.5;
    // the draw at 0x13F97CA passes that field to the effect.
    let route_scale = 1.5;
    let compact = |code: &str| code.split_whitespace().collect::<String>();
    let terrain_repeat = source.effect("TradeRoute").and_then(|effect| {
        parse_fx_number(&compact(effect.pixel?), "v.vTexCoord.x)*(").map(|n| n / route_scale)
    });
    let arrows = source.effect("TradeRouteTrade");
    let half_width = arrows.as_ref().and_then(|effect| {
        parse_fx_number(&compact(effect.vertex?), "Out.vScale=vInfo.y*").map(|n| n * route_scale)
    });
    let pixel = arrows.and_then(|effect| effect.pixel).map(compact);
    let scroll = pixel.as_deref().and_then(|code| {
        code.split_once("v.vTexCoord.x-vFoWOpacity_Time.y*")
            .map(|(_, tail)| tail)
    });
    [
        ("half_width", half_width),
        ("terrain_repeat", terrain_repeat),
        ("speed", scroll.and_then(|code| parse_fx_number(code, ""))),
        (
            "arrow_repeat",
            scroll.and_then(|code| parse_fx_number(code, ")*(")),
        ),
    ]
}

fn in_range(point: [u32; 2], core: [u32; 2], width: u32, range: f32) -> bool {
    let dx = point[0].abs_diff(core[0]);
    let dx = dx.min(width.saturating_sub(dx)) as f32;
    let dy = point[1].abs_diff(core[1]) as f32;
    dx * dx + dy * dy <= range * range
}

#[cfg(test)]
mod tests {
    use super::{FxSource, in_range, route_strip_parameters};
    use augustus_eu4::interface::fx::FxUnit;

    #[test]
    fn closest_core_range_wraps_across_the_map_seam() {
        assert!(in_range([1, 20], [98, 24], 100, 5.0));
        assert!(!in_range([1, 20], [98, 25], 100, 5.0));
    }

    #[test]
    fn route_effect_scalars_follow_the_source() {
        let source = FxSource {
            path: "route.shader".into(),
            units: vec![FxUnit {
                path: "route.shader".into(),
                text: r#"
                    VertexShader = {
                        MainCode Ribbon [[ Out.vScale = vInfo.y * 3.0f; ]]
                    }
                    PixelShader = {
                        MainCode Terrain [[ (v.vTexCoord.x) * (0.75f / vInfo.y) ]]
                        MainCode Arrows [[
                            (1.0f) * (0.95f);
                            (v.vTexCoord.x - vFoWOpacity_Time.y * 7.0f) * (0.25f / v.vScale)
                        ]]
                    }
                    Effect TradeRoute { VertexShader = "Ribbon" PixelShader = "Terrain" }
                    Effect TradeRouteTrade { VertexShader = "Ribbon" PixelShader = "Arrows" }
                "#
                .into(),
            }],
        };
        assert_eq!(
            route_strip_parameters(&source),
            [
                ("half_width", Some(4.5)),
                ("terrain_repeat", Some(0.5)),
                ("speed", Some(7.0)),
                ("arrow_repeat", Some(0.25)),
            ]
        );
    }
}
