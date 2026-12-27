// SPDX-License-Identifier: GPL-3.0-only

//! 组合地图配置、省份定义和位图，提供与运行入口无关的地图查询。

mod adjacency;
mod anchors;
mod contact_cache;
pub mod graphics;
pub mod items;
mod lakes;
pub mod landmarks;
mod lettering;
pub(crate) mod regions;
pub mod seasons;
pub mod settlements;
pub use indexed::IndexedBitmap;
pub use lakes::apply_lake_levels;
pub use lettering::{InkLayout, InkPath};
mod bitmap;
mod config;
mod definitions;
pub(crate) mod indexed;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::{
    Error,
    content::{ContentRoot, ContentStack},
    encoding::Eu4Tape,
    script,
};

/// 读取 area.txt 一级区域里的省份编号；嵌套的 color 数组不属于省份名单。
pub fn province_areas(bytes: &[u8]) -> Result<BTreeMap<u32, u32>, String> {
    regions::areas(bytes).map(|(provinces, _)| provinces)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapSummary {
    pub width: u32,
    pub height: u32,
    /// 编号位于配置范围内的省份定义数量，包含没有出现在位图上的省份。
    pub defined_provinces: usize,
    /// 位图中实际出现且能唯一对应到编号的省份数量。
    pub mapped_provinces: usize,
    /// 颜色没有对应省份定义的像素数量。
    pub unassigned_pixels: usize,
}

type InkCacheKey = (Vec<u32>, u32, Option<u32>, String);

/// 地图声明的陆军驻地：浮点坐标以左上角为原点，朝向为绕竖轴的弧度。
#[derive(Debug, Clone, Copy)]
pub struct ArmySite {
    pub point: [f32; 2],
    pub yaw: f32,
}

/// 地图加载时一次读取驻军和贸易站，避免切换地图模式时重新解析摆位文件。
#[derive(Debug, Default)]
struct MapSites {
    armies: BTreeMap<u32, ArmySite>,
    trade: BTreeMap<u32, [f32; 2]>,
}

fn map_sites(
    content: &ContentRoot,
    config: &config::MapConfig,
    mapped: &BTreeSet<u32>,
) -> Result<MapSites, Error> {
    let mut sites = MapSites::default();
    let Some(path) = &config.positions else {
        return Ok(sites);
    };
    let file = match content.read(path) {
        Ok(file) => file,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(sites);
        }
        Err(error) => return Err(error),
    };
    let tape = script::parse(&file)?;
    for (key, _, value) in tape.eu4_reader().fields() {
        let Some(id) = key
            .read_str()
            .parse::<u32>()
            .ok()
            .filter(|id| mapped.contains(id))
        else {
            continue;
        };
        let Ok(obj) = value.read_object() else {
            continue;
        };
        let Some(array) = items::field(&obj, "position").and_then(|v| v.read_array().ok()) else {
            continue;
        };
        let slot = |index: usize| {
            let mut pair = array.values().skip(2 * index);
            let x = pair.next()?.read_scalar().ok()?.to_f64().ok()? as f32;
            let y = config.height as f32 - pair.next()?.read_scalar().ok()?.to_f64().ok()? as f32;
            ((0.0..config.width as f32).contains(&x) && (0.0..config.height as f32).contains(&y))
                .then_some([x, y])
        };
        if let Some(point) = slot(1) {
            let yaw = items::field(&obj, "rotation")
                .and_then(|v| v.read_array().ok())
                .and_then(|a| a.values().nth(1)?.read_scalar().ok()?.to_f64().ok())
                .unwrap_or_default() as f32;
            sites.armies.insert(id, ArmySite { point, yaw });
        }
        if let Some(point) = slot(4) {
            sites.trade.insert(id, point);
        }
    }
    Ok(sites)
}

#[derive(Debug)]
pub struct ProvinceMap {
    summary: MapSummary,
    defined_ids: BTreeSet<u32>,
    mapped_ids: BTreeSet<u32>,
    names: BTreeMap<u32, String>,
    // 按行保存省份编号，行内从左到右；0 表示该像素没有对应省份。
    pixels: Vec<u32>,
    ink_bounds: Vec<[i32; 4]>,
    ink_straits: lettering::InkStraits,
    ink_cache: std::sync::Mutex<BTreeMap<InkCacheKey, InkPath>>,
    nearby: Vec<(u32, u32, i32)>,
    sea_crossings: BTreeMap<(u32, u32), u32>,
    strait_endpoints: adjacency::StraitEndpoints,
    pub(crate) regions: regions::LabelRegions,
    anchors: BTreeMap<u32, [u32; 2]>,
    sites: MapSites,
    land_contacts: BTreeSet<(u32, u32)>,
    neighbors: BTreeSet<(u32, u32)>,
}

impl ProvinceMap {
    /// 从游戏目录读取地图配置，并按配置中的引用加载省份定义和位图。
    pub fn load(game_dir: impl AsRef<Path>) -> Result<Self, Error> {
        Self::load_from_stack(&ContentStack::single_base(game_dir.as_ref().to_path_buf()))
    }

    pub fn load_from_stack(stack: &ContentStack) -> Result<Self, Error> {
        Self::load_cached(stack, None)
    }

    pub(crate) fn load_cached(
        stack: &ContentStack,
        cache_dir: Option<&Path>,
    ) -> Result<Self, Error> {
        let content = ContentRoot::from_stack(stack);
        let config = config::MapConfig::parse(&content.read("map/default.map")?)?;
        let definitions = definitions::Definitions::parse(
            &content.read(&config.definitions)?,
            config.max_provinces,
        )?;
        let raster = bitmap::load(
            &content.read(&config.provinces)?,
            config.width,
            config.height,
            &definitions,
        )?;
        let mut signature =
            cache_dir.map(|_| contact_cache::Signature::new(config.width, config.height));
        let anchors = anchors::calculate(&raster.pixels, config.width, |id, y, start, end| {
            if let Some(key) = &mut signature {
                key.record(id, y, start, end);
            }
        });
        let calculate = || adjacency::calculate(&raster.pixels, config.width);
        let land_contacts = match (cache_dir, signature) {
            (Some(dir), Some(key)) => key.contacts(dir, calculate),
            _ => calculate(),
        };
        let mut neighbors = land_contacts.clone();
        let mut strait_endpoints = adjacency::StraitEndpoints::new();
        let sea_crossings = if let Some(path) = &config.adjacencies {
            adjacency::apply_crossings(&mut neighbors, &mut strait_endpoints, &content.read(path)?)?
        } else {
            BTreeMap::new()
        };

        Ok(Self {
            summary: MapSummary {
                width: config.width,
                height: config.height,
                defined_provinces: definitions.len(),
                mapped_provinces: raster.mapped_ids.len(),
                unassigned_pixels: raster.unassigned_pixels,
            },
            anchors,
            sites: map_sites(&content, &config, &raster.mapped_ids)?,
            sea_crossings,
            strait_endpoints,
            regions: Default::default(),
            ink_straits: Default::default(),
            ink_cache: Default::default(),
            nearby: lettering::nearby(&raster.pixels, config.width as usize),
            ink_bounds: lettering::bounds(
                &raster.pixels,
                config.width,
                config.max_provinces as usize,
            ),
            pixels: raster.pixels,
            defined_ids: definitions.ids,
            mapped_ids: raster.mapped_ids,
            names: definitions.names,
            land_contacts,
            neighbors,
        })
    }

    pub(crate) fn contacts(&self) -> &BTreeSet<(u32, u32)> {
        &self.land_contacts
    }

    pub fn province_areas(&self) -> &BTreeMap<u32, u32> {
        &self.regions.areas
    }

    pub fn summary(&self) -> &MapSummary {
        &self.summary
    }

    /// 包含未绘制的省份定义，用于校对历史文件和地理分类的引用。
    pub fn defined_province_ids(&self) -> &BTreeSet<u32> {
        &self.defined_ids
    }

    pub fn mapped_province_ids(&self) -> &BTreeSet<u32> {
        &self.mapped_ids
    }

    /// 定义表名称只作为本地化缺失时的回退，不参与省份身份识别。
    pub fn definition_name(&self, id: u32) -> Option<&str> {
        self.names.get(&id).map(String::as_str)
    }

    /// 按从上到下、从左到右的顺序借用像素编号，供显示层生成纹理。
    /// 编号 0 表示没有对应省份；显示层与坐标查询共用这一份数据。
    pub fn province_ids(&self) -> &[u32] {
        &self.pixels
    }

    pub fn province_anchor(&self, id: u32) -> Option<[u32; 2]> {
        self.anchors.get(&id).copied()
    }

    /// 按省份编号返回地图声明的驻军位置与朝向；缺少有效槽位时返回空。
    pub fn army_site(&self, id: u32) -> Option<ArmySite> {
        self.sites.armies.get(&id).copied()
    }

    /// 贸易站、节点界面和路线端点共用第五组坐标；缺失时取省内像素中心。
    pub fn trade_site(&self, id: u32) -> Option<[f32; 2]> {
        self.sites.trade.get(&id).copied().or_else(|| {
            self.province_anchor(id)
                .map(|[x, y]| [x as f32 + 0.5, y as f32 + 0.5])
        })
    }

    pub fn adjacent_pairs(&self) -> &BTreeSet<(u32, u32)> {
        &self.neighbors
    }

    /// 指定省份是原版海峡通道任一端时返回 true。
    pub fn has_strait(&self, id: u32) -> bool {
        self.sea_crossings.keys().any(|&(a, b)| a == id || b == id)
    }

    pub fn sea_crossings(&self) -> &BTreeMap<(u32, u32), u32> {
        &self.sea_crossings
    }

    /// 返回两岸的绘制端点，坐标原点为地图左上角。未声明的一端取两岸轮廓间最近的像素。
    pub fn strait_endpoints(&self, a: u32, b: u32) -> Option<[[u32; 2]; 2]> {
        let mut ends = *self.strait_endpoints.get(&(a.min(b), a.max(b)))?;
        if a > b {
            ends.swap(0, 1);
        }
        let MapSummary { width, height, .. } = self.summary;
        let explicit = |point: Option<[u32; 2]>| {
            point
                .filter(|&[x, y]| x < width && y < height)
                .map(|[x, y]| [x, height - 1 - y])
        };
        let [first, last] = ends.map(explicit);
        if let (Some(first), Some(last)) = (first, last) {
            return Some([first, last]);
        }
        let edge = |id: u32| {
            let [x0, y0, x1, y1] = self.ink_bounds.get(id as usize).copied()?;
            let pixel = |x: u32, y: u32| self.pixels[(y * width + x) as usize];
            let mut points = Vec::new();
            for y in y0 as u32..=y1.max(0) as u32 {
                for x in x0 as u32..=x1.max(0) as u32 {
                    if pixel(x, y) == id
                        && (pixel((x + width - 1) % width, y) != id
                            || pixel((x + 1) % width, y) != id
                            || y == 0
                            || pixel(x, y - 1) != id
                            || y + 1 == height
                            || pixel(x, y + 1) != id)
                    {
                        points.push([x, y]);
                    }
                }
            }
            Some(points)
        };
        let banks = [edge(a)?, edge(b)?];
        let mut best = None;
        let mut shortest = u64::MAX;
        for &[ax, ay] in &banks[0] {
            for &[bx, by] in &banks[1] {
                let dx = ax.abs_diff(bx);
                let distance =
                    u64::from(dx.min(width - dx)).pow(2) + u64::from(ay.abs_diff(by)).pow(2);
                if distance < shortest {
                    shortest = distance;
                    best = Some([[ax, ay], [bx, by]]);
                }
            }
        }
        let [ax, bx] = best?;
        Some([first.unwrap_or(ax), last.unwrap_or(bx)])
    }

    /// 按像素坐标查询省份：左上角为 (0, 0)，向右、向下递增。
    /// 无省份的像素返回 `Ok(None)`，坐标越界返回错误。
    pub fn province_at(&self, x: u32, y: u32) -> Result<Option<u32>, Error> {
        let MapSummary { width, height, .. } = self.summary;
        if x >= width || y >= height {
            return Err(Error::OutOfBounds {
                x,
                y,
                width,
                height,
            });
        }
        let id = self.pixels[y as usize * width as usize + x as usize];
        Ok((id != 0).then_some(id))
    }
}

/// 读取地形图的调色板序号。左上角为第一行，和省份位图的方向一致。
pub fn palette_indices(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let image = indexed::read_indexed(bytes)?;
    Ok((image.width, image.height, image.indices))
}

/// 从原版 BMP 返回宽、高和顶行在前的 RGB 字节；拒绝不受支持的 BMP 格式。
pub fn bitmap_rgb(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let image = indexed::read_rgb(bytes)?;
    Ok((image.width, image.height, image.pixels.into_flattened()))
}

#[cfg(test)]
#[path = "../tests/unit/map.rs"]
mod tests;
