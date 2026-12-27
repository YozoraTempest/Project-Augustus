// SPDX-License-Identifier: GPL-3.0-only

//! 按网格和材质合并城市实例。主地图和环绕地图共享一份绘制缓冲。

use std::collections::HashMap;

use godot::{classes::MultiMesh, obj::InstanceId, prelude::*};

use crate::session::{AugustusSession, settlements::TileCache};

// 三行变换加四个着色器参数，与 settlements.gd 的 _pack_run 一致。
const STRIDE: usize = 16;

/// 地图块仍由场景缓存，这里只保留已激活的连续实例段，按加入次序绘制。
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
struct AugustusSettlementBatches {
    batches: HashMap<InstanceId, Batch>,
    sites: TileCache,
}

struct Batch {
    mesh: Gd<MultiMesh>,
    runs: Vec<Run>,
    dirty: bool,
}

struct Run {
    tile: Vector3i,
    instances: PackedFloat32Array,
    bounds: Aabb,
    footprint: Rect2,
    visible: bool,
}

#[godot_api]
impl AugustusSettlementBatches {
    /// 返回指定块的只读模型列表。下一批就绪前，视图保留的旧列表仍然有效。
    #[func]
    fn tile_rows(
        &mut self,
        session: Gd<AugustusSession>,
        key: Vector3i,
        playing: bool,
    ) -> Array<VarDictionary> {
        self.sites.rows(&session.bind(), key, playing)
    }

    /// 场景切换地图块时登记或撤回实例段。只读数组与地图块共享，移动相机无需再解包。
    #[func]
    fn set_parts(&mut self, tile: Vector3i, parts: VarDictionary, shown: bool) {
        for (mesh, runs) in parts.iter_shared() {
            let mesh = mesh.to::<Gd<MultiMesh>>();
            let batch = self
                .batches
                .entry(mesh.instance_id())
                .or_insert_with(|| Batch {
                    mesh,
                    runs: Vec::new(),
                    dirty: false,
                });
            if !shown {
                batch.runs.retain(|run| {
                    let remove = run.tile == tile;
                    batch.dirty |= remove && run.visible;
                    !remove
                });
                continue;
            }
            for row in runs.to::<VarArray>().iter_shared() {
                let row = row.to::<VarArray>();
                batch.runs.push(Run {
                    tile,
                    instances: row.at(0).to(),
                    bounds: row.at(1).to(),
                    footprint: row.at(2).to(),
                    visible: false,
                });
            }
        }
    }

    /// 主视口或环绕视口跨格后，只提交可见内容改变的网格。恰好贴边时沿用 Rect2 的排除规则。
    #[func]
    fn flush(&mut self, window: Rect2, twin: Rect2) {
        for batch in self.batches.values_mut() {
            for run in &mut batch.runs {
                let visible = window.intersects_exclude_borders(run.footprint)
                    || twin.intersects_exclude_borders(run.footprint);
                batch.dirty |= visible != run.visible;
                run.visible = visible;
            }
            if batch.dirty {
                batch.upload();
                batch.dirty = false;
            }
        }
    }
}

impl Batch {
    /// 计数后一次分配缓冲，避免逐段追加时反复复制。空批次保留显存供下次使用。
    fn upload(&mut self) {
        let visible = self.runs.iter().filter(|r| r.visible);
        let floats = visible.clone().map(|r| r.instances.len()).sum::<usize>();
        if floats == 0 {
            self.mesh.set_visible_instance_count(0);
            return;
        }
        let count = floats / STRIDE;
        let mut capacity = self.mesh.get_instance_count() as usize;
        if count > capacity {
            capacity = count.next_power_of_two();
            self.mesh.set_instance_count(capacity as i32);
        }
        let mut buffer = PackedFloat32Array::new();
        buffer.resize(capacity * STRIDE);
        let data = buffer.as_mut_slice();
        let mut offset = 0;
        let mut bounds = Aabb::default();
        for run in visible {
            bounds = if offset == 0 {
                run.bounds
            } else {
                bounds.merge(run.bounds)
            };
            let end = offset + run.instances.len();
            data[offset..end].copy_from_slice(run.instances.as_slice());
            offset = end;
        }
        self.mesh.set_custom_aabb(bounds);
        self.mesh.set_buffer(&buffer);
        self.mesh.set_visible_instance_count(count as i32);
    }
}
