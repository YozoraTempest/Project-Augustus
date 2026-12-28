// SPDX-License-Identifier: GPL-3.0-only

//! 省界按相邻省份配对后连成折线。三岔处固定端点，海区保留直边，陆地沿轮廓圆滑过渡。

use std::collections::{BTreeMap, HashMap};

type P = [f32; 2];
type Edge = (u32, u32);
const SEA_WAR_LINK: u32 = 1 << 31;
const OUTER_SEA_WAR_LINK: u32 = 1 << 30;
// 每条索引的低 23 位是起始段，中间 7 位是后续段数，最高两位仍表示海雾范围。
const SEGMENT_BITS: u32 = 23;
const RUN_LIMIT: u32 = 1 << (30 - SEGMENT_BITS);
pub(crate) const CELL_SIZE: u32 = 2;
const SURFACE_RADIUS: f32 = 2.2;
const SEA_WAR_RADIUS: f32 = 9.;
const JUNCTION_ANGLE: f32 = 4.;
const SIDE_ID_LIMIT: u32 = 1 << 15;
const SIDE_ID_BIAS: u32 = 0x0080_0000;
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

/// 线段端点为 `a`、`b`，长度为 `len`；线段距图块 `[lo, hi]` 不超过 `radius` 时返回真。
fn reaches_tile(a: P, b: P, len: f32, lo: P, hi: P, radius: f32) -> bool {
    let gap = [0, 1].map(|i| (lo[i] - a[i].max(b[i])).max(a[i].min(b[i]) - hi[i]).max(0.));
    let radius2 = radius * radius;
    if dot(gap, gap) > radius2 {
        return false;
    }
    let v = sub(b, a);
    let normal = [-v[1], v[0]];
    let reach = dot(normal.map(f32::abs), sub(hi, lo)) * 0.5;
    let offset = dot(normal, sub(lerp(lo, hi, 0.5), a)).abs();
    if offset > reach + radius * len {
        return false;
    }
    if gap == [0., 0.] && offset <= reach {
        return true;
    }
    [a, b].into_iter().any(|p| {
        let d = sub(p, [p[0].clamp(lo[0], hi[0]), p[1].clamp(lo[1], hi[1])]);
        dot(d, d) <= radius2
    }) || [lo, [lo[0], hi[1]], [hi[0], lo[1]], hi]
        .into_iter()
        .any(|p| {
            let d = sub(p, nearest(p, a, b));
            dot(d, d) <= radius2
        })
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

/// 参数是同行优先的省份编号、政治图 RGBA 字节和宽高；输出精细网格及带两侧编号和取样点的线段。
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
    let wrap = w as f32;
    // 为 GPU 上的回绕和投影保留浮点舍入余量。
    let roundoff = 16. * f32::EPSILON * w.max(h) as f32;
    let mut tiles = vec![Vec::<u32>::new(); gw * gh];
    let mut segments = Vec::new();
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_unstable_by_key(|(k, _)| *k);
    for ((id_a, id_b), pair) in groups {
        // 偏移后整段位模式都是正规有限浮点数；零保留给超出 15 位的编号。
        let side_ids = if id_b < SIDE_ID_LIMIT {
            f32::from_bits(SIDE_ID_BIAS + ((id_b << 15) | id_a))
        } else {
            0.
        };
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
                    // 第三纹素存切线角、沿线距离和两个静态省份编号。
                    for float in [
                        a,
                        b,
                        left,
                        right,
                        [tangent_angle(j), tangent_angle(j + 1)],
                        [distance, side_ids],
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
    if segments.len() / 48 > 1 << SEGMENT_BITS {
        return Err("省界线段数量超过纹理索引范围".into());
    }
    // 4×4 粗格共用候选表，上传前再筛成 2×2 小格，避免为每个小格分配临时向量。
    let cell = CELL_SIZE as usize;
    let columns = w.div_ceil(cell);
    let rows = h.div_ceil(cell);
    let mut grid = Vec::with_capacity(columns * rows * 4);
    let mut links = Vec::new();
    for i in 0..columns * rows {
        let first = links.len() / 4;
        let mut run = 0;
        let mut length = 0;
        let mut banks: &[u8] = &[];
        let x = (i % columns) * cell;
        let y = (i / columns) * cell;
        let end_x = (x + cell).min(w) as f32;
        let end_y = (y + cell).min(h) as f32;
        for &link in &tiles[y / 4 * gw + x / 4] {
            let at = (link & 0x3fff_ffff) as usize * 48;
            let [ax, ay, bx, by] = std::array::from_fn(|i| {
                let from = at + i * 4;
                f32::from_le_bytes(segments[from..from + 4].try_into().unwrap())
            });
            let a = [ax, ay];
            let b = [bx, by];
            let axis = sub(b, a);
            let len = dot(axis, axis).sqrt();
            let margin = if link & SEA_WAR_LINK != 0 {
                SEA_WAR_RADIUS
            } else {
                SURFACE_RADIUS
            };
            // 只在日期变更线两侧检查回绕副本，末列按实际地图宽度截断。
            let reaches = |offset| {
                reaches_tile(
                    a,
                    b,
                    len,
                    [x as f32 + offset, y as f32],
                    [end_x + offset, end_y],
                    margin + roundoff,
                )
            };
            let radius = margin + roundoff;
            if reaches(0.)
                || (x as f32 <= radius && reaches(wrap))
                || (end_x + radius >= wrap && reaches(-wrap))
            {
                // 两岸取样点相同才属于同一对省份。按原序合并连续段，三岔、海雾外圈和跨块缺口均保留。
                let sides = &segments[at + 16..at + 32];
                if length < RUN_LIMIT && link == run + length && sides == banks {
                    length += 1;
                } else {
                    if length > 0 {
                        links.extend_from_slice(
                            &(run | ((length - 1) << SEGMENT_BITS)).to_le_bytes(),
                        );
                    }
                    run = link;
                    length = 1;
                    banks = sides;
                }
            }
        }
        if length > 0 {
            links.extend_from_slice(&(run | ((length - 1) << SEGMENT_BITS)).to_le_bytes());
        }
        let count = links.len() / 4 - first;
        if first > 0xff_ffff || count > 255 {
            return Err("省界分块索引过大".into());
        }
        grid.extend_from_slice(&[
            (first & 255) as u8,
            ((first >> 8) & 255) as u8,
            (first >> 16) as u8,
            count as u8,
        ]);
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
#[path = "../tests/unit/border_field.rs"]
mod tests;
