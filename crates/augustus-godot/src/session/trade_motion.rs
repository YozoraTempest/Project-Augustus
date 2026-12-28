// SPDX-License-Identifier: GPL-3.0-only

use super::AugustusSession;
use crate::ink_fit::Ground;
use godot::{classes::MultiMesh, prelude::*};

const STRIDE: usize = 16;

#[allow(clippy::too_many_arguments)]
pub(super) fn update(
    session: &AugustusSession,
    motion: VarDictionary,
    phase: f64,
    visible: PackedByteArray,
    branch_ids: PackedInt32Array,
    flags: PackedInt32Array,
    terrain: PackedByteArray,
    terrain_size: Vector2i,
    fog: PackedFloat32Array,
    mut batches: [Option<Gd<MultiMesh>>; 2],
    poses: PackedVector3Array,
    capacity: i32,
) {
    let (Some(starts), Some(segments), Some(branches)) = (
        motion
            .get("starts")
            .and_then(|v| v.try_to::<PackedFloat64Array>().ok()),
        motion
            .get("segments")
            .and_then(|v| v.try_to::<PackedFloat64Array>().ok()),
        motion
            .get("branches")
            .and_then(|v| v.try_to::<PackedFloat64Array>().ok()),
    ) else {
        return;
    };
    let Some(number) = (|| {
        Some((
            motion.get("width")?.try_to::<f64>().ok()?,
            motion.get("sea_level")?.try_to::<f64>().ok()?,
            motion.get("height_scale")?.try_to::<f64>().ok()?,
        ))
    })() else {
        return;
    };
    let (width, sea_level, height_scale) = number;
    let [cart_size, cart_pivot, ship_size, ship_pivot] = poses.as_slice() else {
        return;
    };
    if capacity < 0 || width <= 0.0 || !width.is_finite() {
        return;
    }
    let starts = starts.as_slice();
    let segments = segments.as_slice();
    let branches = branches.as_slice();
    let visible = visible.as_slice();
    let flags = flags.as_slice();
    let terrain = terrain.as_slice();
    let ground = &session.ink_ground;
    let heights = if fog.is_empty() {
        &ground.heights[..]
    } else {
        fog.as_slice()
    };
    let valid_ground = ground.cells.x > 0
        && ground.cells.y > 0
        && heights.len() == (ground.cells.x as usize + 1) * (ground.cells.y as usize + 1);
    let mut counts = [0; 2];
    let mut buffers = [PackedFloat32Array::new(), PackedFloat32Array::new()];
    for (batch, buffer) in batches.iter_mut().zip(&mut buffers) {
        if let Some(batch) = batch {
            if batch.get_instance_count() < capacity {
                batch.set_instance_count(capacity);
            }
            buffer.resize(batch.get_instance_count() as usize * STRIDE);
        }
    }
    let [cart, ship] = &mut buffers;
    let output = [cart.as_mut_slice(), ship.as_mut_slice()];
    let sea_byte = sea_level.ceil() as u8;
    for &id in branch_ids.as_slice() {
        let id = id as usize;
        let offset = id.saturating_mul(4);
        let Some([first, end, count, spacing]) = branches.get(offset..offset.saturating_add(4))
        else {
            continue;
        };
        let first = *first as usize;
        let Some(branch_starts) = starts.get(first..*end as usize) else {
            continue;
        };
        let offset = positive_modulo(phase, *spacing);
        let flag = flags.get(id).copied().unwrap_or_default() as f32;
        for i in 0..*count as usize {
            let phase = offset + i as f64 * spacing;
            let Some(relative) = branch_starts
                .partition_point(|&start| start <= phase)
                .checked_sub(1)
            else {
                continue;
            };
            let id = first + relative;
            if visible.get(id) != Some(&1) {
                continue;
            }
            let base = id * 10;
            let Some([end, speed, x, z, dx, dz, xx, xz, zx, zz]) = segments.get(base..base + 10)
            else {
                continue;
            };
            if phase >= *end {
                continue;
            }
            let distance = ((phase - branch_starts[relative]) * speed) as f32;
            let mut point = Vector2::new(*x as f32, *z as f32)
                + Vector2::new(*dx as f32, *dz as f32) * distance;
            point.x = positive_modulo(f64::from(point.x), width) as f32;
            let pixel = Vector2i::new(point.x.floor() as i32, point.y.floor() as i32);
            let province = session.province_at(pixel);
            if province <= 0 {
                continue;
            }
            let water = if pixel.x >= 0
                && pixel.x < terrain_size.x
                && pixel.y >= 0
                && pixel.y < terrain_size.y
            {
                let offset = (pixel.y as usize * terrain_size.x as usize + pixel.x as usize) * 4;
                terrain.get(offset..offset + 4).and_then(|rgba| {
                    let (ground, level) = (rgba[0], rgba[3]);
                    (rgba[1] != 0 && (ground < level || (ground == level && level == sea_byte)))
                        .then(|| (f64::from(level) - sea_level).max(0.0) * height_scale)
                })
            } else {
                None
            };
            let model = usize::from(water.is_some());
            let index = counts[model] * STRIDE;
            let Some(row) = output[model].get_mut(index..index + STRIDE) else {
                continue;
            };
            let yaw = Basis::from_cols(
                Vector3::new(*xx as f32, 0.0, *xz as f32),
                Vector3::UP,
                Vector3::new(*zx as f32, 0.0, *zz as f32),
            );
            let pose = if let Some(level) = water {
                let basis = yaw.scaled(Vector3::splat(ship_size.x));
                // 岸边三角面可能高于所在像素的水位。
                let surface = if valid_ground {
                    level.max(ship_altitude(ground, heights, point))
                } else {
                    level
                };
                Transform3D::new(
                    basis,
                    Vector3::new(point.x, surface as f32, point.y) - basis * *ship_pivot,
                )
            } else if valid_ground && cart_size.y > 0.0 && cart_size.z > 0.0 {
                cart_pose(ground, heights, point, yaw, *cart_size, *cart_pivot)
            } else {
                Transform3D::IDENTITY
            };
            write_instance(row, pose, province, if model == 1 { flag } else { 0.0 });
            counts[model] += 1;
        }
    }
    for ((batch, buffer), count) in batches.iter_mut().zip(&buffers).zip(counts) {
        if let Some(batch) = batch {
            if count != 0 {
                batch.set_buffer(buffer);
            }
            batch.set_visible_instance_count(count as i32);
        }
    }
}

fn positive_modulo(value: f64, modulus: f64) -> f64 {
    let rest = value % modulus;
    if rest < 0.0 {
        rest + modulus
    } else {
        rest + 0.0
    }
}

fn ship_altitude(ground: &Ground, heights: &[f32], point: Vector2) -> f64 {
    // 船面采样沿用 relief_field.altitude 的夹取和双精度插值；车轮采样会跨地图接缝。
    let cells = ground.cells;
    let gx = (point.x * cells.x as f32 / ground.dimensions.x).clamp(0.0, cells.x as f32);
    let gy = (point.y * cells.y as f32 / ground.dimensions.y).clamp(0.0, cells.y as f32);
    let x = (gx as usize).min(cells.x as usize - 1);
    let y = (gy as usize).min(cells.y as usize - 1);
    let stride = cells.x as usize + 1;
    let i = y * stride + x;
    let (fx, fy) = (f64::from(gx - x as f32), f64::from(gy - y as f32));
    let [a, b, c, d] = [
        heights[i],
        heights[i + 1],
        heights[i + stride],
        heights[i + stride + 1],
    ]
    .map(f64::from);
    if fx + fy <= 1.0 {
        a + (b - a) * fx + (c - a) * fy
    } else {
        d + (c - d) * (1.0 - fx) + (b - d) * (1.0 - fy)
    }
}

fn cart_pose(
    ground: &Ground,
    heights: &[f32],
    point: Vector2,
    yaw: Basis,
    size: Vector3,
    pivot: Vector3,
) -> Transform3D {
    let (scale, half_width, half_length) = (size.x, size.y, size.z);
    let height = |offset: Vector3| ground.sample(heights, point + Vector2::new(offset.x, offset.z));
    let (x, z) = (yaw.col_a(), yaw.col_c());
    let (right, forward) = (x * half_width, z * half_length);
    let (a, b) = (height(right + forward), height(right - forward));
    let (c, d) = (height(-right + forward), height(-right - forward));
    let slope_x = (a + b - c - d) / (4.0 * half_width);
    let slope_z = (a - b + c - d) / (4.0 * half_length);
    let up = (Vector3::UP - x * slope_x - z * slope_z).normalized();
    let along = (z + Vector3::UP * slope_z).normalized();
    let across = up.cross(along);
    let basis = Basis::from_cols(across * scale, up * scale, along * scale);
    let mut y = height(Vector3::ZERO).max((a + b + c + d) * 0.25);
    for dx in [-half_width, half_width] {
        for dz in [-half_length, half_length] {
            let corner = across * dx + along * dz;
            y = y.max(height(corner) - corner.y);
        }
    }
    Transform3D::new(basis, Vector3::new(point.x, y, point.y) - basis * pivot)
}

fn write_instance(row: &mut [f32], pose: Transform3D, province: i64, flag: f32) {
    // MultiMesh 的三行变换各带一个平移分量，末尾四项交给 INSTANCE_CUSTOM。
    let [x, y, z] = pose.basis.rows;
    let p = pose.origin;
    row.copy_from_slice(&[
        x.x,
        x.y,
        x.z,
        p.x,
        y.x,
        y.y,
        y.z,
        p.y,
        z.x,
        z.y,
        z.z,
        p.z,
        (province % 256) as f32,
        (province >> 8) as f32,
        flag,
        0.0,
    ]);
}

#[cfg(test)]
#[path = "../../tests/unit/trade_motion.rs"]
mod tests;
