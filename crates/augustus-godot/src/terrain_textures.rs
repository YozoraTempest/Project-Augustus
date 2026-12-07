// SPDX-License-Identifier: GPL-3.0-only

//! 从欧陆安装目录读取地形贴图。文件留在原处，不复制进仓库。

use std::path::Path;

use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

pub struct TerrainTextures {
    pub color: Gd<ImageTexture>,
    pub atlas: Gd<ImageTexture>,
    pub indices: Gd<ImageTexture>,
    pub water_color: Gd<ImageTexture>,
    pub water_detail: Gd<ImageTexture>,
    pub country_border: Option<Gd<ImageTexture>>,
    pub province_border: Option<Gd<ImageTexture>>,
}

/// 欧陆地形着色用的三张图：季节色、图集、地形序号。
pub fn load(game_directory: &str) -> Result<TerrainTextures, String> {
    let root = Path::new(game_directory);
    let color = texture_from_dds(&root.join("map/terrain/colormap_summer.dds"), true)?;
    let atlas = texture_from_dds(&root.join("map/terrain/atlas0.dds"), true)?;
    let indices = index_texture(&root.join("map/terrain.bmp"))?;
    // 水面着色：水色铺满海面，海底贴图按地图尺寸重复。
    let water_color = texture_from_dds(&root.join("map/terrain/colormap_water.dds"), true)?;
    let water_detail = texture_from_dds(&root.join("map/terrain/underwater_terrain.dds"), true)?;
    // 政治地图的国界和省界。缺了不影响地形。
    let country_border = match texture_from_dds(&root.join("map/terrain/border0.dds"), true) {
        Ok(texture) => Some(texture),
        Err(error) => {
            godot_print!("国界纹理未载入：{error}");
            None
        }
    };
    let province_border = match texture_from_dds(&root.join("map/terrain/border1.dds"), true) {
        Ok(texture) => Some(texture),
        Err(error) => {
            godot_print!("省界纹理未载入：{error}");
            None
        }
    };
    Ok(TerrainTextures {
        color,
        atlas,
        indices,
        water_color,
        water_detail,
        country_border,
        province_border,
    })
}

fn texture_from_dds(path: &Path, mipmaps: bool) -> Result<Gd<ImageTexture>, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}：{error}", path.display()))?;
    let (width, height, pixels) = decode_dds(&bytes)?;
    image_texture(width, height, &pixels, mipmaps)
        .ok_or_else(|| format!("无法创建纹理 {}", path.display()))
}

fn index_texture(path: &Path) -> Result<Gd<ImageTexture>, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}：{error}", path.display()))?;
    let (width, height, indices) = augustus_eu4::map::palette_indices(&bytes)
        .map_err(|error| format!("{}：{error}", path.display()))?;
    let mut pixels = Vec::with_capacity(indices.len() * 4);
    for index in indices {
        pixels.extend([index, 0, 0, 255]);
    }
    image_texture(width, height, &pixels, false)
        .ok_or_else(|| format!("无法创建地形序号纹理 {}", path.display()))
}

fn image_texture(
    width: u32,
    height: u32,
    pixels: &[u8],
    mipmaps: bool,
) -> Option<Gd<ImageTexture>> {
    let (Ok(width), Ok(height)) = (i32::try_from(width), i32::try_from(height)) else {
        return None;
    };
    let bytes = PackedByteArray::from(pixels);
    let mut image = Image::create_from_data(width, height, false, Format::RGBA8, &bytes)?;
    if mipmaps {
        let _ = image.generate_mipmaps();
    }
    ImageTexture::create_from_image(&image)
}

fn decode_dds(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let image = augustus_eu4::assets::decode_dds(bytes).map_err(|error| error.to_string())?;
    Ok((image.width, image.height, image.rgba8))
}

#[cfg(test)]
mod tests {
    use super::decode_dds;

    #[test]
    fn dxt1_solid_white_block() {
        let mut bytes = vec![0; 128 + 8];
        bytes[0..4].copy_from_slice(b"DDS ");
        bytes[12..16].copy_from_slice(&4u32.to_le_bytes());
        bytes[16..20].copy_from_slice(&4u32.to_le_bytes());
        bytes[84..88].copy_from_slice(b"DXT1");
        bytes[128..130].copy_from_slice(&0xffffu16.to_le_bytes());
        let (_width, _height, pixels) = decode_dds(&bytes).expect("解码");
        assert_eq!(&pixels[0..4], &[255, 255, 255, 255]);
    }
}
