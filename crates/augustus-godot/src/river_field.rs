// SPDX-License-Identifier: GPL-3.0-only

//! 将 EU4 河网变成共享水面坐标：RG 编码沿河周期和水面覆盖，B 编码带符号岸距，A 编码半宽。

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
    let mut bytes = [128, 128, 127, 0].repeat(raw.len());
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
                    // 真水面优先于邻河的过滤带，外岸使用弱相位以阻止岸距滤波出假河心。
                    let signed = d * (dx * qy - dy * qx).signum();
                    let bank = (127.5 + signed * 25.) as u8;
                    let half_width = (r * 80.) as u8;
                    let wet = (f32::from(bank) - 127.5).abs()
                        < f32::from(half_width) * (1.22 * 25. / 80.);
                    let metric = ((d * 40.) as u8).min(126) | if wet { 0 } else { 128 };
                    if metric >= nearest[idx] {
                        continue;
                    }
                    nearest[idx] = metric;
                    let phase = -(distance[a] + t * (distance[b] - distance[a]))
                        * std::f32::consts::TAU
                        * 0.05;
                    let (s, c) = phase.sin_cos();
                    let amplitude = if wet { 127. } else { 60. };
                    bytes[idx * 4..idx * 4 + 4].copy_from_slice(&[
                        (127.5 + amplitude * c).round() as u8,
                        (127.5 + amplitude * s).round() as u8,
                        bank,
                        half_width,
                    ]);
                }
            }
        }
    }
    bytes
}

#[cfg(test)]
#[path = "../tests/unit/river_field.rs"]
mod tests;
