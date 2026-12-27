// SPDX-License-Identifier: GPL-3.0-only

use std::thread::{self, JoinHandle};

use augustus_eu4::{
    map::{InkLayout, ProvinceMap},
    world::OpeningWorld,
};
use godot::prelude::*;

/// 贸易分区不随国家易主而变化，基线与省份分组在同次地图绑定期间共用。
#[derive(Default)]
pub(super) struct TradeLabels {
    job: Option<JoinHandle<InkLayout>>,
    rows: Option<Array<VarDictionary>>,
    groups: Vec<u32>,
}

impl TradeLabels {
    pub(super) fn poll(&mut self, world: &OpeningWorld) -> Variant {
        if self.rows.is_none() {
            if let Some(job) = self.job.take_if(|job| job.is_finished()) {
                let mut rows = Array::new();
                if let Ok(layout) = job.join() {
                    self.groups = layout.groups;
                    for path in layout.paths {
                        if path.text.is_empty() {
                            continue;
                        }
                        let spine: Vec<_> = path
                            .spine
                            .into_iter()
                            .map(|[x, y]| Vector2::new(x, y))
                            .collect();
                        let mut row = VarDictionary::new();
                        row.set("text", path.text.as_str());
                        row.set("group", path.group);
                        row.set("id", path.id);
                        row.set("height", path.height);
                        row.set("spine", &PackedVector2Array::from(spine.as_slice()));
                        rows.push(&row);
                    }
                }
                self.rows = Some(rows);
            } else if self.job.is_none() {
                let mut names = vec![String::new()];
                let mut members = Vec::new();
                for (key, node) in world.state().trade_graph().nodes() {
                    let Some(name) = world
                        .loaded_text(key)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let id = names.len() as u32;
                    names.push(name.to_uppercase());
                    members.extend(node.members.iter().map(|&province| (province, id)));
                }
                let geography = world.shared_geography();
                self.job = Some(thread::spawn(move || {
                    geography.map().region_lettering(&members, &names)
                }));
            }
        }
        self.rows
            .as_ref()
            .map_or_else(Variant::nil, |rows| rows.to_variant())
    }

    pub(super) fn fit(
        &self,
        map: &ProvinceMap,
        points: &[Vector2],
        pivot: Vector2,
        normal: Vector2,
        group: u32,
    ) -> Vector3 {
        if self.groups.is_empty() {
            return Vector3::new(0., 0., 1.);
        }
        let size = map.summary();
        crate::ink_fit::Ground::default().fit(points, pivot, normal, true, |p| {
            let y = p.y.floor() as i32;
            y >= 0
                && y < size.height as i32
                && map.ink_region(
                    (p.x.floor() as i32).rem_euclid(size.width as i32) as usize,
                    y as usize,
                    &self.groups,
                ) == group
        })
    }
}
