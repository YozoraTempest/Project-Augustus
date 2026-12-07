// SPDX-License-Identifier: GPL-3.0-only

//! 对排版后的真实字形包围盒做一次地面投影检查；相机移动不重算排版。
use godot::prelude::*;

/// 与显示网格和拾取共用同一组三角面顶点高度。
#[derive(Default)]
pub struct Ground {
    pub heights: Vec<f32>,
    pub cells: Vector2i,
    pub dimensions: Vector2,
}

impl Ground {
    fn height(&self, p: Vector2) -> f32 {
        let n = self.cells;
        let gx = p.x.rem_euclid(self.dimensions.x) * n.x as f32 / self.dimensions.x;
        let gy = (p.y * n.y as f32 / self.dimensions.y).clamp(0., n.y as f32);
        let x = (gx as usize).min(n.x as usize - 1);
        let y = (gy as usize).min(n.y as usize - 1);
        let stride = n.x as usize + 1;
        let i = y * stride + x;
        let (fx, fy) = (gx - x as f32, gy - y as f32);
        let a = self.heights[i];
        let b = self.heights[i + 1];
        let c = self.heights[i + stride];
        let d = self.heights[i + stride + 1];
        if fx + fy <= 1. {
            a + (b - a) * fx + (c - a) * fy
        } else {
            d + (c - d) * (1. - fx) + (b - d) * (1. - fy)
        }
    }

    /// 将字形上的地图点沿最大倾角的视线投回可见地面，取最靠近相机的三角面交点。
    fn project_to_front(&self, p: Vector2, glyph_height: f32) -> Vector2 {
        const INCLINE: f32 = 0.70021; // tan(35°)
        // 高度来自 8 位高度图，地面最高 (255 - 93.7) * 0.30。
        let base = p.y - glyph_height * INCLINE;
        let front = base + 49.0 * INCLINE;
        let cell = self.dimensions / Vector2::new(self.cells.x as f32, self.cells.y as f32);
        let gx = p.x.rem_euclid(self.dimensions.x) / cell.x;
        let x = (gx as usize).min(self.cells.x as usize - 1);
        let fx = gx - x as f32;
        let stride = self.cells.x as usize + 1;
        let mut previous_y = front;
        let mut previous_gap = front - base - INCLINE * self.height(Vector2::new(p.x, front));
        for row in ((base / cell.y).floor() as i32..=(front / cell.y).floor() as i32).rev() {
            let top = row.clamp(0, self.cells.y) as usize * stride + x;
            let bottom = (row + 1).clamp(0, self.cells.y) as usize * stride + x;
            let (left, right) = (self.heights[top], self.heights[top + 1]);
            let lower_left = self.heights[bottom];
            for (y, h) in [
                (
                    (row as f32 + 1.0 - fx) * cell.y,
                    lower_left + fx * (right - lower_left),
                ),
                (row as f32 * cell.y, left + fx * (right - left)),
            ] {
                if y >= previous_y {
                    continue;
                }
                let gap = y - base - h * INCLINE;
                if gap <= 0.0 {
                    let t = previous_gap / (previous_gap - gap);
                    return Vector2::new(p.x, previous_y + t * (y - previous_y));
                }
                previous_y = y;
                previous_gap = gap;
            }
        }
        Vector2::new(p.x, base)
    }

    /// 输入每字的中心和三个矩形顶点，输出整串文字的平移与等比缩放。
    pub fn fit(
        &self,
        points: &[Vector2],
        pivot: Vector2,
        normal: Vector2,
        belongs: impl Fn(Vector2) -> bool,
    ) -> Vector3 {
        let fits = |scale: f32, offset: Vector2| {
            let transform = |p: Vector2| pivot + (p - pivot) * scale + offset;
            points.chunks_exact(4).all(|g| {
                let origin = transform(g[0]);
                let altitude = self.height(origin);
                let start = transform(g[1]);
                let dx = (g[2] - g[1]) * scale;
                let dy = (g[3] - g[1]) * scale;
                [
                    [0., 0.],
                    [1., 0.],
                    [0., 1.],
                    [1., 1.],
                    [0.5, 0.],
                    [0.5, 1.],
                    [0., 0.5],
                    [1., 0.5],
                    [0.5, 0.5],
                ]
                .iter()
                .all(|&[u, v]| {
                    let p = start + dx * u + dy * v;
                    if !belongs(p) {
                        return false;
                    }
                    // 相机的最大倾角是 35°；投回坡面后笔画四角也须在当前地块。
                    belongs(self.project_to_front(p, altitude + 0.04))
                })
            })
        };
        for scale in [1., 0.9, 0.78, 0.66, 0.54, 0.42, 0.3, 0.2, 0.12] {
            for step in [0., 0.12, -0.12, 0.24, -0.24] {
                let offset = normal * step;
                if fits(scale, offset) {
                    return Vector3::new(offset.x, offset.y, scale);
                }
            }
        }
        Vector3::new(0., 0., 0.12)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_ridge_occludes_a_flat_valley() {
        let ground = Ground {
            dimensions: Vector2::new(6., 12.),
            cells: Vector2i::new(1, 2),
            heights: vec![0., 0., 12., 12., 0., 0.],
        };
        let p = Vector2::new(3., 0.);
        let hit = ground.project_to_front(p, 0.);
        assert!(hit.y > 6. && hit.y < 12.);
        assert!((hit.y - 0.70021 * ground.height(hit)).abs() < 0.001);
    }
}
