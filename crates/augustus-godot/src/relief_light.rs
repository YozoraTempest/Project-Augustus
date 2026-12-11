// SPDX-License-Identifier: GPL-3.0-only

//! 将常年雪线与地形投影烘焙一次；相机移动只采样纹理。

/// 行方向的均值滤波，并转置供纵向复用；经度循环，纬度在极点截断。
fn blur_rows(src: &[f32], w: usize, h: usize, r: isize, wrap: bool, dst: &mut [f32]) {
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let at = |i: isize| {
            row[if wrap {
                i.rem_euclid(w as isize)
            } else {
                i.clamp(0, w as isize - 1)
            } as usize]
        };
        let mut sum: f32 = (-r..=r).map(at).sum();
        for x in 0..w {
            dst[x * h + y] = sum / (2 * r + 1) as f32;
            sum += at(x as isize + r + 1) - at(x as isize - r);
        }
    }
}

fn soften(field: &mut [f32], scratch: &mut [f32], w: usize, h: usize, radius: isize) {
    blur_rows(field, w, h, radius, true, scratch);
    blur_rows(scratch, h, w, radius, false, field);
}

/// 用转换后的入射方向采样上游坡面；返回半分辨率 RGBA（雪量、冬季、阴影、海拔）。
pub fn bake(
    size: (u32, u32),
    surface: &[u8],
    ids: &[u32],
    winter: &[u8],
    direction: [f32; 3],
) -> Vec<u8> {
    let (sw, sh) = (size.0 as usize, size.1 as usize);
    let (w, h) = (sw.div_ceil(2), sh.div_ceil(2));
    let mut field = vec![0.; w * h];
    let mut out = vec![0u8; 4 * w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let mut peak = 0u32;
            let mut altitude = 0u32;
            let mut climate = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let j = (2 * y + dy).min(sh - 1) * sw + (2 * x + dx).min(sw - 1);
                    peak += surface[j * 4 + 2] as u32;
                    altitude += surface[j * 4] as u32;
                    climate += winter[ids[j] as usize] as u32;
                }
            }
            field[i] = peak as f32 / (4. * 255.);
            out[4 * i + 1] = (climate / 4) as u8;
            out[4 * i + 3] = (altitude / 4) as u8;
        }
    }
    let mut scratch = vec![0.; w * h];
    soften(&mut field, &mut scratch, w, h, 1);
    let narrow = field.clone();
    soften(&mut field, &mut scratch, w, h, 3);
    soften(&mut field, &mut scratch, w, h, 3);
    let [east, vertical, south] = direction;
    let horizontal = east.hypot(south);
    let step = |length: f32| {
        let reach = length * std::f32::consts::SQRT_2 / horizontal;
        (
            -(reach * east).round() as isize,
            -(reach * south).round() as isize,
        )
    };
    let (short, long, cutoff) = if horizontal > 0. {
        let grade = -vertical / horizontal;
        let stock_grade = 8. / 5.0f32.hypot(5.);
        (step(1.), step(4.), 0.62 * grade / stock_grade)
    } else {
        ((0, 0), (0, 0), 0.)
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            out[4 * i] = ((0.23 * narrow[i] + 0.77 * field[i]) * 255.).round() as u8;
            let height = |(dx, dy): (isize, isize)| {
                let col = (x as isize + dx).rem_euclid(w as isize) as usize;
                let row = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                out[4 * (row * w + col) + 3] as f32 * 0.2
            };
            let base = height((0, 0));
            let slope = ((height(short) - base) / 2.83).max((height(long) - base) / 11.31);
            let f = ((slope - cutoff) / 0.88).clamp(0., 1.);
            out[4 * i + 2] = (f * f * (3. - 2. * f) * 255.).round() as u8;
        }
    }
    out
}
