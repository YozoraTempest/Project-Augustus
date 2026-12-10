// SPDX-License-Identifier: GPL-3.0-only

//! 地图资源桥接。地图状态由 AugustusSession 持有，渲染器只缓存 Godot 资源句柄。

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    thread::{self, JoinHandle},
};

use augustus_eu4::world::ScenarioGeography;
use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

use crate::{
    exploration_fog::{self, SurfaceKey},
    session::AugustusSession,
};

#[path = "political_map.rs"]
pub(crate) mod political_map;

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct AugustusMapRenderer {
    session: Option<Gd<AugustusSession>>,
    map_texture: Option<Gd<ImageTexture>>,
    terrain_color: Option<Gd<ImageTexture>>,
    terrain_atlas: Option<Gd<ImageTexture>>,
    terrain_index: Option<Gd<ImageTexture>>,
    water_color: Option<Gd<ImageTexture>>,
    water_detail: Option<Gd<ImageTexture>>,
    country_border: Option<Gd<ImageTexture>>,
    province_border: Option<Gd<ImageTexture>>,
    exploration: Exploration,
}

#[godot_api]
impl AugustusMapRenderer {
    #[func]
    fn bind_session(&mut self, session: Gd<AugustusSession>) {
        let textures = session.bind().texture_snapshot();
        self.exploration.bind(session.bind().shared_geography());
        self.session = Some(session);
        self.map_texture = textures[0].clone();
        self.terrain_color = textures[1].clone();
        self.terrain_atlas = textures[2].clone();
        self.terrain_index = textures[3].clone();
        self.water_color = textures[4].clone();
        self.water_detail = textures[5].clone();
        self.country_border = textures[6].clone();
        self.province_border = self
            .session
            .as_ref()
            .and_then(|session| session.bind().province_border_texture());
    }

    #[func]
    fn get_map_texture(&self) -> Option<Gd<ImageTexture>> {
        self.map_texture.clone()
    }

    #[func]
    fn get_political_palette(&self) -> Option<Gd<ImageTexture>> {
        self.session
            .as_ref()
            .and_then(|session| session.bind().political_palette_texture())
    }

    #[func]
    fn get_terrain_color_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_color.clone()
    }

    #[func]
    fn get_terrain_atlas_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_atlas.clone()
    }

    #[func]
    fn get_terrain_index_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_index.clone()
    }

    #[func]
    fn get_water_color_texture(&self) -> Option<Gd<ImageTexture>> {
        self.water_color.clone()
    }

    #[func]
    fn get_water_detail_texture(&self) -> Option<Gd<ImageTexture>> {
        self.water_detail.clone()
    }

    #[func]
    fn get_country_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.country_border.clone()
    }

    #[func]
    fn get_province_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.province_border.clone()
    }

    /// 返回共享地图着色器所用的增强地表纹理；原版资源不齐时返回空字典。
    #[func]
    fn get_surface_details(&self) -> VarDictionary {
        self.session
            .as_ref()
            .map_or_else(VarDictionary::new, |session| {
                session.bind().surface_details()
            })
    }

    /// 请求指定视野的羊皮地表，同时返回本帧可显示的地表。实时战争视野变更复用地表。
    #[func]
    fn request_exploration_surface(
        &mut self,
        states: PackedByteArray,
        grid: Vector2i,
        ground: PackedFloat32Array,
        rebind: bool,
    ) -> VarDictionary {
        self.exploration
            .request(states.as_slice(), grid, ground.as_slice(), rebind)
    }

    /// 在主线程提交已完成的羊皮纹理。后台任务等待时返回空字典。
    #[func]
    fn poll_exploration_surface(&mut self) -> VarDictionary {
        self.exploration.poll()
    }
}

type FinishedSurface = ([u32; 2], Vec<u8>, Vec<f32>);

#[derive(Default)]
struct Exploration {
    geography: Option<Arc<ScenarioGeography>>,
    generation: u64,
    wanted: Option<SurfaceKey>,
    queued_ground: Option<Vec<f32>>,
    running: Option<(SurfaceKey, JoinHandle<FinishedSurface>)>,
    shown: Option<(SurfaceKey, VarDictionary)>,
}

impl Exploration {
    fn bind(&mut self, geography: Option<Arc<ScenarioGeography>>) {
        if self
            .geography
            .as_ref()
            .zip(geography.as_ref())
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
        {
            return;
        }
        self.geography = geography;
        self.generation += 1;
        self.wanted = None;
        self.queued_ground = None;
        self.shown = None;
    }

    fn request(
        &mut self,
        states: &[u8],
        grid: Vector2i,
        ground: &[f32],
        rebind: bool,
    ) -> VarDictionary {
        let grid = if grid.x > 1 && grid.y > 1 && ground.len() == grid.x as usize * grid.y as usize
        {
            [grid.x as usize, grid.y as usize]
        } else {
            [0, 0]
        };
        let wanted = (!states.is_empty() && self.geography.is_some()).then(|| SurfaceKey {
            generation: self.generation,
            grid,
            known: states.iter().map(|&state| state != 0).collect(),
        });
        if self.wanted == wanted {
            return if rebind {
                self.update(true)
            } else {
                VarDictionary::new()
            };
        }
        self.shown = self
            .shown
            .take()
            .filter(|(shown, _)| wanted.as_ref().is_some_and(|key| shown.can_show_in(key)));
        self.queued_ground = wanted.as_ref().and_then(|key| {
            let ready = self.shown.as_ref().is_some_and(|(shown, _)| shown == key);
            let underway = self
                .running
                .as_ref()
                .is_some_and(|(running, _)| running == key);
            (!ready && !underway).then(|| ground.to_vec())
        });
        self.wanted = wanted;
        self.start();
        self.update(true)
    }

    fn start(&mut self) {
        if self.running.is_some() {
            return;
        }
        let Some(ground) = self.queued_ground.take() else {
            return;
        };
        let key = self.wanted.as_ref().unwrap().clone();
        let SurfaceKey {
            grid, ref known, ..
        } = key;
        let known = known.clone();
        let geography = self.geography.as_ref().unwrap().clone();
        self.running = Some((
            key,
            thread::spawn(move || {
                let map = geography.map();
                let summary = map.summary();
                let width = summary.width as usize;
                let ids = map.province_ids();
                let rim = exploration_fog::rim(ids, &known, width);
                let heights = if grid[0] > 0 {
                    exploration_fog::relief(ids, &known, width, grid[0], &ground)
                } else {
                    Vec::new()
                };
                ([summary.width, summary.height], rim, heights)
            }),
        ));
    }

    fn poll(&mut self) -> VarDictionary {
        let Some((key, job)) = self.running.take_if(|(_, job)| job.is_finished()) else {
            return VarDictionary::new();
        };
        let mut changed = false;
        if self.wanted.as_ref() == Some(&key)
            && let Ok((dimensions, rim, heights)) = job.join()
            && let Some(image) = Image::create_from_data(
                dimensions[0] as i32,
                dimensions[1] as i32,
                false,
                Format::R8,
                &PackedByteArray::from(rim.as_slice()),
            )
            && let Some(texture) = ImageTexture::create_from_image(&image)
        {
            let mut surface = VarDictionary::new();
            surface.set("rim", &texture);
            surface.set("heights", &PackedFloat32Array::from(heights.as_slice()));
            self.shown = Some((key, surface));
            changed = true;
        }
        self.start();
        self.update(changed)
    }

    fn update(&self, include_surface: bool) -> VarDictionary {
        let mut update = VarDictionary::new();
        update.set("pending", self.running.is_some());
        if include_surface {
            update.set(
                "surface",
                &self
                    .shown
                    .as_ref()
                    .map_or_else(VarDictionary::new, |(_, surface)| surface.clone()),
            );
        }
        update
    }
}

/// Pure-Rust diff for the small set of army marker data needed by the map.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ArmyMarkerDiff {
    pub changed: Vec<u32>,
    pub removed: Vec<u32>,
}

pub(crate) fn diff_army_markers<T: Copy + PartialEq>(
    previous: &mut BTreeMap<u32, T>,
    current: &[(u32, T)],
    forced: &BTreeSet<u32>,
) -> ArmyMarkerDiff {
    let current_ids: BTreeSet<u32> = current.iter().map(|(id, _)| *id).collect();
    let changed = current
        .iter()
        .filter_map(|(id, fingerprint)| {
            let changed = previous.get(id).copied() != Some(*fingerprint) || forced.contains(id);
            previous.insert(*id, *fingerprint);
            changed.then_some(*id)
        })
        .collect();
    let mut removed = Vec::new();
    previous.retain(|id, _| {
        let keep = current_ids.contains(id);
        if !keep {
            removed.push(*id);
        }
        keep
    });
    ArmyMarkerDiff { changed, removed }
}

pub(crate) fn assign_country_render_ids<'a>(
    tags: impl IntoIterator<Item = &'a str>,
) -> BTreeMap<String, u32> {
    tags.into_iter()
        .enumerate()
        .map(|(index, tag)| (tag.to_owned(), index as u32 + 1))
        .collect()
}

pub(crate) fn normalize_dirty_provinces(values: &[i64]) -> Option<Vec<u32>> {
    values
        .iter()
        .copied()
        .map(u32::try_from)
        .collect::<Result<BTreeSet<_>, _>>()
        .ok()
        .map(|ids| ids.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::{
        ArmyMarkerDiff, assign_country_render_ids, diff_army_markers, normalize_dirty_provinces,
    };
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn marker_diff_only_reports_precise_changes_and_removals() {
        let mut previous = BTreeMap::from([(1, 10), (2, 20), (3, 30)]);
        let current = [(1, 10), (2, 21), (4, 40)];
        let diff = diff_army_markers(&mut previous, &current, &BTreeSet::new());
        assert_eq!(
            diff,
            ArmyMarkerDiff {
                changed: vec![2, 4],
                removed: vec![3]
            }
        );
        assert_eq!(previous, BTreeMap::from([(1, 10), (2, 21), (4, 40)]));
    }

    #[test]
    fn visible_markers_can_be_forced_even_without_fingerprint_changes() {
        let mut previous = BTreeMap::from([(1, 10), (2, 20)]);
        let diff = diff_army_markers(&mut previous, &[(1, 10), (2, 20)], &BTreeSet::from([2]));
        assert_eq!(diff.changed, vec![2]);
        assert!(diff.removed.is_empty());
    }

    #[test]
    fn country_render_ids_are_one_based_and_follow_tag_order() {
        let ids = assign_country_render_ids(["AAA", "BBB", "ZZZ"]);
        assert_eq!(ids["AAA"], 1);
        assert_eq!(ids["BBB"], 2);
        assert_eq!(ids["ZZZ"], 3);
    }

    #[test]
    fn dirty_provinces_are_sorted_deduplicated_and_reject_invalid_ids() {
        assert_eq!(
            normalize_dirty_provinces(&[5, 2, 5, 1]),
            Some(vec![1, 2, 5])
        );
        assert_eq!(normalize_dirty_provinces(&[1, -1]), None);
    }
}
