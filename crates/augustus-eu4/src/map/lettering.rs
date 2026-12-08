// SPDX-License-Identifier: GPL-3.0-only

//! 在地图坐标中沿真实像素截面寻找文字中线。省名共用静态布局，同国的近邻领土共用国名。
use super::ProvinceMap;
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct InkPath {
    pub id: u32,
    pub spine: Vec<[f32; 2]>,
    pub height: f32,
}

fn root(table: &mut [u32], mut a: u32) -> u32 {
    while table[a as usize] != a {
        table[a as usize] = table[table[a as usize] as usize];
        a = table[a as usize];
    }
    a
}

impl ProvinceMap {
    pub fn ink_paths(&self, owners: Option<&[u32]>) -> Vec<InkPath> {
        let mut ids: Vec<u32> = (0..self.ink_bounds.len() as u32).collect();
        if let Some(owner) = owners {
            for &(a, b) in self.adjacent_pairs().iter().chain(&self.nearby) {
                if owner[a as usize] != 0 && owner[a as usize] == owner[b as usize] {
                    let x = root(&mut ids, a);
                    let y = root(&mut ids, b);
                    ids[x as usize] = y;
                }
            }
            for i in 0..ids.len() {
                ids[i] = root(&mut ids, i as u32);
            }
        }
        let (w, h) = (self.summary.width as i32, self.summary.height as i32);
        let mut groups = BTreeMap::<u32, [i32; 4]>::new();
        for &id in self.mapped_province_ids() {
            if id == 0 || owners.is_some_and(|t| t[id as usize] == 0) {
                continue;
            }
            let b = self.ink_bounds[id as usize];
            let g = groups.entry(ids[id as usize]).or_insert(b);
            let shift = (((g[0] + g[2] - b[0] - b[2]) as f32 / (2 * w) as f32).round() as i32) * w;
            g[0] = g[0].min(b[0] + shift);
            g[2] = g[2].max(b[2] + shift);
            g[1] = g[1].min(b[1]);
            g[3] = g[3].max(b[3]);
        }
        let group_at = |x: f32, y: f32| -> u32 {
            let y = y.floor() as i32;
            if y < 0 || y >= h {
                return 0;
            }
            ids[self.pixels[(y * w + (x.floor() as i32).rem_euclid(w)) as usize] as usize]
        };
        groups
            .into_iter()
            .filter_map(|(key, b)| {
                let center = [
                    (b[0] + b[2] + 1) as f32 * 0.5,
                    (b[1] + b[3] + 1) as f32 * 0.5,
                ];
                let size = [(b[2] - b[0] + 1) as f32, (b[3] - b[1] + 1) as f32];
                let mut best = 0.;
                let mut result = None;
                let id = owners.map_or(key, |t| t[key as usize]);
                for angle in [0f32, 0.44, -0.44, 0.88, -0.88, 1.32, -1.32] {
                    let (sn, cs) = angle.sin_cos();
                    let width = size[0] * cs.abs() + size[1] * sn.abs();
                    let depth = size[0] * sn.abs() + size[1] * cs.abs();
                    let step = (depth / 110.).clamp(0.5, 2.);
                    let point =
                        |x: f32, y: f32| [center[0] + cs * x - sn * y, center[1] + sn * x + cs * y];
                    let mut slices: Vec<[f32; 3]> = Vec::with_capacity(13);
                    let mut prev = 0.;
                    for i in 0..13 {
                        let ax = ((i as f32 + 0.5) / 13. - 0.5) * width * 0.96;
                        let (mut span, mut mid, mut quality) = (0., 0., 0.);
                        let mut y = -depth * 0.5;
                        let mut start = y;
                        while y <= depth * 0.5 + step {
                            let p = point(ax, y);
                            if y <= depth * 0.5 && group_at(p[0], p[1]) == key {
                                y += step;
                                continue;
                            }
                            let len = y - start;
                            let at = (y + start - step) * 0.5;
                            let score = len / (1. + (at - prev).abs() / depth.max(1.));
                            if len > 0. && score > quality {
                                span = len;
                                mid = at;
                                quality = score;
                            }
                            y += step;
                            start = y;
                        }
                        if span < 0.5 {
                            slices.clear();
                            continue;
                        }
                        slices.push([ax, mid, span]);
                        prev = mid;
                        // 一段缓弧穿过各截面，而非让字形随每个海湾或内湖急转。
                        for first in 0..slices.len().saturating_sub(2) {
                            let part = &slices[first..];
                            let last = part.len() - 1;
                            let x0 = part[0][0];
                            let y0 = part[0][1];
                            let dx = ax - x0;
                            let dy = mid - y0;
                            let mut numerator = 0.;
                            let mut denom = 0.;
                            for [x, y, _] in part {
                                let t = (x - x0) / dx;
                                let k = 4. * t * (1. - t);
                                numerator += (y - y0 - t * dy) * k;
                                denom += k * k;
                            }
                            let arch = (numerator / denom.max(1e-5)).clamp(-dx * 0.085, dx * 0.085);
                            let length = dx.hypot(dy);
                            let inclination = (sn * dx + cs * dy).abs() / length;
                            // 直线可在横截面的共同空间内平移，不必穿过两端的截面中心。
                            for bend in [0., arch] {
                                let line = |t: f32| y0 + t * dy + 4. * t * (1. - t) * bend;
                                let (mut low, mut high) = (f32::NEG_INFINITY, f32::INFINITY);
                                for [x, y, span] in part {
                                    let offset = y - line((x - x0) / dx);
                                    low = low.max(offset - span * 0.5);
                                    high = high.min(offset + span * 0.5);
                                }
                                let shift = (low + high) * 0.5;
                                let mut height = (high - low) * 0.81 * dx / length;
                                if height <= 0. {
                                    continue;
                                }
                                // 只有缓弧明显改善可排宽度与高度时才舍弃直线。
                                let merit = |h: f32| {
                                    length * h.min(length * 0.38).sqrt()
                                        / ((1. + inclination * 0.35)
                                            * if bend == 0. { 1. } else { 1.32 })
                                };
                                if merit(height) <= best {
                                    continue;
                                }
                                let at = |t: f32| point(x0 + dx * t, line(t) + shift);
                                let n = (length / 1.5).ceil().max(1.) as usize;
                                // 两端截面合适并不表示中间的海湾也放得下首字的大写笔画。
                                let fits = |h: f32| {
                                    (0..=n).all(|j| {
                                        let t = j as f32 / n as f32;
                                        let p = at(t);
                                        let slope = dy + 4. * (1. - 2. * t) * bend;
                                        let len = dx.hypot(slope);
                                        let normal = [
                                            (-sn * dx - cs * slope) / len,
                                            (cs * dx - sn * slope) / len,
                                        ];
                                        [-0.5, -0.25, 0., 0.25, 0.5].into_iter().all(|k| {
                                            group_at(
                                                p[0] + normal[0] * h * k,
                                                p[1] + normal[1] * h * k,
                                            ) == key
                                        })
                                    })
                                };
                                while merit(height) > best && height > 0.15 && !fits(height) {
                                    height *= 0.78;
                                }
                                let score = merit(height);
                                if score <= best || height <= 0.15 {
                                    continue;
                                }
                                let mut spine = if bend == 0. {
                                    vec![at(0.), at(1.)]
                                } else {
                                    (0..=last).map(|i| at(i as f32 / last as f32)).collect()
                                };
                                if spine[0][0] > spine.last().unwrap()[0] {
                                    spine.reverse();
                                }
                                best = score;
                                result = Some(InkPath { id, spine, height });
                            }
                        }
                    }
                }
                result.or_else(|| {
                    self.province_anchor(key).map(|[x, y]| InkPath {
                        id,
                        spine: vec![
                            [x as f32 + 0.15, y as f32 + 0.5],
                            [x as f32 + 0.85, y as f32 + 0.5],
                        ],
                        height: 0.65,
                    })
                })
            })
            .collect()
    }
}

/// 地图载入时一次性记录每省像素范围。
pub(super) fn bounds(pixels: &[u32], w: u32, n: usize) -> Vec<[i32; 4]> {
    let mut out = vec![[i32::MAX, i32::MAX, i32::MIN, i32::MIN]; n];
    for (y, row) in pixels.chunks_exact(w as usize).enumerate() {
        let mut x = 0;
        while x < row.len() {
            let start = x;
            let id = row[x];
            x += 1;
            while x < row.len() && row[x] == id {
                x += 1;
            }
            let b = &mut out[id as usize];
            b[0] = b[0].min(start as i32);
            b[2] = b[2].max(x as i32 - 1);
            b[1] = b[1].min(y as i32);
            b[3] = b[3].max(y as i32);
        }
    }
    out
}

/// 各省边缘每四个像素采一次样，登记相隔不超过二十四个地图像素的省对。
/// 一次计算供所有日期共用，只有当日同一所有者的省才合并为一个国名。
pub(super) fn nearby(ids: &[u32], w: usize) -> Vec<(u32, u32)> {
    use std::collections::HashSet;
    const STEP: usize = 4;
    const R: i32 = 24;
    let h = ids.len() / w;
    let cols = w.div_ceil(R as usize);
    let mut cells = vec![Vec::<(i32, i32, u32)>::new(); cols * h.div_ceil(R as usize)];
    let mut pairs = HashSet::new();
    for y in (0..h).step_by(STEP) {
        for x in (0..w).step_by(STEP) {
            let id = ids[y * w + x];
            if id == 0 {
                continue;
            }
            let xs = (x + STEP).min(w - 1);
            let ys = (y + STEP).min(h - 1);
            if [
                ids[y * w + xs],
                ids[ys * w + x],
                ids[ys * w + xs],
                ids[y.saturating_sub(STEP) * w + x],
                ids[y * w + x.saturating_sub(STEP)],
            ]
            .iter()
            .all(|&v| v == id)
            {
                continue;
            }
            let (cx, cy) = ((x / R as usize) as i32, (y / R as usize) as i32);
            for ny in (cy - 1).max(0)..=cy {
                for nx in cx - 1..=cx + 1 {
                    for &(ox, oy, other) in
                        &cells[ny as usize * cols + nx.rem_euclid(cols as i32) as usize]
                    {
                        if other == id {
                            continue;
                        }
                        let dx = (x as i32 - ox).abs();
                        let dx = dx.min(w as i32 - dx);
                        let dy = y as i32 - oy;
                        if dx * dx + dy * dy <= R * R {
                            pairs.insert((other.min(id), other.max(id)));
                        }
                    }
                }
            }
            cells[cy as usize * cols + cx as usize].push((x as i32, y as i32, id));
        }
    }
    let mut pairs: Vec<_> = pairs.into_iter().collect();
    pairs.sort_unstable();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::MapSummary;

    fn map(w: usize, h: usize, at: impl Fn(usize, usize) -> u32) -> ProvinceMap {
        let mut pixels = vec![0; w * h];
        for (i, p) in pixels.iter_mut().enumerate() {
            *p = at(i % w, i / w);
        }
        let ids = pixels
            .iter()
            .copied()
            .filter(|&id| id != 0)
            .collect::<std::collections::BTreeSet<_>>();
        let n = *ids.last().unwrap() as usize + 1;
        ProvinceMap {
            summary: MapSummary {
                width: w as u32,
                height: h as u32,
                defined_provinces: ids.len(),
                mapped_provinces: ids.len(),
                unassigned_pixels: 0,
            },
            defined_ids: ids.clone(),
            mapped_ids: ids,
            names: Default::default(),
            ink_bounds: bounds(&pixels, w as u32, n),
            nearby: nearby(&pixels, w),
            anchors: Default::default(),
            neighbors: super::super::adjacency::calculate(&pixels, w as u32),
            pixels,
        }
    }

    #[test]
    fn room_for_a_straight_name() {
        let m = map(200, 100, |x, y| {
            let mid = 36. + 16. * (std::f32::consts::PI * x as f32 / 160.).sin();
            u32::from((15..175).contains(&x) && (y as f32 - mid).abs() < 30.)
        });
        let path = m.ink_paths(None).pop().unwrap();
        let a = path.spine[0];
        let b = *path.spine.last().unwrap();
        assert!((b[0] - a[0]).hypot(b[1] - a[1]) > 135.);
        for p in path.spine {
            assert!(
                ((p[1] - a[1]) * (b[0] - a[0]) - (p[0] - a[0]) * (b[1] - a[1])).abs() < 0.1,
                "wide land bent the baseline"
            );
        }
    }

    #[test]
    fn group_close_islands_not_distant_colonies_or_other_owners() {
        let m = map(224, 64, |x, y| {
            if !(16..48).contains(&y) {
                0
            } else {
                match x {
                    16..40 => 1,
                    49..72 => 2,
                    76..90 => 3,
                    144..176 => 4,
                    _ => 0,
                }
            }
        });
        let names = m.ink_paths(Some(&[0, 77, 77, 88, 77]));
        assert_eq!(names.iter().filter(|p| p.id == 77).count(), 2);
        assert_eq!(names.iter().filter(|p| p.id == 88).count(), 1);
    }
}
