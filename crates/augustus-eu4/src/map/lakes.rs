// SPDX-License-Identifier: GPL-3.0-only

//! 将原版高原湖泊的三角带水位写入地表高度通道。

use crate::encoding::Eu4Tape;
/// 将一个湖泊配置文件应用到宽为 width 的 RGBA 地表中，只修改三角带内水域的 A 通道。
/// 配置的坐标从左下起算，height 单位为高度图单通道值的五分之一。
pub fn apply_lake_levels(bytes: &[u8], width: usize, surface: &mut [u8]) -> Result<(), String> {
    let h = surface.len() / (4 * width);
    let tape = jomini::TextTape::from_slice(bytes).map_err(|e| e.to_string())?;
    for (k, _, v) in tape.eu4_reader().fields() {
        if k.read_str() != "lake" {
            continue;
        }
        let mut vertices = Vec::new();
        let mut level = None;
        for (key, _, value) in v.read_object().map_err(|e| e.to_string())?.fields() {
            match key.read_str().as_ref() {
                "triangle_strip" => {
                    let mut coords = Vec::new();
                    for v in value.read_array().map_err(|e| e.to_string())?.values() {
                        coords.push(
                            v.read_scalar()
                                .map_err(|e| e.to_string())?
                                .to_f64()
                                .map_err(|e| format!("{e:?}"))? as f32,
                        );
                    }
                    if !coords.len().is_multiple_of(2) {
                        return Err("湖泊三角带坐标缺少 Y".into());
                    }
                    vertices = coords
                        .chunks_exact(2)
                        .map(|p| [p[0], h as f32 - p[1]])
                        .collect();
                }
                "height" => {
                    level = Some(
                        (value
                            .read_scalar()
                            .map_err(|e| e.to_string())?
                            .to_f64()
                            .map_err(|e| format!("{e:?}"))?
                            * 5.)
                            .round()
                            .clamp(0., 255.) as u8,
                    );
                }
                _ => {}
            }
        }
        let level = level.ok_or("湖泊缺少水位")?;
        for t in vertices.windows(3) {
            let bounds = |d: usize, max: usize| {
                let lo = t.iter().map(|p| p[d]).fold(f32::INFINITY, f32::min);
                let hi = t.iter().map(|p| p[d]).fold(f32::NEG_INFINITY, f32::max);
                (lo.floor().clamp(0., max as f32) as usize)
                    ..(hi.ceil().clamp(0., max as f32) as usize)
            };
            let cross = |a: [f32; 2], b: [f32; 2], x: f32, y: f32| {
                (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
            };
            for y in bounds(1, h) {
                for x in bounds(0, width) {
                    let i = (y * width + x) * 4;
                    if surface[i + 1] == 0 {
                        continue;
                    }
                    let s = [0, 1, 2]
                        .map(|j| cross(t[j], t[(j + 1) % 3], x as f32 + 0.5, y as f32 + 0.5));
                    if s.iter().all(|&v| v >= 0.) || s.iter().all(|&v| v <= 0.) {
                        surface[i + 3] = level;
                    }
                }
            }
        }
    }
    Ok(())
}
