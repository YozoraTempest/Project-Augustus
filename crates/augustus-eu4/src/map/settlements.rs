// SPDX-License-Identifier: GPL-3.0-only

//! 原版模型和文化映射；干地位图和城市、港口坐标在地表载入时生成。

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use crate::{
    Error,
    content::{ContentRoot, ContentStack},
    script,
    world::OpeningWorld,
};
use augustus_core::{ProvinceKind, World};
use jomini::text::ObjectReader;
use std::{collections::BTreeMap, path::Path};

type Object<'a, 'b> = ObjectReader<'a, 'b, Utf8OrWindows1252>;

fn field(obj: &Object<'_, '_>, key: &str) -> Option<String> {
    obj.fields()
        .find(|(k, _, _)| k.read_str() == key)?
        .2
        .read_string()
        .ok()
}

#[derive(Clone)]
pub struct Model {
    pub file: String,
    pub scale: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    City,
    Port,
}

/// 以左上角为原点的地图像素坐标，以及绕 +Y 的角度（弧度）。
#[derive(Clone, Copy)]
pub struct Site {
    pub province: u32,
    pub kind: Kind,
    pub point: [f32; 2],
    pub yaw: f32,
    /// 港口相对水面的原版 Y 偏移；城市为零。
    pub height: f32,
}

#[derive(Default)]
pub struct Settlements {
    pub models: BTreeMap<String, Model>,
    pub styles: BTreeMap<String, String>,
    pub tiles: BTreeMap<[i32; 2], Vec<Site>>,
    pub sprawl_amount: f32,
    dry: Vec<u64>,
}

impl Settlements {
    pub const TILE: i32 = 128;

    /// 从当前安装与已解码的省份、水面和河岸像素生成分块索引；不依赖开局归属。
    pub fn read(
        root: &Path,
        world: &OpeningWorld,
        water: &[u8],
        rivers: Option<&[u8]>,
    ) -> Result<Self, Error> {
        Self::read_from_stack(
            &ContentStack::single_base(root),
            world,
            water,
            rivers,
            world.defines(),
        )
    }

    pub fn read_from_stack(
        stack: &ContentStack,
        world: &OpeningWorld,
        water: &[u8],
        rivers: Option<&[u8]>,
        defines: &crate::Defines,
    ) -> Result<Self, Error> {
        let content = ContentRoot::from_stack(stack);
        let models = models(stack)?;
        let mut styles = BTreeMap::new();
        for path in content.text_files("common/cultures")? {
            let file = content.read(path)?;
            let tape = script::parse(&file)?;
            for (_, _, group) in tape.eu4_reader().fields() {
                let Ok(group) = group.read_object() else {
                    continue;
                };
                let primary = field(&group, "graphical_culture");
                let secondary = field(&group, "second_graphical_culture");
                for (key, _, culture) in group.fields() {
                    if key.read_str().ends_with("_names") {
                        continue;
                    }
                    let Ok(culture) = culture.read_object() else {
                        continue;
                    };
                    let style = [
                        field(&culture, "graphical_culture"),
                        field(&culture, "second_graphical_culture"),
                        primary.clone(),
                        secondary.clone(),
                    ]
                    .into_iter()
                    .flatten()
                    .find(|s| models.contains_key(&format!("{s}_city_1")))
                    .unwrap_or_else(|| "westerngfx".into());
                    styles.insert(key.read_str().into_owned(), style);
                }
            }
        }
        let map = world.map();
        let size = map.summary();
        let n = map.mapped_province_ids().last().copied().unwrap_or(0) as usize + 1;
        let mut hints = vec![Hint::default(); n];
        let mut kinds = vec![ProvinceKind::Wasteland; n];
        for &id in map.mapped_province_ids() {
            if let Some(p) = world.state().province(id) {
                kinds[id as usize] = p.kind;
            }
            if let Some([x, y]) = map.province_anchor(id) {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                hints[id as usize] = Hint {
                    city: p,
                    port: p,
                    ..Hint::default()
                };
            }
        }
        let config = content.read("map/default.map")?;
        if let Some(name) = field(&script::parse(&config)?.eu4_reader(), "positions") {
            let file = content.read(Path::new("map").join(name))?;
            let tape = script::parse(&file)?;
            for (key, _, v) in tape.eu4_reader().fields() {
                let Some(hint) = key
                    .read_str()
                    .parse::<usize>()
                    .ok()
                    .and_then(|id| hints.get_mut(id))
                else {
                    continue;
                };
                let Ok(obj) = v.read_object() else { continue };
                for (key, _, v) in obj.fields() {
                    let key = key.read_str();
                    if key == "height" {
                        hint.port_height = v
                            .read_array()
                            .ok()
                            .and_then(|array| array.values().nth(3))
                            .and_then(|value| value.read_scalar().ok()?.to_f64().ok())
                            .map(|height| height as f32)
                            .filter(|height| height.is_finite())
                            .unwrap_or_default();
                        continue;
                    }
                    if key != "position" && key != "rotation" {
                        continue;
                    }
                    let Ok(array) = v.read_array() else { continue };
                    let nums: Vec<_> = array
                        .values()
                        .take(8)
                        .filter_map(|v| v.read_scalar().ok()?.to_f64().ok().map(|f| f as f32))
                        .collect();
                    if key == "position" {
                        if nums.len() >= 2 && (nums[0] != 0. || nums[1] != 0.) {
                            hint.city = [nums[0], size.height as f32 - nums[1]];
                            hint.city_authored = true;
                        }
                        if nums.len() >= 8 && (nums[6] != 0. || nums[7] != 0.) {
                            hint.port = [nums[6], size.height as f32 - nums[7]];
                            hint.port_authored = true;
                        }
                    } else {
                        if let Some(&yaw) = nums.first() {
                            hint.city_yaw = yaw;
                        }
                        if let Some(&yaw) = nums.get(3) {
                            // 地图和网格的 Z 轴都已镜像，栈桥绕 Y 的转向也要反过来。
                            hint.port_yaw = -yaw;
                        }
                    }
                }
            }
        }
        let sprawl_amount = defines
            .f32("NGraphics", "CITY_SPRAWL_AMOUNT")
            .ok()
            .flatten()
            .unwrap_or(3.);
        let mut tiles = BTreeMap::<_, Vec<_>>::new();
        let (sites, dry) = place(
            size.width as usize,
            map.province_ids(),
            water,
            rivers,
            &kinds,
            &hints,
        );
        for site in sites {
            let [x, y] = site.point;
            tiles
                .entry([x as i32 / Self::TILE, y as i32 / Self::TILE])
                .or_default()
                .push(site);
        }
        Ok(Self {
            models,
            styles,
            tiles,
            sprawl_amount,
            dry,
        })
    }

    /// 选国预览传 0；对局按等级先查本文化，再查同级通用港口。
    pub fn port_model(&self, level: u8, style: &str) -> String {
        if level > 0 {
            for culture in [style, "westerngfx"] {
                let name = format!("{culture}_trade_node_port_{level:02}");
                if self.models.contains_key(&name) {
                    return name;
                }
            }
        }
        let name = format!("{style}_port");
        if self.models.contains_key(&name) {
            name
        } else {
            "westerngfx_port".into()
        }
    }

    /// 按省份的有效要塞等级返回模型名。优先使用本文化的同级建筑模型，其次使用该等级的通用模型。
    pub fn fort_model(&self, world: &World, province: u32, style: &str) -> Option<&str> {
        let level = world.province_fort_level(province);
        if level == 0 {
            return None;
        }
        let best = world
            .province(province)?
            .buildings
            .iter()
            .rfind(|key| world.building_definitions()[*key].fort_level == level);
        let tier = 14 + level.div_ceil(2).clamp(1, 4);
        best.map(|key| format!("{style}_{key}"))
            .into_iter()
            .chain([
                format!("{style}_fort_{tier}th"),
                format!("westerngfx_fort_{tier}th"),
            ])
            .find_map(|key| self.models.get_key_value(&key).map(|(key, _)| key.as_str()))
    }

    /// 检查地图像素索引是否为可放建筑的干地；海、湖、河岸及图外均返回 false。
    pub fn is_dry(&self, pixel: usize) -> bool {
        self.dry
            .get(pixel / 64)
            .is_some_and(|word| word & (1 << (pixel % 64)) != 0)
    }
}

fn models(content: &ContentStack) -> Result<BTreeMap<String, Model>, Error> {
    let mut meshes = BTreeMap::new();
    let mut entities = BTreeMap::new();
    for stem in ["buildings", "mapitems", "dharma_mapitems"] {
        if stem == "dharma_mapitems"
            && (content
                .resolve("interface/assets/dharma_mapitems.gfx")
                .is_err()
                || content
                    .resolve("gfx/entities/dharma_mapitems.asset")
                    .is_err())
        {
            continue;
        }
        let file = content.read(format!("interface/assets/{stem}.gfx"))?;
        let tape = script::parse(&file)?;
        for (_, _, types) in tape.eu4_reader().fields() {
            let Ok(types) = types.read_object() else {
                continue;
            };
            for (k, _, v) in types.fields() {
                if k.read_str() != "pdxmesh" {
                    continue;
                }
                let Ok(obj) = v.read_object() else { continue };
                let Some(name) = field(&obj, "name") else {
                    continue;
                };
                let Some((_, _, path)) = obj.fields().find(|(k, _, _)| k.read_str() == "file")
                else {
                    continue;
                };
                let path = script::content_path(&path, &file)?.replace("//", "/");
                let scale = super::items::scale(&obj);
                meshes.insert(name, Model { file: path, scale });
            }
        }
        let file = content.read(format!("gfx/entities/{stem}.asset"))?;
        let tape = script::parse(&file)?;
        for (k, _, v) in tape.eu4_reader().fields() {
            if k.read_str() != "entity" {
                continue;
            }
            let Ok(obj) = v.read_object() else { continue };
            if let Some(name) = field(&obj, "name") {
                entities.insert(
                    name,
                    (
                        field(&obj, "pdxmesh"),
                        field(&obj, "clone"),
                        super::items::scale(&obj),
                    ),
                );
            }
        }
    }
    let mut result = BTreeMap::new();
    for name in entities.keys().filter(|n| {
        n.contains("_city_")
            || n.contains("_house_")
            || n.contains("_fort_")
            || n.ends_with("_port")
            || n.contains("_trade_node_port_")
            || n.starts_with("tax_building_")
            || n.starts_with("production_building_")
            || n.starts_with("manpower_building_")
            || *n == "flag"
            || *n == "capital_indicator"
    }) {
        let mut key = name;
        let mut factor = 1.;
        for _ in 0..entities.len() {
            let Some((mesh, parent, scale)) = entities.get(key) else {
                break;
            };
            factor *= *scale;
            if let Some(mesh) = mesh {
                if let Some(model) = meshes.get(mesh) {
                    let mut model = model.clone();
                    model.scale *= factor;
                    result.insert(name.clone(), model);
                }
                break;
            }
            let Some(parent) = parent else { break };
            key = parent;
        }
    }
    Ok(result)
}

#[derive(Clone, Copy, Default)]
struct Hint {
    city: [f32; 2],
    city_authored: bool,
    port: [f32; 2],
    port_authored: bool,
    city_yaw: f32,
    port_yaw: f32,
    port_height: f32,
}
#[derive(Clone, Copy)]
struct Candidate {
    point: [f32; 2],
    score: f32,
}
impl Default for Candidate {
    fn default() -> Self {
        Self {
            point: [0.; 2],
            score: f32::INFINITY,
        }
    }
}
fn dist(a: [f32; 2], b: [f32; 2], width: usize) -> f32 {
    let dx = (a[0] - b[0]).rem_euclid(width as f32);
    dx.min(width as f32 - dx).powi(2) + (a[1] - b[1]).powi(2)
}

/// 返回 Godot 绕 +Y 的街轴角（弧度）。原版将零角视为缺省，用省份编号确定街轴。
fn city_yaw(province: u32, authored: f32) -> f32 {
    if authored == 0. {
        (province % 100) as f32 * (std::f32::consts::TAU / 100.)
    } else {
        authored
    }
}

fn pixel_at(w: usize, len: usize, [x, y]: [f32; 2]) -> Option<usize> {
    let y = y.floor() as i32;
    (0..(len / w) as i32)
        .contains(&y)
        .then(|| y as usize * w + (x.floor() as i32).rem_euclid(w as i32) as usize)
}

// 只替换落水的城镇锚点或离岸的港口锚点。有效的作者坐标和角度原样保留。
fn place(
    w: usize,
    ids: &[u32],
    water: &[u8],
    river: Option<&[u8]>,
    kinds: &[ProvinceKind],
    hints: &[Hint],
) -> (Vec<Site>, Vec<u64>) {
    let mut dry = vec![0; ids.len().div_ceil(64)];
    let mut cities = vec![Candidate::default(); hints.len()];
    let mut normals = vec![0.0; hints.len()];
    let mut ports = cities.clone();
    let dry_pixel = |i: usize| water[4 * i + 1] == 0 && river.is_none_or(|r| r[4 * i + 3] == 0);
    let authored: Vec<_> = hints
        .iter()
        .enumerate()
        .map(|(id, hint)| {
            if kinds[id] != ProvinceKind::Land {
                return (false, false);
            }
            let city = hint.city_authored
                && pixel_at(w, ids.len(), hint.city)
                    .is_some_and(|i| ids[i] as usize == id && dry_pixel(i));
            let mut land = false;
            let mut sea = false;
            if hint.port_authored {
                for dy in [-1., 0., 1.] {
                    for dx in [-1., 0., 1.] {
                        if let Some(i) =
                            pixel_at(w, ids.len(), [hint.port[0] + dx, hint.port[1] + dy])
                        {
                            land |= ids[i] as usize == id && dry_pixel(i);
                            sea |= kinds[ids[i] as usize] == ProvinceKind::Sea;
                        }
                    }
                }
            }
            (city, land && sea)
        })
        .collect();
    for (i, &id) in ids.iter().enumerate() {
        let k = id as usize;
        if kinds[k] != ProvinceKind::Land {
            continue;
        }
        if !dry_pixel(i) {
            continue;
        }
        dry[i / 64] |= 1 << (i % 64);
        let (city_authored, port_authored) = authored[k];
        if city_authored && port_authored {
            continue;
        }
        let x = i % w;
        let y = i / w;
        let h = hints[k];
        let p = [x as f32 + 0.5, y as f32 + 0.5];
        if !port_authored {
            let neighbors = [
                i - x + (x + w - 1) % w,
                i - x + (x + 1) % w,
                if y == 0 { i } else { i - w },
                if i + w < ids.len() { i + w } else { i },
            ];
            for (j, (dx, dy)) in
                neighbors
                    .into_iter()
                    .zip([(-1., 0.), (1., 0.), (0., -1.), (0., 1.)])
            {
                if kinds[ids[j] as usize] != ProvinceKind::Sea {
                    continue;
                }
                let edge = [p[0] + 0.5 * dx, p[1] + 0.5 * dy];
                let score = dist(h.port, edge, w);
                if score < ports[k].score {
                    ports[k] = Candidate { point: edge, score };
                    normals[k] = dx.atan2(dy);
                }
            }
        }
        if !city_authored {
            let score = dist(h.city, p, w);
            if score < cities[k].score {
                cities[k] = Candidate { point: p, score };
            }
        }
    }
    let mut out = Vec::new();
    for (k, &h) in hints.iter().enumerate() {
        if kinds[k] != ProvinceKind::Land {
            continue;
        }
        let mut port = ports[k];
        let yaw = if authored[k].1 {
            port = Candidate {
                point: h.port,
                score: 0.,
            };
            h.port_yaw
        } else if port.score.is_finite() {
            water_facing(w, ids, kinds, k as u32, port.point, normals[k])
        } else {
            0.
        };
        let mut city = cities[k];
        if authored[k].0 {
            city = Candidate {
                point: h.city,
                score: 0.,
            };
        }
        for (kind, v, yaw, height) in [
            (Kind::City, city, city_yaw(k as u32, h.city_yaw), 0.),
            (Kind::Port, port, yaw, h.port_height),
        ] {
            if v.score.is_finite() {
                out.push(Site {
                    province: k as u32,
                    kind,
                    point: v.point,
                    yaw,
                    height,
                });
            }
        }
    }
    (out, dry)
}

/// 无作者位置时，用岸线法向和实际水陆像素为局部 +Z 朝向的港口选择角度。
fn water_facing(
    w: usize,
    ids: &[u32],
    kinds: &[ProvinceKind],
    province: u32,
    p: [f32; 2],
    normal: f32,
) -> f32 {
    let sample = |x: f32, y: f32| pixel_at(w, ids.len(), [x, y]).map_or(0, |i| ids[i]);
    let mut best = (f32::NEG_INFINITY, normal);
    for angle in (0..64).map(|i| normal + i as f32 * std::f32::consts::TAU / 64.) {
        let (dx, dy) = angle.sin_cos();
        // 近端的桥头必须在海上，塔基必须接自己的陆地。远岸和斜岸再用较宽的采样择优。
        if kinds[sample(p[0] + dx * 0.65, p[1] + dy * 0.65) as usize] != ProvinceKind::Sea
            || sample(p[0] - dx * 0.65, p[1] - dy * 0.65) != province
        {
            continue;
        }
        let mut score = 2.25 * (angle - normal).cos();
        for (distance, weight) in [(1.0, 6.), (2., 3.), (3.5, 1.)] {
            for side in [-0.55, 0., 0.55] {
                let x = p[0] + dy * side;
                let y = p[1] - dx * side;
                if kinds[sample(x + dx * distance, y + dy * distance) as usize] == ProvinceKind::Sea
                {
                    score += weight
                }
                if sample(x - dx * distance, y - dy * distance) == province {
                    score += weight
                }
            }
        }
        if score > best.0 {
            best = (score, angle)
        }
    }
    best.1
}
