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

#[path = "institution_map.rs"]
mod institution_map;
#[path = "thematic_map.rs"]
mod thematic_map;

#[path = "political_map.rs"]
pub(crate) mod political_map;

#[path = "trade_map.rs"]
mod trade_map;

#[path = "trade_labels.rs"]
mod trade_labels;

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
    thematic: thematic_map::ThematicMap,
    institutions: institution_map::InstitutionMap,
    trade: trade_map::TradeMap,
    trade_labels: trade_labels::TradeLabels,
    macro_overlay: Option<Gd<ImageTexture>>,
    macro_colors: Vec<[u8; 4]>,
}

#[godot_api]
impl AugustusMapRenderer {
    #[func]
    fn bind_session(&mut self, session: Gd<AugustusSession>) {
        let textures = session.bind().texture_snapshot();
        self.exploration.bind(session.bind().shared_geography());
        self.thematic = Default::default();
        self.institutions = Default::default();
        self.trade = Default::default();
        self.trade_labels = Default::default();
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
    fn refresh_dirty_provinces(&mut self, province_ids: PackedInt64Array) -> VarDictionary {
        let start = std::time::Instant::now();
        let stats = match (
            &mut self.session,
            normalize_dirty_provinces(province_ids.as_slice()),
        ) {
            (Some(session), Some(ids)) => session.bind_mut().refresh_palette_provinces(ids),
            _ => Default::default(),
        };
        let elapsed = start.elapsed().as_micros() as i64;
        let mut result = VarDictionary::new();
        result.set("checked", stats.provinces_checked);
        result.set("updated", stats.provinces_updated);
        result.set("wastelands", stats.wastelands_updated);
        result.set("ownership_changed", stats.ownership_changed);
        result.set("uploaded", !stats.changed.is_empty());
        result.set("elapsed_usec", elapsed);
        result
    }

    #[constant]
    const DIRTY_INSTITUTIONS: i64 = augustus_core::DirtyDomains::INSTITUTIONS.as_i64();

    #[func]
    fn thematic_keys(&self) -> PackedStringArray {
        thematic_map::MODES
            .iter()
            .map(|(key, _)| GString::from(*key))
            .collect()
    }

    #[func]
    fn thematic_palette(
        &mut self,
        key: GString,
        selected: GString,
        armies: PackedInt64Array,
        ids: PackedInt64Array,
        full: bool,
    ) -> Option<Gd<ImageTexture>> {
        let session = self.session.as_ref()?.bind();
        let (opening, Some(player)) = session.map_context()? else {
            self.thematic = Default::default();
            return None;
        };
        let key = key.to_string();
        let (_, mode) = thematic_map::MODES.iter().find(|(k, _)| *k == key)?;
        self.thematic.refresh(
            opening,
            player,
            session.map_content(),
            thematic_map::Request {
                mode: *mode,
                date: session.world_date(opening),
                selected: &selected.to_string(),
                armies: armies.as_slice(),
                dirty: (!full).then_some(ids.as_slice()),
            },
        )
    }

    #[func]
    fn thematic_truce_expired(&self) -> bool {
        let (Some(until), Some(session)) = (self.thematic.next_truce, &self.session) else {
            return false;
        };
        let session = session.bind();
        session
            .map_context()
            .is_some_and(|(opening, _)| session.world_date(opening) >= until)
    }

    #[func]
    fn thematic_hover(&self, id: u32) -> GString {
        let Some(session) = &self.session else {
            return GString::new();
        };
        let session = session.bind();
        let Some((opening, Some(player))) = session.map_context() else {
            return GString::new();
        };
        self.thematic
            .hover(opening, player, id, session.world_date(opening))
            .as_deref()
            .unwrap_or_default()
            .into()
    }

    #[func]
    fn set_map_mode_institution(&mut self, id: GString, date: i64) -> Option<Gd<ImageTexture>> {
        let session = self.session.as_ref()?.bind();
        let (world, player) = session.map_context()?;
        self.institutions
            .refresh(world, player, id.to_string(), date)
    }

    #[func]
    fn institution_origins(&self) -> VarDictionary {
        if let Some(session) = &self.session
            && let Some((world, _)) = session.bind().map_context()
        {
            return self.institutions.origins(world.state());
        }
        VarDictionary::new()
    }

    #[func]
    fn set_macrobuilder_overlay(&mut self, states: PackedInt64Array) -> Option<Gd<ImageTexture>> {
        use political_map::PALETTE_WIDTH;
        let session = self.session.as_ref()?.bind();
        let (world, _) = session.map_context()?;
        let ids = world.map().defined_province_ids();
        let len = (*ids.last()? as usize + 1).next_multiple_of(PALETTE_WIDTH);
        let mut colors = vec![[0; 4]; len];
        colors[0] = world.province_colors(0)[0];
        for &id in ids {
            colors[id as usize] = world.province_colors(id)[0];
        }
        for pair in states.as_slice().chunks_exact(2) {
            let Some(slot) = colors.get_mut(pair[0] as usize) else {
                continue;
            };
            // The renderer input can carry a development price tint above the state byte.
            let tint = ((pair[1] >> 8) & 255) as u8;
            *slot = match pair[1] & 255 {
                1 => [48 + tint / 4, 181 - tint / 3, 88 - tint / 4, 255],
                2 => [229, 164, 43, 255],
                3 => [71, 176, 231, 255],
                4 => [59, 61, 65, 255],
                _ => continue,
            };
        }
        if colors == self.macro_colors {
            return self.macro_overlay.clone();
        }
        let image = Image::create_from_data(
            PALETTE_WIDTH as i32,
            (len / PALETTE_WIDTH) as i32,
            false,
            Format::RGBA8,
            &PackedByteArray::from(colors.as_flattened()),
        )?;
        self.macro_overlay = ImageTexture::create_from_image(&image);
        self.macro_colors = colors;
        self.macro_overlay.clone()
    }

    #[func]
    fn institution_hover(&self, id: u32) -> Array<VarDictionary> {
        if let Some(session) = &self.session
            && let Some((world, _)) = session.bind().map_context()
        {
            return self.institutions.hover(world.state(), id);
        }
        Array::new()
    }

    #[func]
    fn get_trade_map(&mut self, refresh_range: bool) -> VarDictionary {
        let Some(session) = self.session.as_ref() else {
            return VarDictionary::new();
        };
        let session = session.bind();
        let Some((world, player)) = session.map_context() else {
            return VarDictionary::new();
        };
        let Some(content) = session.map_content() else {
            return VarDictionary::new();
        };
        self.trade
            .snapshot(world, player.unwrap_or_default(), content, refresh_range)
    }

    /// 启动或收取本地图的贸易标签。排版尚未完成时返回空 Variant。
    #[func]
    fn poll_trade_labels(&mut self) -> Variant {
        let Some(session) = self.session.as_ref() else {
            return Array::<VarDictionary>::new().to_variant();
        };
        let session = session.bind();
        let Some((world, _)) = session.map_context() else {
            return Array::<VarDictionary>::new().to_variant();
        };
        self.trade_labels.poll(world)
    }

    /// 将字形框贴合贸易分区；返回 XY 平移与 Z 等比缩放。
    #[func]
    fn fit_trade_label(
        &self,
        points: PackedVector2Array,
        pivot: Vector2,
        normal: Vector2,
        group: u32,
    ) -> Vector3 {
        let Some(session) = self.session.as_ref() else {
            return Vector3::new(0., 0., 1.);
        };
        let session = session.bind();
        let Some((world, _)) = session.map_context() else {
            return Vector3::new(0., 0., 1.);
        };
        self.trade_labels
            .fit(world.map(), points.as_slice(), pivot, normal, group)
    }

    #[func]
    fn get_map_texture(&self) -> Option<Gd<ImageTexture>> {
        self.map_texture.clone()
    }

    /// 从地图 RGBA 的水面高度通道采样地表网格，按行返回含四边的顶点高度。
    /// 格数由地图视图指定，边界沿用最近像素。尺寸和像素不匹配时返回空数组。
    #[func]
    fn sample_relief(
        pixels: PackedByteArray,
        size: Vector2i,
        cells: Vector2i,
        sea_level: f64,
        scale: f64,
    ) -> PackedFloat32Array {
        let mut heights = PackedFloat32Array::new();
        if cells.x <= 0
            || cells.y <= 0
            || cells.x > size.x
            || cells.y > size.y
            || size.x as usize * size.y as usize != pixels.len() / 4
            || !pixels.len().is_multiple_of(4)
        {
            return heights;
        }
        let rgba = pixels.as_slice();
        let stride = cells.x as usize + 1;
        heights.resize(stride * (cells.y as usize + 1));
        let axis = |index: usize, extent: i32, count: i32| {
            let p = index as f32 * extent as f32 / count as f32 - 0.5;
            let start = p.floor() as i32;
            let a = start.clamp(0, extent - 1) as usize;
            let b = (start + 1).clamp(0, extent - 1) as usize;
            (a, b, p - p.floor())
        };
        let columns: Vec<_> = (0..stride).map(|x| axis(x, size.x, cells.x)).collect();
        for (y, row) in heights.as_mut_slice().chunks_exact_mut(stride).enumerate() {
            let (top, bottom, fy) = axis(y, size.y, cells.y);
            for (h, &(a, b, fx)) in row.iter_mut().zip(&columns) {
                let sample = |line: usize| {
                    let offset = line * size.x as usize;
                    let left = f32::from(rgba[(offset + a) * 4 + 3]);
                    let right = f32::from(rgba[(offset + b) * 4 + 3]);
                    left + (right - left) * fx
                };
                let upper = sample(top);
                let level = upper + (sample(bottom) - upper) * fy;
                *h = ((f64::from(level) - sea_level).max(0.0) * scale) as f32;
            }
        }
        heights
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

    /// 返回地图图形定义及已上传的增强地表纹理。纹理缺失时仍提供定义。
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

/// Allocate only for previously unseen tags. Retired tags keep their slot.
pub(crate) fn extend_country_render_ids<'a>(
    ids: &mut BTreeMap<String, u32>,
    tags: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let mut added = Vec::new();
    let mut last = None;
    for tag in tags {
        if ids.contains_key(tag) {
            continue;
        }
        let id = last.get_or_insert_with(|| ids.values().copied().max().unwrap_or_default());
        *id += 1;
        ids.insert(tag.to_owned(), *id);
        added.push(tag);
    }
    added
}

#[test]
fn identity_render_ids_preserve_templates_and_append_dynamic() {
    let mut ids = assign_country_render_ids(["AAA", "BBB", "ZZZ"]);
    assert!(extend_country_render_ids(&mut ids, ["BBB", "ZZZ"]).is_empty());
    assert_eq!(
        extend_country_render_ids(&mut ids, ["AAA", "CCC", "ZZZ"]),
        ["CCC"]
    );
    assert_eq!(
        [ids["AAA"], ids["BBB"], ids["ZZZ"], ids["CCC"]],
        [1, 2, 3, 4]
    );
}
