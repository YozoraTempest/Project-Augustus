// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::ProvinceKind;
use augustus_eu4::world::OpeningWorld;
use godot::{
    classes::{Image, image::Format},
    prelude::*,
};

pub(crate) const PALETTE_WIDTH: usize = 256;
pub(crate) const PALETTE_STRIDE: usize = 12;

/// 每省占三格 RGBA8：归属编号、所有者底色和占领条纹色。
#[derive(Default)]
pub(crate) struct PoliticalPalette {
    entries: Vec<[u8; PALETTE_STRIDE]>,
    filled_wastelands: BTreeSet<u32>,
}

impl PoliticalPalette {
    /// 从初始、换剧本或恢复后的世界建立省份查找表；不读取地图像素。
    pub(crate) fn new(world: &OpeningWorld, countries: &BTreeMap<String, u32>) -> Self {
        let ids = world.map().defined_province_ids();
        let count = ids.last().copied().unwrap_or(0) as usize + 1;
        let mut palette = Self {
            entries: vec![[0; PALETTE_STRIDE]; count.next_multiple_of(PALETTE_WIDTH)],
            filled_wastelands: BTreeSet::new(),
        };
        for id in std::iter::once(0).chain(ids.iter().copied()) {
            palette.entries[id as usize] = province_entry(world, countries, id);
        }
        palette.refresh_wastelands(world, countries);
        palette
    }

    /// 应用已提交的脏省份，只有颜色或归属变化时才返回 true。
    /// 占领只换颜色；陆地换所有者时才重算荒地的邻省投票。
    pub(crate) fn refresh(
        &mut self,
        world: &OpeningWorld,
        countries: &BTreeMap<String, u32>,
        dirty: impl IntoIterator<Item = u32>,
    ) -> bool {
        let mut changed = false;
        let mut ownership_changed = false;
        for id in dirty {
            if !world
                .state()
                .province(id)
                .is_some_and(|province| province.kind == ProvinceKind::Land)
            {
                continue;
            }
            let next = province_entry(world, countries, id);
            let slot = &mut self.entries[id as usize];
            if *slot != next {
                changed = true;
                ownership_changed |= slot[..4] != next[..4];
                *slot = next;
            }
        }
        if ownership_changed {
            self.refresh_wastelands(world, countries);
        }
        changed
    }

    fn refresh_wastelands(&mut self, world: &OpeningWorld, countries: &BTreeMap<String, u32>) {
        let mut previous = std::mem::take(&mut self.filled_wastelands);
        for (id, tag) in
            world.wasteland_fills(|id| world.state().province_owner(id).map(|c| c.tag()))
        {
            let mut next = province_entry(world, countries, id);
            next[..4].copy_from_slice(&countries[tag].to_le_bytes());
            if let Some(rgb) = world.country_color(tag) {
                next[4..7].copy_from_slice(&rgb);
            }
            let slot = &mut self.entries[id as usize];
            if *slot != next {
                *slot = next;
            }
            previous.remove(&id);
            self.filled_wastelands.insert(id);
        }
        for id in previous {
            self.entries[id as usize] = province_entry(world, countries, id);
        }
    }

    /// 创建与历史预览同规格的上传图像；现有纹理可直接 update。
    pub(crate) fn image(&self) -> Option<Gd<Image>> {
        Image::create_from_data(
            PALETTE_WIDTH as i32,
            (self.entries.len() * (PALETTE_STRIDE / 4) / PALETTE_WIDTH) as i32,
            false,
            Format::RGBA8,
            &PackedByteArray::from(self.entries.as_flattened()),
        )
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

    /// 返回树林 CPU 剔除所用的省级政治填色标记。
    pub(crate) fn fill_mask(&self) -> PackedByteArray {
        self.entries
            .iter()
            .map(|entry| u8::from(entry[..4] != [0; 4]))
            .collect()
    }
}

fn province_entry(
    world: &OpeningWorld,
    countries: &BTreeMap<String, u32>,
    id: u32,
) -> [u8; PALETTE_STRIDE] {
    let owner = world
        .state()
        .province_owner(id)
        .map_or(0, |country| countries[country.tag()]);
    let [o0, o1, o2, o3] = owner.to_le_bytes();
    let [[r, g, b, a], [cr, cg, cb, ca]] = world.province_colors(id);
    [o0, o1, o2, o3, r, g, b, a, cr, cg, cb, ca]
}

#[cfg(test)]
mod tests {
    use super::*;
    use augustus_core::{
        Country, Simulation, World,
        debug::{DebugCommand, DebugContext, execute_debug},
    };

    #[test]
    fn control_changes_only_the_occupation_ink_and_recovery_clears_it() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../godot/tests/fixtures/m15_world");
        let mut opening = OpeningWorld::load(path).unwrap();
        let mut provinces = opening.state().provinces().clone();
        let countries = BTreeMap::from([("FRA".into(), 513), ("ENG".into(), 2)]);
        let mut palette = PoliticalPalette::new(&opening, &countries);
        let unchanged = palette.entries[2];
        let unoccupied = [1, 2, 0, 0, 100, 120, 140, 255, 0, 0, 0, 0];
        assert_eq!(palette.entries[1], unoccupied);
        assert_eq!(&palette.entries[0][4..8], &[15, 20, 26, 255]);

        // ENG has no color definition here, so only its stripes use the neutral color.
        provinces.get_mut(&1).unwrap().controller = Some("ENG".into());
        *opening.state_mut() = World::new(
            [
                opening.state().countries()["FRA"].clone(),
                Country::new("ENG"),
            ],
            provinces,
            [1, 2],
            [],
            opening.state().military_rules().clone(),
            [],
        )
        .unwrap();
        assert!(palette.refresh(&opening, &countries, [1]));
        assert_eq!(
            palette.entries[1],
            [1, 2, 0, 0, 100, 120, 140, 255, 170, 164, 145, 255]
        );
        assert_eq!(palette.entries[2], unchanged);
        assert!(!palette.refresh(&opening, &countries, [1, 2]));
        assert_eq!(
            palette.raster_colors(&[2, 1, 1, 2]),
            [
                &unchanged[4..8],
                &unoccupied[4..8],
                &unoccupied[4..8],
                &unchanged[4..8]
            ]
            .concat()
        );
        let mut provinces = opening.state().provinces().clone();
        provinces.get_mut(&1).unwrap().controller = Some("FRA".into());
        *opening.state_mut() = World::new(
            [
                opening.state().countries()["FRA"].clone(),
                Country::new("ENG"),
            ],
            provinces,
            [1, 2],
            [],
            opening.state().military_rules().clone(),
            [],
        )
        .unwrap();
        assert!(palette.refresh(&opening, &countries, [1]));
        assert_eq!(palette.entries[1], unoccupied);
        assert_eq!(palette.entries[2], unchanged);
    }

    #[test]
    fn vanilla_land_transfer_retracts_an_old_wasteland_fill() {
        let Ok(path) = std::env::var("AUGUSTUS_EU4_DIR") else {
            return;
        };
        let mut opening = OpeningWorld::load(path).unwrap();
        let countries = opening
            .state()
            .countries()
            .keys()
            .enumerate()
            .map(|(i, tag)| (tag.clone(), i as u32 + 1))
            .collect();
        let mut palette = PoliticalPalette::new(&opening, &countries);
        let (province, tag, wasteland) = {
            let owner = |id| {
                opening
                    .state()
                    .province_owner(id)
                    .map(|country| country.tag())
            };
            let before = opening.wasteland_fills(owner);
            opening
                .map()
                .mapped_province_ids()
                .iter()
                .filter_map(|&p| Some((p, owner(p)?)))
                .find_map(|(p, old)| {
                    let tag = if old == "FRA" { "ENG" } else { "FRA" };
                    let after =
                        opening.wasteland_fills(|i| if i == p { Some(tag) } else { owner(i) });
                    let (w, _) = before
                        .iter()
                        .find(|(w, _)| !after.iter().any(|(id, _)| id == w))?;
                    Some((p, tag, *w))
                })
                .expect("vanilla contains a wasteland with a one-vote lead")
        };
        assert_ne!(palette.entries[wasteland as usize][..4], [0; 4]);
        let mut clock = Simulation::new(opening.start_date());
        execute_debug(
            &mut DebugContext {
                world: opening.state_mut(),
                simulation: &mut clock,
                player: &mut None,
                debug_tainted: &mut false,
            },
            DebugCommand::OwnProvince {
                province,
                country: Some(tag.into()),
                with_core: false,
            },
        )
        .unwrap();
        let dirty = opening.state_mut().take_change_log();
        assert!(palette.refresh(&opening, &countries, dirty.provinces));
        assert_eq!(
            palette.entries[wasteland as usize],
            [0, 0, 0, 0, 83, 80, 72, 254, 0, 0, 0, 0]
        );
        assert_eq!(
            palette.entries,
            PoliticalPalette::new(&opening, &countries).entries
        );
    }
}
