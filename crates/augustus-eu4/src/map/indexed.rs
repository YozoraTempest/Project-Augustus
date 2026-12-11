// SPDX-License-Identifier: GPL-3.0-only

//! 读取 8 位索引和 24 位 BMP。地形图要保留调色板序号，不能先转成 RGB。

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedBitmap {
    pub width: u32,
    pub height: u32,
    /// 从上到下、从左到右的调色板序号。
    pub indices: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RgbBitmap {
    pub width: u32,
    pub height: u32,
    /// 从上到下、从左到右的 RGB。
    pub pixels: Vec<[u8; 3]>,
}

pub(crate) fn read_indexed(bytes: &[u8]) -> Result<IndexedBitmap, String> {
    let image = decode(bytes)?;
    if image.bits != 8 {
        return Err("terrain bitmap must be 8-bit indexed".to_owned());
    }
    Ok(IndexedBitmap {
        width: image.width,
        height: image.height,
        indices: image.indices,
    })
}

pub(crate) fn read_rgb(bytes: &[u8]) -> Result<RgbBitmap, String> {
    let image = decode(bytes)?;
    let pixels = if image.bits == 24 {
        image
            .indices
            .chunks_exact(3)
            .map(|pixel| [pixel[2], pixel[1], pixel[0]])
            .collect()
    } else {
        image
            .indices
            .iter()
            .map(|index| {
                let entry = image
                    .palette
                    .get(usize::from(*index))
                    .ok_or_else(|| format!("palette index {index} is outside the BMP palette"))?;
                Ok(*entry)
            })
            .collect::<Result<Vec<_>, String>>()?
    };
    Ok(RgbBitmap {
        width: image.width,
        height: image.height,
        pixels,
    })
}

/// 规则按颜色分类，渲染使用原始序号。索引 BMP 只对调色板分类；24 位 BMP 直接生成 0/1 判定图。
pub(crate) struct ClassifiedBitmap {
    pub image: IndexedBitmap,
    pub classes: [bool; 256],
    pub has_palette: bool,
}

pub(crate) fn read_classified(
    bytes: &[u8],
    classify: impl Fn([u8; 3]) -> bool,
) -> Result<ClassifiedBitmap, String> {
    let decoded = decode(bytes)?;
    let mut classes = [false; 256];
    let has_palette = decoded.bits == 8;
    let indices = if has_palette {
        if decoded.palette.len() < classes.len()
            && let Some(index) = decoded
                .indices
                .iter()
                .find(|&&i| usize::from(i) >= decoded.palette.len())
        {
            return Err(format!("palette index {index} is outside the BMP palette"));
        }
        for (slot, color) in classes.iter_mut().zip(decoded.palette) {
            *slot = classify(color);
        }
        decoded.indices
    } else {
        classes[1] = true;
        decoded
            .indices
            .chunks_exact(3)
            .map(|bgr| u8::from(classify([bgr[2], bgr[1], bgr[0]])))
            .collect()
    };
    Ok(ClassifiedBitmap {
        image: IndexedBitmap {
            width: decoded.width,
            height: decoded.height,
            indices,
        },
        classes,
        has_palette,
    })
}

struct Decoded {
    width: u32,
    height: u32,
    bits: u16,
    indices: Vec<u8>,
    palette: Vec<[u8; 3]>,
}

fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    if bytes.len() < 54 || bytes[0] != b'B' || bytes[1] != b'M' {
        return Err("invalid BMP header".to_owned());
    }
    let offset = u32_at(bytes, 10)?;
    let header_size = u32_at(bytes, 14)?;
    if header_size < 40 {
        return Err("unsupported BMP header".to_owned());
    }
    let width = i32_at(bytes, 18)?;
    let height_raw = i32_at(bytes, 22)?;
    if width <= 0 || height_raw == 0 || height_raw == i32::MIN {
        return Err("invalid BMP dimensions".to_owned());
    }
    let planes = u16_at(bytes, 26)?;
    let bits = u16_at(bytes, 28)?;
    let compression = u32_at(bytes, 30)?;
    if planes != 1 || compression != 0 || !matches!(bits, 8 | 24) {
        return Err("only uncompressed 8-bit and 24-bit BMP files are supported".to_owned());
    }
    let width = u32::try_from(width).expect("宽度已确认为正数");
    let top_down = height_raw < 0;
    let height = height_raw.unsigned_abs();
    let count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "bitmap is too large".to_owned())?;
    let stride = (u64::from(width) * u64::from(bits)).div_ceil(32) * 4;
    let data_end = u64::from(offset)
        .checked_add(
            stride
                .checked_mul(u64::from(height))
                .ok_or_else(|| "bitmap is too large".to_owned())?,
        )
        .ok_or_else(|| "bitmap is too large".to_owned())?;
    if data_end > bytes.len() as u64 {
        return Err("truncated BMP pixel data".to_owned());
    }

    let mut palette = Vec::new();
    if bits == 8 {
        let colors_used = u32_at(bytes, 46)?;
        let colors = if colors_used == 0 { 256 } else { colors_used };
        if colors > 256 {
            return Err("8-bit BMP palette is too large".to_owned());
        }
        let palette_at = 14 + header_size;
        let palette_end = u64::from(palette_at)
            .checked_add(u64::from(colors) * 4)
            .ok_or_else(|| "bitmap is too large".to_owned())?;
        if palette_end > bytes.len() as u64 {
            return Err("truncated BMP palette".to_owned());
        }
        palette.reserve(colors as usize);
        for index in 0..colors {
            let at = (palette_at + index * 4) as usize;
            palette.push([bytes[at + 2], bytes[at + 1], bytes[at]]);
        }
    }

    let bytes_per_pixel = usize::from(bits / 8);
    let mut indices = vec![0; count * bytes_per_pixel];
    for file_row in 0..height {
        let y = if top_down {
            file_row
        } else {
            height - 1 - file_row
        };
        let row = (u64::from(offset) + u64::from(file_row) * stride) as usize;
        let target = (y as usize) * (width as usize) * bytes_per_pixel;
        let source = &bytes[row..row + (width as usize) * bytes_per_pixel];
        indices[target..target + source.len()].copy_from_slice(source);
    }
    Ok(Decoded {
        width,
        height,
        bits,
        indices,
        palette,
    })
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, String> {
    let bytes = bytes.get(at..at + 2).ok_or("truncated BMP header")?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    let bytes = bytes.get(at..at + 4).ok_or("truncated BMP header")?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn i32_at(bytes: &[u8], at: usize) -> Result<i32, String> {
    Ok(i32::from_le_bytes(u32_at(bytes, at)?.to_le_bytes()))
}
