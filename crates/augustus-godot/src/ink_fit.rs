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
        country: bool,
        belongs: impl Fn(Vector2) -> bool,
    ) -> Vector3 {
        let coverage = |scale: f32, offset: Vector2| {
            let mut total = 0;
            let mut weakest = 9;

            let transform = |p: Vector2| pivot + (p - pivot) * scale + offset;
            for g in points.chunks_exact(4) {
                let origin = transform(g[0]);
                let altitude = if country { 0. } else { self.height(origin) };
                let start = transform(g[1]);
                let dx = (g[2] - g[1]) * scale;
                let dy = (g[3] - g[1]) * scale;
                let valid = [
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
                .copied()
                .filter(|&[u, v]| {
                    let p = start + dx * u + dy * v;
                    if !belongs(p) {
                        return false;
                    }
                    // 相机的最大倾角是 35°；投回坡面后笔画四角也须在当前地块。
                    country || belongs(self.project_to_front(p, altitude + 0.04))
                })
                .count();
                if !country && valid != 9 {
                    return (0., 0.);
                }
                total += valid;
                weakest = weakest.min(valid);
            }
            (
                total as f32 / (9 * (points.len() / 4).max(1)) as f32,
                weakest as f32 / 9.,
            )
        };
        let tangent = Vector2::new(normal.y, -normal.x).normalized_or_zero();
        let length = points
            .first()
            .zip(points.chunks_exact(4).last())
            .map_or(0., |(a, b)| a.distance_to(b[0]));
        let slides: &[f32] = &[0., -0.08, 0.08, -0.18, 0.18];
        if !country {
            // 在同一字号下整体移行，不逐字改方向；有一段能完整落在平地就不缩字。
            let span = normal.length().max(1.);
            for scale in [1., 0.9, 0.78, 0.66, 0.54, 0.42, 0.3, 0.2, 0.12] {
                let mut best = None;
                let mut best_cost = f32::INFINITY;
                for (across, along) in [
                    (0., 0.),
                    (0.35, 0.),
                    (-0.35, 0.),
                    (0.8, 0.),
                    (-0.8, 0.),
                    (1.35, 0.),
                    (-1.35, 0.),
                    (0., 0.10),
                    (0., -0.10),
                    (0.6, 0.08),
                    (-0.6, -0.08),
                ] {
                    let offset = normal * across + tangent * (length * along);
                    let mut worst = 0f32;
                    let mut sum = 0.;
                    for glyph in points.chunks_exact(4) {
                        let at = pivot + (glyph[0] - pivot) * scale + offset;
                        let h = self.height(at);
                        let corners =
                            [glyph[1], glyph[2], glyph[3], glyph[2] + glyph[3] - glyph[1]];
                        let mut slope = 0f32;
                        for corner in corners {
                            let d = (corner - glyph[0]) * scale;
                            slope = slope.max((self.height(at + d) - h).abs() / d.length().max(1.));
                        }
                        sum += slope;
                        worst = worst.max(slope);
                    }
                    let cost = worst
                        + sum / (points.len() / 4).max(1) as f32
                        + 0.055 * offset.length() / span;
                    if cost >= best_cost || coverage(scale, offset).0 < 1. {
                        continue;
                    }
                    best = Some(Vector3::new(offset.x, offset.y, scale));
                    best_cost = cost;
                    if cost < 0.12 {
                        break;
                    }
                }
                if let Some(pose) = best {
                    return pose;
                }
            }
            return Vector3::new(0., 0., 0.12);
        }
        let mut best = (0., Vector3::new(0., 0., 0.12));
        for scale in [1., 0.9, 0.78, 0.66, 0.54, 0.42, 0.3, 0.2, 0.12] {
            if country && scale <= best.0 {
                break;
            }
            for step in [0., 0.12, -0.12, 0.24, -0.24] {
                for &slide in slides {
                    let offset = normal * step + tangent * (length * slide);
                    let (covered, weakest) = coverage(scale, offset);
                    let pose = Vector3::new(offset.x, offset.y, scale);
                    if covered >= 1. && (!country || scale >= best.0) {
                        return pose;
                    }
                    if country && covered > 0.80 && weakest >= 2. / 9. {
                        // 允许海峡处字框的一角压在岸上。按整串实际覆盖评分，避免为一个衬线把国名缩成一团。
                        let score = scale * covered.powi(5) * (0.78 + 0.22 * weakest);
                        if score > best.0 {
                            best = (score, pose);
                        }
                    }
                }
            }
        }
        best.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn country_does_not_collapse_into_a_water_gap_at_its_midpoint() {
        let ground = Ground::default();
        let mut letters = Vec::new();
        for x in [2., 8., 14., 20., 26.] {
            letters.extend([
                Vector2::new(x, 0.),
                Vector2::new(x - 1., -1.),
                Vector2::new(x + 1., -1.),
                Vector2::new(x - 1., 1.),
            ]);
        }
        let fit = ground.fit(
            &letters,
            Vector2::new(14., 0.),
            Vector2::new(0., 2.),
            true,
            |p| (-4. ..34.).contains(&p.x) && !(13. ..15.).contains(&p.x),
        );
        assert!(fit.z >= 0.9);
    }

    #[test]
    fn province_line_moves_off_a_ridge_without_shrinking_or_bending() {
        let heights = (0..=20)
            .flat_map(|y| [if y == 10 { 7. } else { 0. }; 2])
            .collect();
        let ground = Ground {
            dimensions: Vector2::new(40., 20.),
            cells: Vector2i::new(1, 20),
            heights,
        };
        let points: Vec<_> = [10., 18., 26.]
            .into_iter()
            .flat_map(|x| {
                [
                    Vector2::new(x, 10.),
                    Vector2::new(x - 2., 8.),
                    Vector2::new(x + 2., 8.),
                    Vector2::new(x - 2., 12.),
                ]
            })
            .collect();
        let placed = ground.fit(
            &points,
            Vector2::new(18., 10.),
            Vector2::new(0., 5.),
            false,
            |p| (0. ..20.).contains(&p.y),
        );
        assert_eq!(placed.z, 1.);
        assert!(placed.y.abs() >= 3.);
    }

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
