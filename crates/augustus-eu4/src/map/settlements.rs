// SPDX-License-Identifier: GPL-3.0-only

//! 原版模型和文化映射；干地净空与港位只在地表载入时计算一次。

use crate::{Error, content::ContentRoot, script, world::OpeningWorld};
use augustus_core::ProvinceKind;
use jomini::{Windows1252Encoding, text::ObjectReader};
use std::{collections::BTreeMap, path::Path};

type Object<'a, 'b> = ObjectReader<'a, 'b, Windows1252Encoding>;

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

/// 坐标为左上起算的地图像素；半径表示可容纳整个模型的干地方形半宽。
#[derive(Clone, Copy)]
pub struct Site {
    pub province: u32,
    pub kind: Kind,
    pub point: [f32; 2],
    pub radius: f32,
    pub yaw: f32,
}

#[derive(Default)]
pub struct Settlements {
    pub models: BTreeMap<String, Model>,
    pub styles: BTreeMap<String, String>,
    pub tiles: BTreeMap<[i32; 2], Vec<Site>>,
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
        let content = ContentRoot::new(root);
        let models = models(&content)?;
        let mut styles = BTreeMap::new();
        for path in content.text_files("common/cultures")? {
            let file = content.read(path)?;
            let tape = script::parse(&file)?;
            for (_, _, group) in tape.windows1252_reader().fields() {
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
        if let Some(name) = field(&script::parse(&config)?.windows1252_reader(), "positions") {
            let file = content.read(Path::new("map").join(name))?;
            let tape = script::parse(&file)?;
            for (key, _, v) in tape.windows1252_reader().fields() {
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
                    if key != "position" && key != "rotation" {
                        continue;
                    }
                    let Ok(array) = v.read_array() else { continue };
                    let nums: Vec<_> = array
                        .values()
                        .take(8)
                        .filter_map(|v| v.read_scalar().ok()?.to_f64().ok().map(|f| f as f32))
                        .collect();
                    if key == "position" && nums.len() >= 8 {
                        if nums[0] != 0. || nums[1] != 0. {
                            hint.city = [nums[0], size.height as f32 - nums[1]];
                        }
                        if nums[6] != 0. || nums[7] != 0. {
                            hint.port = [nums[6], size.height as f32 - nums[7]];
                        }
                    } else if key == "rotation" && nums.len() >= 4 {
                        hint.city_yaw = nums[0];
                        hint.port_yaw = nums[3];
                    }
                }
            }
        }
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
            dry,
        })
    }

    /// 检查地图像素索引是否为可放建筑的干地；海、湖、河岸及图外均返回 false。
    pub fn is_dry(&self, pixel: usize) -> bool {
        self.dry
            .get(pixel / 64)
            .is_some_and(|word| word & (1 << (pixel % 64)) != 0)
    }
}

fn models(content: &ContentRoot) -> Result<BTreeMap<String, Model>, Error> {
    let mut meshes = BTreeMap::new();
    let mut entities = BTreeMap::new();
    for stem in ["buildings", "mapitems"] {
        let file = content.read(format!("interface/assets/{stem}.gfx"))?;
        let tape = script::parse(&file)?;
        for (_, _, types) in tape.windows1252_reader().fields() {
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
                let scale = field(&obj, "scale")
                    .and_then(|s| s.trim_end_matches('f').parse().ok())
                    .unwrap_or(1.);
                meshes.insert(name, Model { file: path, scale });
            }
        }
        let file = content.read(format!("gfx/entities/{stem}.asset"))?;
        let tape = script::parse(&file)?;
        for (k, _, v) in tape.windows1252_reader().fields() {
            if k.read_str() != "entity" {
                continue;
            }
            let Ok(obj) = v.read_object() else { continue };
            if let Some(name) = field(&obj, "name") {
                entities.insert(name, (field(&obj, "pdxmesh"), field(&obj, "clone")));
            }
        }
    }
    let mut result = BTreeMap::new();
    for name in entities.keys().filter(|n| {
        n.contains("_city_")
            || n.contains("_house_")
            || n.contains("_fort_")
            || n.ends_with("_port")
            || n.starts_with("tax_building_")
            || n.starts_with("production_building_")
            || n.starts_with("manpower_building_")
            || *n == "flag"
            || *n == "capital_indicator"
    }) {
        let mut key = name;
        for _ in 0..entities.len() {
            let Some((mesh, parent)) = entities.get(key) else {
                break;
            };
            if let Some(mesh) = mesh {
                if let Some(model) = meshes.get(mesh) {
                    result.insert(name.clone(), model.clone());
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
    port: [f32; 2],
    city_yaw: f32,
    port_yaw: f32,
}
#[derive(Clone, Copy)]
struct Candidate {
    point: [f32; 2],
    radius: f32,
    score: f32,
}
impl Default for Candidate {
    fn default() -> Self {
        Self {
            point: [0.; 2],
            radius: 0.,
            score: f32::INFINITY,
        }
    }
}
fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

// 每个像素记录以它为右下角的最大同省干地方形。民居和堡垒共享这块干地。
fn place(
    w: usize,
    ids: &[u32],
    water: &[u8],
    river: Option<&[u8]>,
    kinds: &[ProvinceKind],
    hints: &[Hint],
) -> (Vec<Site>, Vec<u64>) {
    let mut squares = vec![0u8; ids.len()];
    let mut dry = vec![0; ids.len().div_ceil(64)];
    let mut cities = vec![Candidate::default(); hints.len()];
    let mut normals = vec![0.0; hints.len()];
    let mut ports = cities.clone();
    for (i, &id) in ids.iter().enumerate() {
        let k = id as usize;
        if kinds[k] != ProvinceKind::Land {
            continue;
        }
        let x = i % w;
        let y = i / w;
        let h = hints[k];
        let p = [x as f32 + 0.5, y as f32 + 0.5];
        let neighbors = [
            i - x + (x + w - 1) % w,
            i - x + (x + 1) % w,
            if y == 0 { i } else { i - w },
            if i + w < ids.len() { i + w } else { i },
        ];
        for (j, (dx, dy)) in neighbors
            .into_iter()
            .zip([(-1., 0.), (1., 0.), (0., -1.), (0., 1.)])
        {
            if kinds[ids[j] as usize] != ProvinceKind::Sea {
                continue;
            }
            let edge = [p[0] + 0.5 * dx, p[1] + 0.5 * dy];
            let score = dist(h.port, edge);
            if score < ports[k].score {
                ports[k] = Candidate {
                    point: edge,
                    radius: 0.,
                    score,
                };
                normals[k] = dx.atan2(dy);
            }
        }
        if water[4 * i + 1] != 0 || river.is_some_and(|r| r[4 * i + 3] != 0) {
            continue;
        }
        dry[i / 64] |= 1 << (i % 64);
        let mut side = 1;
        if x > 0 && y > 0 && ids[i - 1] == id && ids[i - w] == id && ids[i - w - 1] == id {
            side = (1 + squares[i - 1].min(squares[i - w]).min(squares[i - w - 1])).min(12);
        }
        squares[i] = side;
        let r = f32::from(side) * 0.5;
        let p = [x as f32 + 1. - r, y as f32 + 1. - r];
        let score = dist(h.city, p) + (6. - r).powi(2) * 5.;
        if score < cities[k].score {
            cities[k] = Candidate {
                point: p,
                radius: r,
                score,
            };
        }
    }
    let mut out = Vec::new();
    for (k, &h) in hints.iter().enumerate() {
        let port = ports[k];
        let yaw = if port.score.is_finite() {
            water_facing(w, ids, kinds, k as u32, port.point, normals[k], -h.port_yaw)
        } else {
            0.
        };
        for (kind, v, yaw) in [
            (Kind::City, cities[k], -h.city_yaw),
            (Kind::Port, port, yaw),
        ] {
            if v.score.is_finite() {
                out.push(Site {
                    province: k as u32,
                    kind,
                    point: v.point,
                    radius: v.radius,
                    yaw,
                });
            }
        }
    }
    (out, dry)
}

/// 港口模型的栈桥朝局部 +Z。用桥头/塔楼及两侧实际像素选方向，原版朝向用于同等合适的岸段。
fn water_facing(
    w: usize,
    ids: &[u32],
    kinds: &[ProvinceKind],
    province: u32,
    p: [f32; 2],
    normal: f32,
    preferred: f32,
) -> f32 {
    let sample = |x: f32, y: f32| {
        let y = y.floor() as i32;
        if y < 0 || y >= (ids.len() / w) as i32 {
            return 0;
        }
        ids[y as usize * w + (x.floor() as i32).rem_euclid(w as i32) as usize]
    };
    let mut best = (f32::NEG_INFINITY, normal);
    for angle in (0..64)
        .map(|i| normal + i as f32 * std::f32::consts::TAU / 64.)
        .chain([preferred])
    {
        let (dx, dy) = angle.sin_cos();
        // 近端的桥头必须在海上，塔基必须接自己的陆地。远岸和斜岸再用较宽的采样择优。
        if kinds[sample(p[0] + dx * 0.65, p[1] + dy * 0.65) as usize] != ProvinceKind::Sea
            || sample(p[0] - dx * 0.65, p[1] - dy * 0.65) != province
        {
            continue;
        }
        let mut score = 2. * (angle - preferred).cos() + 0.25 * (angle - normal).cos();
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roofs_fit_dry_pixels_and_only_sea_creates_a_port() {
        let w = 24;
        let mut ids = vec![1; w * 18];
        let mut rivers = vec![0; ids.len() * 4];
        for (i, id) in ids.iter_mut().enumerate() {
            *id = match i % w {
                1..=2 => 2,
                12..=15 | 23 => 3,
                16.. => 4,
                _ => 1,
            };
            if i / w == 7 {
                rivers[4 * i + 3] = 50;
            }
        }
        use ProvinceKind::*;
        let (sites, dry) = place(
            w,
            &ids,
            &vec![0; ids.len() * 4],
            Some(&rivers),
            &[Wasteland, Land, Sea, Lake, Land],
            &[Hint::default(); 5],
        );
        let ground = Settlements {
            dry,
            ..Default::default()
        };
        assert!(ground.is_dry(6 * w + 4));
        for wet in [7 * w + 4, 6 * w + 1, 6 * w + 14] {
            assert!(!ground.is_dry(wet));
        }
        for s in &sites {
            if s.kind == Kind::Port {
                assert_eq!(s.province, 1);
                let (dx, dy) = s.yaw.sin_cos();
                let at = |d: f32| {
                    ids[(s.point[1] + dy * d).floor() as usize * w
                        + (s.point[0] + dx * d).floor() as usize]
                };
                assert_eq!((at(0.65), at(-0.65)), (2, 1));
                continue;
            }
            for y in (s.point[1] - s.radius) as usize..(s.point[1] + s.radius) as usize {
                for x in (s.point[0] - s.radius) as usize..(s.point[0] + s.radius) as usize {
                    assert_eq!(ids[y * w + x], s.province);
                    assert_eq!(rivers[(y * w + x) * 4 + 3], 0);
                }
            }
        }
        assert_eq!(sites.len(), 3);
    }
}
