// SPDX-License-Identifier: GPL-3.0-only

//! 将省份位图转换为按行排列的编号数组，并统计实际出现的省份。

use std::collections::{BTreeSet, HashSet};

use crate::{Error, content::ContentFile};

use super::definitions::Definitions;

pub(super) struct Raster {
    pub pixels: Vec<u32>,
    pub mapped_ids: BTreeSet<u32>,
    pub unassigned_pixels: usize,
}

pub(super) fn load(
    file: &ContentFile,
    width: u32,
    height: u32,
    definitions: &Definitions,
) -> Result<Raster, Error> {
    // 配置可以引用任意文件名，显式指定 BMP 格式，不依赖扩展名识别。
    let bitmap = image::load_from_memory_with_format(&file.bytes, image::ImageFormat::Bmp)
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
        .into_rgb8();
    if bitmap.dimensions() != (width, height) {
        return Err(Error::invalid(
            &file.path,
            format!(
                "bitmap is {} x {}, but default.map specifies {width} x {height}",
                bitmap.width(),
                bitmap.height()
            ),
        ));
    }

    let rgb = bitmap.as_raw().as_chunks::<3>().0;
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let band = (height as usize).div_ceil(workers) * width as usize;
    let mut pixels = vec![0; rgb.len()];
    let (mapped, unassigned_pixels) = std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for (src, dst) in rgb.chunks(band).zip(pixels.chunks_mut(band)) {
            jobs.push(scope.spawn(move || decode_band(src, dst, definitions)));
        }
        let mut mapped = BTreeSet::new();
        let mut unassigned = 0;
        for job in jobs {
            let (seen, missing) = job.join().expect("province raster worker")?;
            mapped.extend(seen);
            unassigned += missing;
        }
        Ok::<_, Error>((mapped, unassigned))
    })?;
    Ok(Raster {
        pixels,
        mapped_ids: mapped,
        unassigned_pixels,
    })
}

/// 将一条连续 RGB 行带写入对应的编号切片，返回出现的编号和未分配像素数。
/// 同色像素复用上一个编号；遇到歧义颜色立即返回定义表的原错误。
fn decode_band(
    rgb: &[[u8; 3]],
    out: &mut [u32],
    definitions: &Definitions,
) -> Result<(HashSet<u32>, usize), Error> {
    let mut seen = HashSet::new();
    let mut previous = None;
    let mut id = 0;
    let mut missing = 0;
    for (&color, slot) in rgb.iter().zip(out) {
        if previous != Some(color) {
            id = definitions.province_for_color(color)?.unwrap_or(0);
            if id != 0 {
                seen.insert(id);
            }
            previous = Some(color);
        }
        *slot = id;
        missing += usize::from(id == 0);
    }
    Ok((seen, missing))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_color_bands_preserve_unknown_pixels_and_report_used_ambiguities() {
        let file = ContentFile {
            path: "definition.csv".into(),
            bytes: b"id;r;g;b;name\n1;1;2;3;A\n2;4;5;6;B\n3;9;9;9;C\n4;9;9;9;D\n".to_vec(),
        };
        let definitions = Definitions::parse(&file, 5).unwrap();
        let rgb = [
            [1, 2, 3],
            [1, 2, 3],
            [8, 8, 8],
            [8, 8, 8],
            [4, 5, 6],
            [1, 2, 3],
        ];
        let mut ids = [0; 6];
        let mut mapped = BTreeSet::new();
        let mut unassigned = 0;
        for (src, dst) in rgb.chunks(3).zip(ids.chunks_mut(3)) {
            let (seen, missing) = decode_band(src, dst, &definitions).unwrap();
            mapped.extend(seen);
            unassigned += missing;
        }
        assert_eq!(ids, [1, 1, 0, 0, 2, 1]);
        assert_eq!(mapped, BTreeSet::from([1, 2]));
        assert_eq!(unassigned, 2);
        assert!(
            decode_band(&[[9, 9, 9]], &mut ids[..1], &definitions)
                .unwrap_err()
                .to_string()
                .contains("multiple provinces")
        );
    }
}
