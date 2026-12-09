// SPDX-License-Identifier: GPL-3.0-only

//! 地图资源桥接。地图状态由 AugustusSession 持有，渲染器只缓存 Godot 资源句柄。

use std::collections::{BTreeMap, BTreeSet};

use godot::{classes::ImageTexture, prelude::*};

use crate::session::AugustusSession;

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct AugustusMapRenderer {
    session: Option<Gd<AugustusSession>>,
    map_texture: Option<Gd<ImageTexture>>,
    political_texture: Option<Gd<ImageTexture>>,
    owner_texture: Option<Gd<ImageTexture>>,
    terrain_color: Option<Gd<ImageTexture>>,
    terrain_atlas: Option<Gd<ImageTexture>>,
    terrain_index: Option<Gd<ImageTexture>>,
    water_color: Option<Gd<ImageTexture>>,
    water_detail: Option<Gd<ImageTexture>>,
    country_border: Option<Gd<ImageTexture>>,
    province_border: Option<Gd<ImageTexture>>,
}

#[godot_api]
impl AugustusMapRenderer {
    #[func]
    fn bind_session(&mut self, session: Gd<AugustusSession>) {
        let textures = session.bind().texture_snapshot();
        self.session = Some(session);
        self.map_texture = textures[0].clone();
        self.political_texture = textures[1].clone();
        self.owner_texture = textures[2].clone();
        self.terrain_color = textures[3].clone();
        self.terrain_atlas = textures[4].clone();
        self.terrain_index = textures[5].clone();
        self.water_color = textures[6].clone();
        self.water_detail = textures[7].clone();
        self.country_border = textures[8].clone();
        self.province_border = self
            .session
            .as_ref()
            .and_then(|session| session.bind().province_border_texture());
    }

    #[func]
    fn refresh_dirty_provinces(&mut self, _ids: PackedInt64Array) {
        // M0 保持完整纹理刷新管线。M3 再接入局部脏矩形上传。
    }

    #[func]
    fn get_map_texture(&self) -> Option<Gd<ImageTexture>> {
        self.map_texture.clone()
    }

    #[func]
    fn get_political_texture(&self) -> Option<Gd<ImageTexture>> {
        self.political_texture.clone()
    }

    #[func]
    fn get_owner_texture(&self) -> Option<Gd<ImageTexture>> {
        self.owner_texture.clone()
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
}

/// Pure-Rust diff for the small set of army marker data needed by the map.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ArmyMarkerDiff {
    pub changed: Vec<u32>,
    pub removed: Vec<u32>,
}

pub(crate) fn diff_army_markers(
    previous: &mut BTreeMap<u32, u64>,
    current: &[(u32, u64)],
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
