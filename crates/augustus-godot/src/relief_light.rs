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

/// 输入 RGBA 高度/海岸层、省编号和逐省冬季强度；输出半分辨率 RGBA（雪量、冬季、阴影、海拔）。
pub fn bake(size: (u32, u32), surface: &[u8], ids: &[u32], winter: &[u8]) -> Vec<u8> {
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
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            out[4 * i] = ((0.23 * narrow[i] + 0.77 * field[i]) * 255.).round() as u8;
            let height =
                |n: usize| out[4 * ((y + n).min(h - 1) * w + (x + n) % w) + 3] as f32 * 0.2;
            let slope = ((height(1) - height(0)) / 2.83).max((height(4) - height(0)) / 11.31);
            let f = ((slope - 0.62) / 0.88).clamp(0., 1.);
            out[4 * i + 2] = (f * f * (3. - 2. * f) * 255.).round() as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn snow_edge_has_partial_coverage_and_preserves_its_core() {
        let (w, h) = (128, 4);
        let mut surface = vec![0; 4 * w * h];
        for y in 0..h {
            for x in 0..w {
                surface[4 * (y * w + x) + 2] = u8::from((32..96).contains(&x)) * 255;
            }
        }
        let field = super::bake((w as u32, h as u32), &surface, &vec![0; w * h], &[0]);
        let edge: Vec<_> = (9..24).map(|i| field[i * 4]).collect();
        assert!(edge.windows(2).all(|w| w[1] >= w[0]));
        assert!(edge.iter().filter(|v| (5..250).contains(*v)).count() >= 8);
        assert_eq!((field[0], field[32 * 4]), (0, 255));
    }
}
