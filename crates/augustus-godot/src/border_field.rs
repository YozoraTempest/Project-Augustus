// SPDX-License-Identifier: GPL-3.0-only

//! 省界按相邻省份配对后连成折线。三岔处固定端点，海区保留直边，陆地沿轮廓圆滑过渡。

use std::collections::{BTreeMap, HashMap};

type P = [f32; 2];
type Edge = (u32, u32);
const SEA_WAR_LINK: u32 = 1 << 31;
const OUTER_SEA_WAR_LINK: u32 = 1 << 30;
const SURFACE_RADIUS: f32 = 2.2;
const SEA_WAR_RADIUS: f32 = 9.;
const JUNCTION_ANGLE: f32 = 4.;
struct Pair {
    edges: Vec<Edge>,
    samples: [usize; 2],
}

pub(crate) struct Field {
    pub grid: Vec<u8>,
    pub links: Vec<u8>,
    pub segments: Vec<u8>,
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn lerp(a: P, b: P, t: f32) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
fn nearest(p: P, a: P, b: P) -> P {
    let v = sub(b, a);
    lerp(
        a,
        b,
        (dot(sub(p, a), v) / dot(v, v).max(1e-12)).clamp(0., 1.),
    )
}

/// 保留偏离原折线不超过 tolerance 的最少转折；环的首尾仍是同一点。
fn simplify(p: &[P], tolerance: f32) -> Vec<P> {
    let mut keep = vec![false; p.len()];
    let last = p.len() - 1;
    keep[0] = true;
    keep[last] = true;
    let mut pending = vec![(0, last)];
    while let Some((a, b)) = pending.pop() {
        let mut far = tolerance * tolerance;
        let mut split = a;
        for i in a + 1..b {
            let d = sub(p[i], nearest(p[i], p[a], p[b]));
            let d = dot(d, d);
            if d > far {
                far = d;
                split = i;
            }
        }
        if split != a {
            keep[split] = true;
            pending.push((a, split));
            pending.push((split, b));
        }
    }
    p.iter()
        .zip(keep)
        .filter_map(|(&q, k)| k.then_some(q))
        .collect()
}

fn rounded(path: &[P], sea: bool) -> Vec<P> {
    let simple = simplify(path, if sea { 1.4 } else { 0.72 });
    if simple.len() < 3 {
        return if simple[0] == simple[1] {
            path.to_vec()
        } else {
            simple
        };
    }
    let mut out = vec![simple[0]];
    for s in simple.windows(3) {
        let [a, b, c] = [s[0], s[1], s[2]];
        let ab = sub(a, b);
        let cb = sub(c, b);
        let cap = if sea { 3.2 } else { 1.55 };
        let u = lerp(b, a, (cap / dot(ab, ab).sqrt()).min(0.40));
        let v = lerp(b, c, (cap / dot(cb, cb).sqrt()).min(0.40));
        out.push(u);
        for k in 1..=4 {
            let t = k as f32 / 4.;
            out.push(lerp(lerp(u, b, t), lerp(b, v, t), t));
        }
    }
    out.push(*simple.last().unwrap());
    out
}

/// 参数是同行优先的省份编号、政治图RGBA字节和宽高；输出每个 4×4 图块的线段索引及带两侧取样点的真实线段。
pub(crate) fn bake(
    ids: &[u32],
    political: &[u8],
    w: usize,
    h: usize,
    areas: &BTreeMap<u32, u32>,
) -> Result<Field, String> {
    let mut groups: HashMap<(u32, u32), Pair> = HashMap::new();
    let stride = (w + 1) as u32;
    let mut add = |i: usize, j: usize, a: u32, b: u32| {
        if ids[i] == ids[j] {
            return;
        }
        let ordered = ids[i] < ids[j];
        let (i, j) = if ordered { (i, j) } else { (j, i) };
        groups
            .entry((ids[i], ids[j]))
            .or_insert_with(|| Pair {
                edges: Vec::new(),
                samples: [i, j],
            })
            .edges
            .push(if ordered == (b == a + 1) {
                (a, b)
            } else {
                (b, a)
            });
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let v = (y * (w + 1) + x) as u32;
            add(i, if x == 0 { i + w - 1 } else { i - 1 }, v, v + stride);
            if y != 0 {
                add(i, i - w, v, v + 1);
            }
        }
    }
    let (gw, gh) = (w.div_ceil(4), h.div_ceil(4));
    let mut tiles = vec![Vec::<u32>::new(); gw * gh];
    let mut segments = Vec::new();
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_unstable_by_key(|(k, _)| *k);
    for ((id_a, id_b), pair) in groups {
        let [mut left, mut right] = pair.samples.map(|i| {
            [
                ((i % w) as f32 + 0.5) / w as f32,
                ((i / w) as f32 + 0.5) / h as f32,
            ]
        });
        let sea = pair.samples.iter().all(|i| political[*i * 4 + 3] == 0);
        // 取样点在像素中心，U 总是正数；符号位标记陆地的区域界线。
        if !sea
            && areas
                .get(&id_a)
                .zip(areas.get(&id_b))
                .is_some_and(|(a, b)| a != b)
        {
            left[0] = -left[0];
        }
        // 把不随日期变化的水域/荒地标记藏在 UV 的空域，免去每段两次调色板取样。
        for (side, &sample) in [&mut left, &mut right].into_iter().zip(&pair.samples) {
            match political[sample * 4 + 3] {
                0 => side[1] = -side[1],
                254 => side[0] += side[0].signum(),
                _ => {}
            }
        }
        let mut links: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, &(a, b)) in pair.edges.iter().enumerate() {
            links.entry(a).or_default().push(i);
            links.entry(b).or_default().push(i);
        }
        let mut used = vec![false; pair.edges.len()];
        for closed in [false, true] {
            for (i, &(a, b)) in pair.edges.iter().enumerate() {
                if used[i] {
                    continue;
                }
                let mut v = if links[&a].len() != 2 {
                    a
                } else if links[&b].len() != 2 {
                    b
                } else if closed {
                    a
                } else {
                    continue;
                };
                let reverse_path = v != a;
                let mut edge = i;
                let point = |v: u32| [(v % stride) as f32, (v / stride) as f32];
                let mut path = vec![point(v)];
                loop {
                    used[edge] = true;
                    let (l, r) = pair.edges[edge];
                    v = if v == l { r } else { l };
                    path.push(point(v));
                    let adjacent = &links[&v];
                    if adjacent.len() != 2 {
                        break;
                    }
                    edge = if adjacent[0] == edge {
                        adjacent[1]
                    } else {
                        adjacent[0]
                    };
                    if used[edge] {
                        break;
                    }
                }
                if reverse_path {
                    path.reverse();
                }
                let path = rounded(&path, sea);
                let last = path.len() - 1;
                let closed = path[0] == path[last];
                let tangent_angle = |j: usize| {
                    if !closed && (j == 0 || j == last) {
                        return JUNCTION_ANGLE;
                    }
                    let a = sub(path[j], path[if j == 0 { last - 1 } else { j - 1 }]);
                    let b = sub(path[if j == last { 1 } else { j + 1 }], path[j]);
                    let la = dot(a, a).sqrt().max(1e-5);
                    let lb = dot(b, b).sqrt().max(1e-5);
                    let direction = [a[0] / la + b[0] / lb, a[1] / la + b[1] / lb];
                    if dot(direction, direction) < 1e-8 {
                        JUNCTION_ANGLE
                    } else {
                        direction[1].atan2(direction[0])
                    }
                };
                let mut distance = 0.;
                for (j, segment) in path.windows(2).enumerate() {
                    let (a, b) = (segment[0], segment[1]);
                    let dir = sub(b, a);
                    let len = dot(dir, dir).sqrt();
                    if len < 0.001 {
                        continue;
                    }
                    let index = (segments.len() / 48) as u32;
                    let margin = if sea { SEA_WAR_RADIUS } else { SURFACE_RADIUS };
                    // 第三纹素存两端切线角及从折线起点到线段起点的距离。
                    for float in [
                        a,
                        b,
                        left,
                        right,
                        [tangent_angle(j), tangent_angle(j + 1)],
                        [distance, 0.],
                    ]
                    .into_iter()
                    .flatten()
                    {
                        segments.extend_from_slice(&float.to_le_bytes());
                    }
                    distance += len;
                    let steps = (len / 8.).ceil() as i32;
                    for k in 0..steps {
                        let c = lerp(a, b, k as f32 / steps as f32);
                        let d = lerp(a, b, (k + 1) as f32 / steps as f32);
                        let first = |axis: usize, padding: f32| {
                            ((c[axis].min(d[axis]) - padding) / 4.).floor() as i32
                        };
                        let last = |axis: usize, padding: f32| {
                            ((c[axis].max(d[axis]) + padding) / 4.).floor() as i32
                        };
                        let near_x = first(0, SURFACE_RADIUS)..=last(0, SURFACE_RADIUS);
                        let near_y = first(1, SURFACE_RADIUS)..=last(1, SURFACE_RADIUS);
                        for y in first(1, margin).max(0)..=last(1, margin).min(gh as i32 - 1) {
                            for x in first(0, margin)..=last(0, margin) {
                                let tile =
                                    &mut tiles[y as usize * gw + x.rem_euclid(gw as i32) as usize];
                                let mut link = index;
                                if sea {
                                    link |= SEA_WAR_LINK;
                                    if !(near_y.contains(&y) && near_x.contains(&x)) {
                                        link |= OUTER_SEA_WAR_LINK;
                                    }
                                }
                                if let Some(previous) =
                                    tile.last_mut().filter(|v| **v & 0x3fff_ffff == index)
                                {
                                    *previous &= link;
                                } else {
                                    tile.push(link);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut grid = Vec::with_capacity(gw * gh * 4);
    let mut links = Vec::new();
    for tile in tiles {
        let first = links.len() / 4;
        if first > 0xff_ffff || tile.len() > 255 {
            return Err("省界分块索引过大".into());
        }
        grid.extend_from_slice(&[
            (first & 255) as u8,
            ((first >> 8) & 255) as u8,
            (first >> 16) as u8,
            tile.len() as u8,
        ]);
        for line in tile {
            links.extend_from_slice(&line.to_le_bytes());
        }
    }
    for (bytes, stride) in [(&mut links, 1024 * 4), (&mut segments, 1024 * 16)] {
        bytes.resize(bytes.len().max(1).div_ceil(stride) * stride, 0);
    }
    Ok(Field {
        grid,
        links,
        segments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adjoining_tiles_keep_the_same_border_and_oriented_provinces() {
        let w = 12;
        let ids: Vec<_> = (0..w * 8).map(|i| if i % w < 6 { 2 } else { 1 }).collect();
        let field = bake(
            &ids,
            &vec![255; ids.len() * 4],
            w,
            8,
            &BTreeMap::from([(1, 1), (2, 2)]),
        )
        .unwrap();
        for y in [1.5, 3.99, 4.01, 6.5] {
            let tile = ((y as usize / 4) * 3 + 1) * 4;
            let head = &field.grid[tile..tile + 4];
            let first = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
            let ok = (first..first + head[3] as usize).any(|k| {
                let line =
                    u32::from_le_bytes(field.links[4 * k..4 * k + 4].try_into().unwrap()) as usize;
                let record = &field.segments[line * 48..line * 48 + 48];
                let f = |i: usize| f32::from_le_bytes(record[i * 4..i * 4 + 4].try_into().unwrap());
                let a = [f(0), f(1)];
                let b = [f(2), f(3)];
                let left = f(4);
                left < 0. && ids[(-left * w as f32) as usize] == 1 && b[1] < a[1] && {
                    let diff = sub(nearest([6., y], a, b), [6., y]);
                    dot(diff, diff) < 1e-10
                }
            });
            assert!(ok, "missing segment at y={y}");
        }
    }

    #[test]
    fn sea_staircase_keeps_a_straight_run_and_cuts_only_the_corner() {
        let path: Vec<P> = (0..20)
            .map(|i| [i as f32, (i / 2) as f32])
            .chain([[27., 9.], [30., 9.]])
            .collect();
        let line = rounded(&path, true);
        assert_eq!(line[0], path[0]);
        assert_eq!(line.last(), path.last());
        assert!(line[1][0] > 13.);
        assert!(line.len() < path.len());
    }

    #[test]
    fn rounded_border_keeps_texture_distance_across_segments() {
        let (w, h) = (16usize, 16usize);
        let ids: Vec<_> = (0..w * h)
            .map(|i| u32::from(i % w > 4 + (i / w).abs_diff(8)))
            .collect();
        let field = bake(&ids, &vec![255; ids.len() * 4], w, h, &Default::default()).unwrap();
        let decode = |record: &[u8]| {
            let f = |i: usize| f32::from_le_bytes(record[i * 4..i * 4 + 4].try_into().unwrap());
            ([f(0), f(1)], [f(2), f(3)], f(10))
        };
        assert!(
            field
                .segments
                .chunks_exact(48)
                .collect::<Vec<_>>()
                .windows(2)
                .any(|rows| {
                    let (a, b, start) = decode(rows[0]);
                    let (next_a, _, next_start) = decode(rows[1]);
                    let span = sub(b, a);
                    start > 0.
                        && b == next_a
                        && (next_start - start - dot(span, span).sqrt()).abs() < 1e-4
                })
        );
    }

    #[test]
    fn only_sea_war_links_extend_past_the_surface_radius() {
        let (w, h) = (48, 16);
        let ids: Vec<_> = (0..w * h).map(|i| if i % w < 16 { 2 } else { 1 }).collect();
        let links_at = |field: &Field, x: usize| {
            let tile = x / 4 * 4;
            let head = &field.grid[tile..tile + 4];
            let first = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
            field
                .links
                .chunks_exact(4)
                .skip(first)
                .take(head[3] as usize)
                .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
                .collect::<Vec<_>>()
        };
        let sea = bake(&ids, &vec![0; ids.len() * 4], w, h, &Default::default()).unwrap();
        let land = bake(&ids, &vec![255; ids.len() * 4], w, h, &Default::default()).unwrap();
        assert!(links_at(&land, 22).is_empty());
        assert!(
            links_at(&sea, 22)
                .iter()
                .any(|&v| v & OUTER_SEA_WAR_LINK != 0)
        );
        assert!(
            links_at(&sea, 16)
                .iter()
                .any(|&v| v & SEA_WAR_LINK != 0 && v & OUTER_SEA_WAR_LINK == 0)
        );
    }
}
