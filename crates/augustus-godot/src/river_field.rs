// SPDX-License-Identifier: GPL-3.0-only

//! 将 EU4 河网变成共享水面坐标：RG 编码沿河周期，B 编码带符号岸距，A 编码半宽。

use std::collections::{HashMap, VecDeque};

/// 读取自上而下的河道索引。每段在汇流处共享距河口的里程，边缘留出双线性过滤空间。
pub fn bake(raw: &[u8], width: usize, height: usize) -> Vec<u8> {
    let cells: Vec<usize> = (0..raw.len()).filter(|&i| raw[i] <= 11).collect();
    let lookup: HashMap<_, _> = cells.iter().enumerate().map(|(n, &i)| (i, n)).collect();
    let mut graph = vec![Vec::new(); cells.len()];
    let mut xy = Vec::with_capacity(cells.len());
    for (n, &i) in cells.iter().enumerate() {
        let (x, y) = ((i % width) as i32, (i / width) as i32);
        xy.push((x as f32 + 0.5, y as f32 + 0.5));
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let (nx, ny) = (x + dx, y + dy);
                if (dx == 0 && dy == 0)
                    || nx < 0
                    || ny < 0
                    || nx >= width as i32
                    || ny >= height as i32
                {
                    continue;
                }
                if dx != 0
                    && dy != 0
                    && (raw[y as usize * width + nx as usize] <= 11
                        || raw[ny as usize * width + x as usize] <= 11)
                {
                    continue;
                }
                if let Some(&j) = lookup.get(&(ny as usize * width + nx as usize)) {
                    graph[n].push(j);
                }
            }
        }
    }
    for _ in 0..2 {
        let previous = xy.clone();
        for (i, n) in graph.iter().enumerate() {
            if let [a, b] = n.as_slice() {
                xy[i] = (
                    previous[i].0 * 0.5 + (previous[*a].0 + previous[*b].0) * 0.25,
                    previous[i].1 * 0.5 + (previous[*a].1 + previous[*b].1) * 0.25,
                );
            }
        }
    }
    let mut distance = vec![f32::INFINITY; cells.len()];
    let mut seen = vec![false; cells.len()];
    let mut queue = VecDeque::new();
    for seed in 0..cells.len() {
        if seen[seed] {
            continue;
        }
        let mut outlet = seed;
        let mut best = 0;
        seen[seed] = true;
        queue.push_back(seed);
        while let Some(i) = queue.pop_front() {
            let level = raw[cells[i]];
            if graph[i].len() == 1 && level != 0 && level >= best {
                best = level;
                outlet = i;
            }
            for &n in &graph[i] {
                if !seen[n] {
                    seen[n] = true;
                    queue.push_back(n);
                }
            }
        }
        distance[outlet] = 0.;
        queue.push_back(outlet);
        while let Some(i) = queue.pop_front() {
            for &n in &graph[i] {
                if distance[n].is_infinite() {
                    distance[n] = distance[i] + (xy[n].0 - xy[i].0).hypot(xy[n].1 - xy[i].1);
                    queue.push_back(n);
                }
            }
        }
    }
    let radius: Vec<f32> = cells
        .iter()
        .enumerate()
        .map(|(i, &cell)| {
            let level = if raw[cell] >= 3 {
                raw[cell]
            } else {
                graph[i].iter().map(|&n| raw[cells[n]]).max().unwrap_or(3)
            };
            0.46 + 0.26 * f32::from(level.saturating_sub(3))
        })
        .collect();
    // 空像素的半宽与带符号距离必须一起趋零，否则过滤会在岸外穿过第二次河心。
    let mut bytes = [0, 0, 127, 0].repeat(raw.len());
    let mut nearest = vec![255u8; raw.len()];
    for (i, edges) in graph.iter().enumerate() {
        for &j in edges {
            if j <= i {
                continue;
            }
            let (a, b) = if distance[i] >= distance[j] {
                (i, j)
            } else {
                (j, i)
            };
            let ((x, y), (ex, ey)) = (xy[a], xy[b]);
            let (dx, dy) = (ex - x, ey - y);
            let len = dx.hypot(dy);
            if len < 0.01 {
                continue;
            }
            let pad = radius[a].max(radius[b]) + 1.5;
            for by in ((y.min(ey) - pad).floor() as i32).max(0)
                ..=((y.max(ey) + pad) as i32).min(height as i32 - 1)
            {
                for bx in ((x.min(ex) - pad).floor() as i32).max(0)
                    ..=((x.max(ex) + pad) as i32).min(width as i32 - 1)
                {
                    let (qx, qy) = (bx as f32 + 0.5 - x, by as f32 + 0.5 - y);
                    let t = ((qx * dx + qy * dy) / (len * len)).clamp(0., 1.);
                    let d = (qx - t * dx).hypot(qy - t * dy);
                    let r = radius[a] + t * (radius[b] - radius[a]);
                    if d > r + 1.5 {
                        continue;
                    }
                    let idx = by as usize * width + bx as usize;
                    let metric = (d * 40.) as u8;
                    if metric >= nearest[idx] {
                        continue;
                    }
                    nearest[idx] = metric;
                    let signed = d * (dx * qy - dy * qx).signum();
                    let phase = -(distance[a] + t * (distance[b] - distance[a]))
                        * std::f32::consts::TAU
                        * 0.05;
                    let (s, c) = phase.sin_cos();
                    bytes[idx * 4..idx * 4 + 4].copy_from_slice(&[
                        (127.5 + 127. * c) as u8,
                        (127.5 + 127. * s) as u8,
                        (127.5 + signed * 25.) as u8,
                        (r * 80.) as u8,
                    ]);
                }
            }
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    #[test]
    fn width_and_phase_follow_the_channel() {
        let mut raw = vec![255; 15 * 9];
        for x in 2..13 {
            raw[4 * 15 + x] = if x == 2 {
                0
            } else if x < 7 {
                3
            } else {
                9
            };
        }
        let out = super::bake(&raw, 15, 9);
        let at = |x: usize, y: usize| &out[(y * 15 + x) * 4..(y * 15 + x) * 4 + 4];
        assert!(at(10, 4)[3] > at(4, 4)[3]);
        assert_ne!(at(4, 4)[0..2], at(5, 4)[0..2]);
        assert!(at(10, 3)[2] < at(10, 5)[2]);
        assert_eq!(at(0, 0)[3], 0);
        for x in [4, 10] {
            for side in [-1, 1] {
                for k in 0..40 {
                    let d = k as f32 / 10.;
                    let yf = 4. + side as f32 * d;
                    let a = at(x, yf.floor() as usize);
                    let b = at(x, yf.ceil() as usize);
                    let sample = |i: usize| a[i] as f32 + (b[i] as f32 - a[i] as f32) * yf.fract();
                    let half = sample(3) / 80.;
                    if half > 0.18 && d > at(x, 4)[3] as f32 / 80. + 0.5 {
                        assert!(
                            (sample(2) - 127.5).abs() / 25. > half,
                            "second river center at {x},{yf}"
                        );
                    }
                }
            }
        }
    }
}
