// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::ProvinceKind;
use augustus_eu4::world::OpeningWorld;
use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

pub(crate) const PALETTE_WIDTH: usize = 256;
pub(crate) const PALETTE_STRIDE: usize = 12;

/// 每省占三格 RGBA8：归属编号、所有者底色和占领条纹色。
#[derive(Default)]
pub(crate) struct PoliticalPalette {
    entries: Vec<[u8; PALETTE_STRIDE]>,
}

pub(crate) fn name_overrides(world: &OpeningWorld) -> BTreeMap<String, String> {
    world
        .state()
        .country_entries()
        .filter_map(|(tag, country)| {
            country
                .override_name
                .clone()
                .map(|name| (tag.clone(), name))
        })
        .collect()
}

impl PoliticalPalette {
    /// 从初始、换剧本或恢复后的世界建立省份查找表；不读取地图像素。
    pub(crate) fn new(world: &OpeningWorld, countries: &BTreeMap<String, u32>) -> Self {
        let ids = world.map().defined_province_ids();
        let count = ids.last().copied().unwrap_or(0) as usize + 1;
        let mut palette = Self {
            entries: vec![[0; PALETTE_STRIDE]; count.next_multiple_of(PALETTE_WIDTH)],
        };
        for id in std::iter::once(0).chain(ids.iter().copied()) {
            palette.entries[id as usize] = province_entry(world, countries, id);
        }
        for (id, tag) in
            world.wasteland_fills(|id| world.state().province_owner(id).map(|c| c.tag()))
        {
            palette.entries[id as usize] = wasteland_entry(world, countries, id, Some(tag));
        }
        palette
    }

    fn refresh_with_diff(
        &mut self,
        world: &OpeningWorld,
        countries: &BTreeMap<String, u32>,
        dirty: impl IntoIterator<Item = u32>,
    ) -> PaletteRefreshResult {
        let mut result = PaletteRefreshResult::default();
        let mut affected = BTreeSet::<u32>::new();
        for id in dirty {
            if !world
                .state()
                .province(id)
                .is_some_and(|p| p.kind == ProvinceKind::Land)
            {
                continue;
            }
            result.provinces_checked += 1;
            let next = province_entry(world, countries, id);
            let previous = &self.entries[id as usize];
            if previous[..4] != next[..4] {
                result.ownership_changed = true;
            }
            if previous[..8] != next[..8] {
                affected.extend(world.adjacent_wastelands(id));
            }
            if self.replace(id, next, &mut result) {
                result.provinces_updated += 1;
            }
        }
        for id in affected {
            let tag = world.wasteland_fill_for(id, |land| {
                world.state().province_owner(land).map(|c| c.tag())
            });
            if self.replace(id, wasteland_entry(world, countries, id, tag), &mut result) {
                result.wastelands_updated += 1;
            }
        }
        result
    }

    fn replace(
        &mut self,
        id: u32,
        next: [u8; PALETTE_STRIDE],
        result: &mut PaletteRefreshResult,
    ) -> bool {
        let slot = &mut self.entries[id as usize];
        if *slot == next {
            return false;
        }
        if (slot[..4] == [0; 4]) != (next[..4] == [0; 4]) {
            result.fill_mask_changed.push(id);
        }
        *slot = next;
        result.changed.push((id, next));
        true
    }

    /// 仅在地形准备时展开颜色图，供海岸和地表图层烘焙。
    pub(crate) fn raster_colors(&self, ids: &[u32]) -> Vec<u8> {
        let mut colors: Vec<[u8; 4]> = Vec::with_capacity(ids.len());
        for run in ids.chunk_by(|a, b| a == b) {
            let rgba = self.entries[run[0] as usize][4..8].try_into().unwrap();
            colors.resize(colors.len() + run.len(), rgba);
        }
        colors.into_flattened()
    }

    pub fn filled(&self, id: u32) -> bool {
        self.entries
            .get(id as usize)
            .is_some_and(|entry| entry[..4] != [0; 4])
    }
}

#[derive(Default)]
pub(crate) struct PaletteRefreshResult {
    pub provinces_checked: u32,
    pub provinces_updated: u32,
    pub wastelands_updated: u32,
    pub ownership_changed: bool,
    pub fill_mask_changed: Vec<u32>,
    pub changed: Vec<(u32, [u8; PALETTE_STRIDE])>,
}

pub(crate) struct PaletteTextureCache {
    pub palette: PoliticalPalette,
    image: Gd<Image>,
    pub texture: Gd<ImageTexture>,
}

impl PaletteTextureCache {
    fn image(palette: &PoliticalPalette) -> Option<Gd<Image>> {
        Image::create_from_data(
            PALETTE_WIDTH as i32,
            (palette.entries.len() * 3 / PALETTE_WIDTH) as i32,
            false,
            Format::RGBA8,
            &PackedByteArray::from(palette.entries.as_flattened()),
        )
    }

    pub fn new(palette: PoliticalPalette) -> Option<Self> {
        let image = Self::image(&palette)?;
        let texture = ImageTexture::create_from_image(&image)?;
        Some(Self {
            palette,
            image,
            texture,
        })
    }

    pub fn reset(&mut self, palette: PoliticalPalette) -> Option<()> {
        self.image = Self::image(&palette)?;
        self.palette = palette;
        self.texture.update(&self.image);
        Some(())
    }

    pub fn fill_mask(&self) -> PackedByteArray {
        self.palette
            .entries
            .iter()
            .map(|entry| u8::from(entry[..4] != [0; 4]))
            .collect()
    }

    pub fn refresh(
        &mut self,
        world: &OpeningWorld,
        countries: &BTreeMap<String, u32>,
        ids: impl IntoIterator<Item = u32>,
    ) -> PaletteRefreshResult {
        let result = self.palette.refresh_with_diff(world, countries, ids);
        for &(id, entry) in &result.changed {
            for (slot, &[r, g, b, a]) in entry.as_chunks::<4>().0.iter().enumerate() {
                let offset = id as usize * 3 + slot;
                self.image.set_pixel(
                    (offset % PALETTE_WIDTH) as i32,
                    (offset / PALETTE_WIDTH) as i32,
                    Color::from_rgba8(r, g, b, a),
                );
            }
        }
        if !result.changed.is_empty() {
            self.texture.update(&self.image);
        }
        result
    }
}

fn wasteland_entry(
    world: &OpeningWorld,
    countries: &BTreeMap<String, u32>,
    id: u32,
    tag: Option<&str>,
) -> [u8; PALETTE_STRIDE] {
    let mut entry = province_entry(world, countries, id);
    if let Some(tag) = tag {
        // 动态国家可能尚未进入本帧的渲染编号表；未知标签保持无效归属，
        // 颜色退回地图默认底色，避免刷新过程中出现越界。
        let owner = countries.get(tag).copied().unwrap_or(0);
        entry[..4].copy_from_slice(&owner.to_le_bytes());
        entry[4..7].copy_from_slice(&world.country_color(tag).unwrap_or([170, 164, 145]));
    }
    entry
}

fn province_entry(
    world: &OpeningWorld,
    countries: &BTreeMap<String, u32>,
    id: u32,
) -> [u8; PALETTE_STRIDE] {
    let owner = world
        .state()
        .province_owner(id)
        .and_then(|country| countries.get(country.tag()).copied())
        .unwrap_or(0);
    let [o0, o1, o2, o3] = owner.to_le_bytes();
    let [[r, g, b, a], [cr, cg, cb, ca]] = world.province_colors(id);
    [o0, o1, o2, o3, r, g, b, a, cr, cg, cb, ca]
}

#[cfg(test)]
#[path = "../tests/unit/political_map.rs"]
mod tests;
