// SPDX-License-Identifier: GPL-3.0-only

//! Pure Rust DDS decoding for the formats used by EU4.

use std::path::Path;

use crate::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

pub fn decode_dds(bytes: &[u8]) -> Result<DecodedImage, Error> {
    decode_dds_bytes(Path::new("<memory>.dds"), bytes)
}

pub fn decode_dds_bytes(path: &Path, bytes: &[u8]) -> Result<DecodedImage, Error> {
    if bytes.len() < 128 || &bytes[..4] != b"DDS " {
        return Err(Error::invalid(path, "expected a DDS header"));
    }
    let width = read_u32(bytes, 16).ok_or_else(|| Error::invalid(path, "missing width"))?;
    let height = read_u32(bytes, 12).ok_or_else(|| Error::invalid(path, "missing height"))?;
    if width == 0 || height == 0 {
        return Err(Error::invalid(path, "DDS dimensions must be positive"));
    }
    let pixel_flags =
        read_u32(bytes, 80).ok_or_else(|| Error::invalid(path, "missing pixel format flags"))?;
    let fourcc = &bytes[84..88];
    let format = match fourcc {
        b"DXT1" => Some(BlockFormat::Dxt1),
        b"DXT3" => Some(BlockFormat::Dxt3),
        b"DXT5" => Some(BlockFormat::Dxt5),
        _ => None,
    };
    if let Some(format) = format {
        return decode_block_compressed(path, bytes, width, height, format);
    }
    let bits = read_u32(bytes, 88).ok_or_else(|| Error::invalid(path, "missing RGB bit count"))?;
    if pixel_flags & 0x40 == 0 || (bits != 24 && bits != 32) {
        return Err(Error::invalid(path, "unsupported DDS pixel format"));
    }
    decode_uncompressed(path, bytes, width, height, bits)
}

#[derive(Clone, Copy)]
enum BlockFormat {
    Dxt1,
    Dxt3,
    Dxt5,
}

fn decode_block_compressed(
    path: &Path,
    bytes: &[u8],
    width: u32,
    height: u32,
    format: BlockFormat,
) -> Result<DecodedImage, Error> {
    let blocks_x = width.div_ceil(4) as usize;
    let blocks_y = height.div_ceil(4) as usize;
    let block_size = if matches!(format, BlockFormat::Dxt1) {
        8
    } else {
        16
    };
    let needed = 128usize
        .checked_add(
            blocks_x
                .checked_mul(blocks_y)
                .and_then(|n| n.checked_mul(block_size))
                .ok_or_else(|| Error::invalid(path, "DDS block count overflow"))?,
        )
        .ok_or_else(|| Error::invalid(path, "DDS size overflow"))?;
    if bytes.len() < needed {
        return Err(Error::invalid(path, "DDS pixel data is truncated"));
    }
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| Error::invalid(path, "DDS image size overflow"))?;
    let mut rgba8 = vec![0; pixel_count];
    let mut cursor = 128;
    for block_y in 0..blocks_y {
        for block_x in 0..blocks_x {
            let block = &bytes[cursor..cursor + block_size];
            cursor += block_size;
            write_block(
                block,
                format,
                &mut rgba8,
                BlockTarget {
                    width: width as usize,
                    height: height as usize,
                    origin_x: block_x * 4,
                    origin_y: block_y * 4,
                },
            );
        }
    }
    Ok(DecodedImage {
        width,
        height,
        rgba8,
    })
}

fn decode_uncompressed(
    path: &Path,
    bytes: &[u8],
    width: u32,
    height: u32,
    bits: u32,
) -> Result<DecodedImage, Error> {
    let bytes_per_pixel = (bits / 8) as usize;
    let row_bytes = (width as usize)
        .checked_mul(bytes_per_pixel)
        .ok_or_else(|| Error::invalid(path, "DDS row size overflow"))?;
    const DDSD_PITCH: u32 = 0x8;
    let row_stride = if read_u32(bytes, 8).unwrap_or(0) & DDSD_PITCH != 0 {
        (read_u32(bytes, 20).unwrap_or(0) as usize).max(row_bytes)
    } else {
        row_bytes
    };
    let needed = 128usize
        .checked_add(
            row_stride
                .checked_mul(height as usize)
                .ok_or_else(|| Error::invalid(path, "DDS size overflow"))?,
        )
        .ok_or_else(|| Error::invalid(path, "DDS size overflow"))?;
    if bytes.len() < needed {
        return Err(Error::invalid(path, "DDS pixel data is truncated"));
    }
    let mut rgba8 = vec![0; width as usize * height as usize * 4];
    let masks = [
        read_u32(bytes, 92).unwrap_or(0x00ff0000),
        read_u32(bytes, 96).unwrap_or(0x0000ff00),
        read_u32(bytes, 100).unwrap_or(0x000000ff),
        read_u32(bytes, 104).unwrap_or(if bits == 32 { 0xff000000 } else { 0 }),
    ];
    // EU4 的原画和波纹图使用 BGRA8；按行交换通道，同时跳过行尾填充。
    if bits == 32 && masks == [0xff0000, 0xff00, 0xff, 0xff000000] {
        for (row, target) in bytes[128..needed]
            .chunks_exact(row_stride)
            .zip(rgba8.chunks_exact_mut(row_bytes))
        {
            target.copy_from_slice(&row[..row_bytes]);
            for pixel in target.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
        return Ok(DecodedImage {
            width,
            height,
            rgba8,
        });
    }
    for y in 0..height as usize {
        let source_row = 128 + y * row_stride;
        for x in 0..width as usize {
            let source = source_row + x * bytes_per_pixel;
            let target = (y * width as usize + x) * 4;
            if bits == 24 {
                rgba8[target..target + 4].copy_from_slice(&[
                    bytes[source + 2],
                    bytes[source + 1],
                    bytes[source],
                    255,
                ]);
            } else {
                let value =
                    u32::from_le_bytes(bytes[source..source + 4].try_into().expect("DDS pixel"));
                rgba8[target] = mask_channel(value, masks[0]);
                rgba8[target + 1] = mask_channel(value, masks[1]);
                rgba8[target + 2] = mask_channel(value, masks[2]);
                rgba8[target + 3] = if masks[3] == 0 {
                    255
                } else {
                    mask_channel(value, masks[3])
                };
            }
        }
    }
    Ok(DecodedImage {
        width,
        height,
        rgba8,
    })
}

fn mask_channel(value: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let value = (value & mask) >> shift;
    let max = mask >> shift;
    ((value * 255 + max / 2) / max) as u8
}

struct BlockTarget {
    width: usize,
    height: usize,
    origin_x: usize,
    origin_y: usize,
}

fn write_block(block: &[u8], format: BlockFormat, pixels: &mut [u8], target: BlockTarget) {
    let (alphas, color) = match format {
        BlockFormat::Dxt1 => ([255; 16], block),
        BlockFormat::Dxt3 => {
            let alphas = std::array::from_fn(|i| ((block[i / 2] >> (4 * (i % 2))) & 15) * 17);
            (alphas, &block[8..16])
        }
        BlockFormat::Dxt5 => (dxt5_alphas(block), &block[8..16]),
    };
    let colors = dxt_colors(color, matches!(format, BlockFormat::Dxt1));
    let indices = u32::from_le_bytes(color[4..8].try_into().expect("DXT color indices"));
    for (pixel, alpha) in alphas.iter().enumerate() {
        let x = target.origin_x + pixel % 4;
        let y = target.origin_y + pixel / 4;
        if x >= target.width || y >= target.height {
            continue;
        }
        let color_index = ((indices >> (pixel * 2)) & 3) as usize;
        let at = (y * target.width + x) * 4;
        let [red, green, blue] = colors[color_index];
        pixels[at] = red;
        pixels[at + 1] = green;
        pixels[at + 2] = blue;
        pixels[at + 3] = *alpha;
    }
}
fn dxt5_alphas(block: &[u8]) -> [u8; 16] {
    let first = block[0];
    let second = block[1];
    let mut palette = [0; 8];
    palette[0] = first;
    palette[1] = second;
    if first > second {
        for index in 1usize..7usize {
            let index_u16 = index as u16;
            palette[index + 1] =
                (((7 - index_u16) * u16::from(first) + index_u16 * u16::from(second)) / 7) as u8;
        }
    } else {
        for index in 1usize..5usize {
            let index_u16 = index as u16;
            palette[index + 1] =
                (((5 - index_u16) * u16::from(first) + index_u16 * u16::from(second)) / 5) as u8;
        }
        palette[6] = 0;
        palette[7] = 255;
    }
    let mut bits = 0u64;
    for (place, byte) in block[2..8].iter().enumerate() {
        bits |= u64::from(*byte) << (place * 8);
    }
    let mut alphas = [0; 16];
    for pixel in 0..16 {
        alphas[pixel] = palette[((bits >> (pixel * 3)) & 7) as usize];
    }
    alphas
}

fn dxt_colors(block: &[u8], allow_transparent: bool) -> [[u8; 3]; 4] {
    let first = u16::from_le_bytes([block[0], block[1]]);
    let second = u16::from_le_bytes([block[2], block[3]]);
    let mut colors = [rgb565(first), rgb565(second), [0, 0, 0], [0, 0, 0]];
    if first > second || !allow_transparent {
        colors[2] = mix(colors[0], colors[1], 2, 1);
        colors[3] = mix(colors[0], colors[1], 1, 2);
    } else {
        colors[2] = mix(colors[0], colors[1], 1, 1);
    }
    colors
}

fn mix(first: [u8; 3], second: [u8; 3], first_weight: u16, second_weight: u16) -> [u8; 3] {
    let divisor = first_weight + second_weight;
    let mut mixed = [0; 3];
    for channel in 0..3 {
        mixed[channel] = ((u16::from(first[channel]) * first_weight
            + u16::from(second[channel]) * second_weight)
            / divisor) as u8;
    }
    mixed
}

fn rgb565(color: u16) -> [u8; 3] {
    [
        (((color >> 11) & 31) * 255 / 31) as u8,
        (((color >> 5) & 63) * 255 / 63) as u8,
        ((color & 31) * 255 / 31) as u8,
    ]
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    bytes
        .get(offset..offset + 4)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::decode_dds;

    fn header(width: u32, height: u32, fourcc: &[u8; 4]) -> Vec<u8> {
        let mut bytes = vec![0; 128];
        bytes[0..4].copy_from_slice(b"DDS ");
        bytes[12..16].copy_from_slice(&height.to_le_bytes());
        bytes[16..20].copy_from_slice(&width.to_le_bytes());
        bytes[84..88].copy_from_slice(fourcc);
        bytes
    }

    #[test]
    fn decodes_dxt1() {
        let mut bytes = header(4, 4, b"DXT1");
        bytes.extend_from_slice(&[0xff, 0xff, 0, 0, 0, 0, 0, 0]);
        let image = decode_dds(&bytes).expect("DXT1");
        assert_eq!(image.rgba8[0..4], [255, 255, 255, 255]);
    }

    #[test]
    fn decodes_dxt3_border_alpha_nibbles() {
        let mut bytes = header(4, 4, b"DXT3");
        bytes.extend_from_slice(&[0xf0, 0x81, 0, 0, 0, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        let image = decode_dds(&bytes).unwrap();
        assert_eq!(
            &image.rgba8[..16],
            &[
                170, 170, 170, 0, 170, 170, 170, 255, 170, 170, 170, 17, 170, 170, 170, 136
            ]
        );
    }

    #[test]
    fn decodes_dxt5_alpha() {
        let mut bytes = header(4, 4, b"DXT5");
        bytes.extend_from_slice(&[0, 255, 0, 0, 0, 0, 0, 0]);
        bytes.extend_from_slice(&[0xff, 0xff, 0, 0, 0, 0, 0, 0]);
        let image = decode_dds(&bytes).expect("DXT5");
        assert_eq!(image.rgba8[3], 0);
    }

    #[test]
    fn rgb_rows_obey_pitch_only_when_declared() {
        for (flags, field, padding) in [(0x80000u32, 6u32, 0), (0x8, 4, 1)] {
            let mut bytes = header(1, 2, &[0; 4]);
            bytes[8..12].copy_from_slice(&flags.to_le_bytes());
            bytes[20..24].copy_from_slice(&field.to_le_bytes());
            bytes[80..84].copy_from_slice(&0x40u32.to_le_bytes());
            bytes[88..92].copy_from_slice(&24u32.to_le_bytes());
            for pixel in [[1, 2, 3], [4, 5, 6]] {
                bytes.extend(pixel);
                bytes.extend(std::iter::repeat_n(0, padding));
            }
            assert_eq!(
                decode_dds(&bytes).unwrap().rgba8,
                [3, 2, 1, 255, 6, 5, 4, 255]
            );
        }
    }

    #[test]
    fn rejects_bad_input() {
        assert!(decode_dds(b"bad").is_err());
        let mut bytes = header(4, 4, b"DXT1");
        bytes.truncate(128);
        assert!(decode_dds(&bytes).is_err());
    }
}
