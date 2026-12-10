// SPDX-License-Identifier: GPL-3.0-only

//! 在工作线程从 EU4 安装目录读取地表图层，在 Godot 主线程上传。

use augustus_eu4::{map::settlements::Settlements, world::OpeningWorld};
use std::path::Path;

use augustus_eu4::{
    assets::decode_dds_bytes,
    map::{IndexedBitmap, bitmap_rgb, palette_indices},
    world::TerrainLayers,
};
use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

const ATLAS_DIFFUSE: &str = "atlas0.dds";
const ATLAS_NORMAL: &str = "atlas_normal0.dds";
// 原版 5 是普通双岸国界，7 是替代颜色时使用的齿形变体。
const COUNTRY_BORDER: &str = "border5.dds";
const COUNTRY_BORDER_DATA: &str = "border5data.dds";

pub struct TerrainTextures {
    pub color: Gd<ImageTexture>,
    pub atlas: Gd<ImageTexture>,
    pub indices: Gd<ImageTexture>,
    pub water_color: Gd<ImageTexture>,
    pub water_detail: Gd<ImageTexture>,
    pub country_border: Option<Gd<ImageTexture>>,
    pub province_border: Option<Gd<ImageTexture>>,
    pub details: Option<SurfaceTextures>,
}

pub struct TerrainImages {
    color: Pixels,
    atlas: Vec<u8>,
    indices: Pixels,
    water_color: Pixels,
    water_detail: Pixels,
    country_border: Option<Vec<u8>>,
    province_border: Option<Pixels>,
    details: Result<SurfaceImages, String>,
}

struct SurfaceImages {
    settlements: Result<Settlements, augustus_eu4::Error>,
    border_lines: Pixels,
    border_segments: Pixels,
    border_links: Pixels,
    height_coast: Pixels,
    world_normal: Pixels,
    light_field: Pixels,
    rivers: Option<Pixels>,
    forest: Pixels,
    seasons: SeasonImages,
    extra: ExtraImages,
}

pub struct SurfaceTextures {
    pub(crate) settlements: Settlements,
    layers: VarDictionary,
    pub(crate) landscape_images: VarDictionary,
}

impl SurfaceTextures {
    /// 返回以着色器参数名为键的已上传纹理。
    pub fn shader_parameters(&self) -> VarDictionary {
        self.layers.clone()
    }
}

impl TerrainImages {
    /// 解码与指定地图尺寸一致的地表；新增图层缺失时保留基础地形。
    pub fn read(
        root: &Path,
        world: &OpeningWorld,
        political: &[u8],
        layers: TerrainLayers,
    ) -> Result<Self, String> {
        let summary = world.map().summary();
        let dimensions = (summary.width, summary.height);
        let indices = Pixels::from(layers.terrain);
        // 先同时准备高度层、河流和基础贴图，再把线程交给增强地表。
        let (land, water, rivers, height) = std::thread::scope(|scope| {
            let land = scope.spawn(|| {
                Ok::<_, String>((
                    dds(root, "colormap_summer.dds")?,
                    read(&root.join("map/terrain").join(ATLAS_DIFFUSE))?,
                ))
            });
            let water = scope.spawn(|| {
                Ok::<_, String>((
                    dds(root, "colormap_water.dds")?,
                    dds(root, "underwater_terrain.dds")?,
                    read(&root.join("map/terrain").join(COUNTRY_BORDER)).ok(),
                    dds(root, "border1.dds").ok(),
                ))
            });
            let rivers = scope.spawn(|| {
                layers.rivers.map(Pixels::from).map(|image| Pixels {
                    bytes: crate::river_field::bake(
                        &image.bytes,
                        image.width as usize,
                        image.height as usize,
                    ),
                    channels: 4,
                    ..image
                })
            });
            let height = read_height(root, dimensions, &indices, political);
            (
                land.join().map_err(|_| "陆地纹理解码线程意外退出"),
                water.join().map_err(|_| "水面纹理解码线程意外退出"),
                rivers.join().expect("river layer worker"),
                height,
            )
        });
        let (color, atlas) = land??;
        let (water_color, water_detail, country_border, province_border) = water??;
        let details = height.and_then(|height| {
            SurfaceImages::read(root, height, political, world, layers.trees.into(), rivers)
        });
        Ok(Self {
            color,
            atlas,
            indices,
            water_color,
            water_detail,
            country_border,
            province_border,
            details,
        })
    }

    /// 在渲染线程创建资源。基础地表失败时返回原因，新增图层则独立回退。
    pub fn upload(self) -> Result<TerrainTextures, String> {
        let details = match self.details.and_then(SurfaceImages::upload) {
            Ok(surface) => Some(surface),
            Err(error) => {
                godot_print!("增强地表未载入：{error}");
                None
            }
        };
        Ok(TerrainTextures {
            color: self.color.upload(true)?,
            atlas: upload_atlas(ATLAS_DIFFUSE, &self.atlas)?,
            indices: self.indices.upload(false)?,
            water_color: self.water_color.upload(true)?,
            water_detail: self.water_detail.upload(true)?,
            country_border: self
                .country_border
                .and_then(|bytes| upload_atlas(COUNTRY_BORDER, &bytes).ok()),
            province_border: self
                .province_border
                .and_then(|image| image.upload(true).ok()),
            details,
        })
    }
}

fn read_height(
    root: &Path,
    dimensions: (u32, u32),
    terrain: &Pixels,
    political: &[u8],
) -> Result<Pixels, String> {
    let height = read_indices(&root.join("map/heightmap.bmp"))?;
    if (height.width, height.height) != dimensions || (terrain.width, terrain.height) != dimensions
    {
        return Err("高度图、材质图与省份地图尺寸不同".to_owned());
    }
    let mut layers: Vec<u8> = height
        .bytes
        .into_iter()
        .zip(&terrain.bytes)
        .zip(political.chunks_exact(4))
        .flat_map(|((elevation, &tile), province)| {
            [
                elevation,
                u8::from(province[3] == 0) * 255,
                u8::from(tile == 16) * 255,
                if province[3] == 0 {
                    elevation.max(94)
                } else {
                    elevation
                },
            ]
        })
        .collect();
    let lakes = root.join("map/lakes");
    if lakes.is_dir() {
        let mut files = std::fs::read_dir(&lakes)
            .map_err(|e| e.to_string())?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        files.sort();
        for path in files {
            if path.extension().is_some_and(|ext| ext == "txt") {
                augustus_eu4::map::apply_lake_levels(
                    &read(&path)?,
                    dimensions.0 as usize,
                    &mut layers,
                )?;
            }
        }
    }
    Ok(Pixels {
        width: dimensions.0,
        height: dimensions.1,
        channels: 4,
        bytes: layers,
    })
}

type SeasonImages = Vec<(augustus_eu4::map::seasons::Season, Option<Pixels>)>;

#[derive(Debug, PartialEq)]
struct ExtraImages {
    atlas_normal: Vec<u8>,
    occupation_mask: Option<Vec<u8>>,
    water_noise: Option<Pixels>,
    foam: Option<Pixels>,
    border_tint: Option<Vec<u8>>,
    clouds: Option<Pixels>,
    fog_paper: Option<Pixels>,
    river_bed: Option<Pixels>,
    river_surface: Option<Pixels>,
    river_normal: Option<Pixels>,
}

impl ExtraImages {
    fn read(root: &Path) -> Result<Self, String> {
        Ok(Self {
            atlas_normal: read(&root.join("map/terrain").join(ATLAS_NORMAL))?,
            occupation_mask: read(&root.join("map/terrain/occupation.dds")).ok(),
            water_noise: dds(root, "fractal_noise.dds").ok(),
            foam: dds(root, "foam.dds").ok(),
            border_tint: read(&root.join("map/terrain").join(COUNTRY_BORDER_DATA)).ok(),
            clouds: dds(root, "Fogofwar.dds").ok(),
            fog_paper: dds(root, "map_overlay_tile.dds").ok(),
            river_bed: dds(root, "Riverbottom_Diffuse.dds").ok(),
            river_surface: dds(root, "RiverSurface_diffuse.dds").ok(),
            river_normal: dds(root, "RiverSurface_normal.dds").ok(),
        })
    }
}

struct SurfaceInput<'a> {
    root: &'a Path,
    height: &'a Pixels,
    ids: &'a [u32],
    political: &'a [u8],
    areas: &'a std::collections::BTreeMap<u32, u32>,
    max_mapped_id: u32,
}

struct BakedSurface {
    borders: crate::border_field::Field,
    world_normal: Pixels,
    light_field: Pixels,
    seasons: SeasonImages,
    extra: ExtraImages,
}

impl SurfaceInput<'_> {
    fn read(&self) -> Result<BakedSurface, String> {
        std::thread::scope(|scope| {
            let borders = scope.spawn(|| self.bake_borders());
            let lighting = scope.spawn(|| self.bake_lighting());
            let seasons = scope.spawn(|| self.read_seasons());
            let world_normal = self.read_normal();
            let extra = ExtraImages::read(self.root);
            Ok(BakedSurface {
                borders: borders.join().expect("border field worker")?,
                world_normal: world_normal?,
                light_field: lighting.join().expect("relief light worker")?,
                seasons: seasons.join().expect("season images worker")?,
                extra: extra?,
            })
        })
    }

    fn bake_borders(&self) -> Result<crate::border_field::Field, String> {
        crate::border_field::bake(
            self.ids,
            self.political,
            self.height.width as usize,
            self.height.height as usize,
            self.areas,
        )
    }

    fn read_normal(&self) -> Result<Pixels, String> {
        let (width, height, bytes) = bitmap_rgb(&read(&self.root.join("map/world_normal.bmp"))?)?;
        Ok(Pixels {
            width,
            height,
            channels: 3,
            bytes,
        })
    }

    fn bake_lighting(&self) -> Result<Pixels, String> {
        let root = self.root;
        let climate = match std::fs::read(root.join("map/climate.txt")) {
            Ok(b) => augustus_eu4::map::seasons::winter(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(e) => return Err(e.to_string()),
        };
        let mut winter = vec![0u8; self.max_mapped_id as usize + 1];
        for (id, strength) in climate {
            if let Some(slot) = winter.get_mut(id as usize) {
                *slot = strength;
            }
        }
        let dimensions = (self.height.width, self.height.height);
        Ok(Pixels {
            width: dimensions.0.div_ceil(2),
            height: dimensions.1.div_ceil(2),
            channels: 4,
            bytes: crate::relief_light::bake(dimensions, &self.height.bytes, self.ids, &winter),
        })
    }

    fn read_seasons(&self) -> Result<SeasonImages, String> {
        let root = self.root;
        Ok(match std::fs::read(root.join("map/seasons.txt")) {
            Ok(bytes) => augustus_eu4::map::seasons::palette(&bytes)?
                .into_iter()
                .map(|s| {
                    let image = match s.name.as_str() {
                        "autumn" | "winter" | "spring" => {
                            dds(root, &format!("colormap_{}.dds", s.name)).ok()
                        }
                        _ => None,
                    };
                    (s, image)
                })
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.to_string()),
        })
    }
}

impl SurfaceImages {
    fn read(
        root: &Path,
        height: Pixels,
        political: &[u8],
        world: &OpeningWorld,
        forest: Pixels,
        rivers: Option<Pixels>,
    ) -> Result<Self, String> {
        let map = world.map();
        let dimensions = (height.width, height.height);
        let BakedSurface {
            borders: field,
            world_normal,
            light_field,
            seasons,
            extra,
        } = SurfaceInput {
            root,
            height: &height,
            ids: map.province_ids(),
            political,
            areas: map.province_areas(),
            max_mapped_id: map.mapped_province_ids().last().copied().unwrap_or(0),
        }
        .read()?;
        let settlements = Settlements::read(
            root,
            world,
            &height.bytes,
            rivers.as_ref().map(|r| r.bytes.as_slice()),
        );
        Ok(Self {
            settlements,
            border_lines: Pixels {
                width: dimensions.0.div_ceil(4),
                height: dimensions.1.div_ceil(4),
                channels: 4,
                bytes: field.grid,
            },
            border_links: Pixels {
                width: 1024,
                height: (field.links.len() / 4096) as u32,
                channels: 4,
                bytes: field.links,
            },
            border_segments: Pixels {
                width: 1024,
                height: (field.segments.len() / 16384) as u32,
                channels: 16,
                bytes: field.segments,
            },
            height_coast: height,
            world_normal,
            light_field,
            extra,
            rivers,
            seasons,
            forest,
        })
    }

    fn upload(self) -> Result<SurfaceTextures, String> {
        let mut layers = VarDictionary::new();
        layers.set("border_lines", &self.border_lines.upload(false)?);
        layers.set("border_links", &self.border_links.upload(false)?);
        layers.set("border_segments", &self.border_segments.upload(false)?);
        let mut landscape_images = VarDictionary::new();
        let height = self.height_coast.into_image(true)?;
        layers.set("height_coast", &texture_from_image(&height)?);
        landscape_images.set("height_coast", &height);
        if let Ok(forest) = self.forest.into_image(false) {
            landscape_images.set("forest", &forest);
        }
        layers.set("light_field", &self.light_field.upload(true)?);
        layers.set("world_normal", &self.world_normal.upload(true)?);
        layers.set(
            "atlas_normal",
            &upload_atlas(ATLAS_NORMAL, &self.extra.atlas_normal)?,
        );
        if let Some(texture) = self
            .extra
            .occupation_mask
            .and_then(|bytes| upload_atlas("occupation.dds", &bytes).ok())
        {
            layers.set("occupation_mask", &texture);
        }
        if let Some(texture) = self
            .extra
            .border_tint
            .and_then(|bytes| upload_atlas(COUNTRY_BORDER_DATA, &bytes).ok())
        {
            layers.set("border_tint", &texture);
        }
        for (name, image, mipmaps) in [
            ("water_noise", self.extra.water_noise, true),
            ("foam", self.extra.foam, true),
            ("rivers", self.rivers, true),
            ("river_bed", self.extra.river_bed, true),
            ("river_surface", self.extra.river_surface, true),
            ("river_normal", self.extra.river_normal, true),
            ("clouds", self.extra.clouds, true),
            ("fog_paper", self.extra.fog_paper, true),
        ] {
            if let Some(texture) = image.and_then(|image| image.upload(mipmaps).ok()) {
                layers.set(name, &texture);
            }
        }
        let mut seasons = VarDictionary::new();
        for (s, pixels) in self.seasons {
            let mut entry = VarDictionary::new();
            entry.set("start", s.start.as_str());
            entry.set("end", s.end.as_str());
            for (i, zone) in ["south", "center", "north"].into_iter().enumerate() {
                let vector = |[x, y, z]: [f32; 3]| Vector3::new(x, y, z);
                entry.set(format!("hsv_{zone}").as_str(), vector(s.hsv[i]));
                entry.set(format!("balance_{zone}").as_str(), vector(s.balance[i]));
            }
            if let Some(image) = pixels {
                entry.set("texture", &image.upload(true)?);
            }
            seasons.set(s.name.as_str(), &entry);
        }
        layers.set("seasons", &seasons);
        Ok(SurfaceTextures {
            settlements: self.settlements.unwrap_or_else(|e| {
                godot_warn!("省份模型数据未载入：{e}");
                Default::default()
            }),
            layers,
            landscape_images,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Pixels {
    width: u32,
    height: u32,
    channels: u8,
    bytes: Vec<u8>,
}

impl From<IndexedBitmap> for Pixels {
    fn from(image: IndexedBitmap) -> Self {
        Self {
            width: image.width,
            height: image.height,
            channels: 1,
            bytes: image.indices,
        }
    }
}

fn texture_from_image(image: &Gd<Image>) -> Result<Gd<ImageTexture>, String> {
    ImageTexture::create_from_image(image).ok_or_else(|| "无法上传地图纹理".to_owned())
}

fn upload_atlas(file: &str, bytes: &[u8]) -> Result<Gd<ImageTexture>, String> {
    // 原版图集自带各观察距离的纹理，直接上传其 mip 层级。
    let mut image = Image::new_gd();
    let result = image.load_dds_from_buffer(&PackedByteArray::from(bytes));
    if result != godot::global::Error::OK {
        return Err(format!("无法读取地表图集 {file}：{result:?}"));
    }
    texture_from_image(&image)
}

impl Pixels {
    fn upload(self, mipmaps: bool) -> Result<Gd<ImageTexture>, String> {
        texture_from_image(&self.into_image(mipmaps)?)
    }

    fn into_image(self, mipmaps: bool) -> Result<Gd<Image>, String> {
        let width = i32::try_from(self.width).map_err(|_| "图像宽度超出范围")?;
        let height = i32::try_from(self.height).map_err(|_| "图像高度超出范围")?;
        let format = match self.channels {
            1 => Format::R8,
            3 => Format::RGB8,
            16 => Format::RGBAF,
            _ => Format::RGBA8,
        };
        let bytes = PackedByteArray::from(self.bytes.as_slice());
        let mut image = Image::create_from_data(width, height, false, format, &bytes)
            .ok_or("无法创建地图图像")?;
        if mipmaps {
            let _ = image.generate_mipmaps();
        }
        Ok(image)
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| format!("{}：{error}", path.display()))
}

fn read_indices(path: &Path) -> Result<Pixels, String> {
    let (width, height, bytes) =
        palette_indices(&read(path)?).map_err(|error| format!("{}：{error}", path.display()))?;
    Ok(Pixels {
        width,
        height,
        channels: 1,
        bytes,
    })
}

fn dds(root: &Path, file: &str) -> Result<Pixels, String> {
    let path = root.join("map/terrain").join(file);
    let image = decode_dds_bytes(&path, &read(&path)?).map_err(|error| error.to_string())?;
    Ok(Pixels {
        width: image.width,
        height: image.height,
        channels: 4,
        bytes: image.rgba8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, fs};

    #[test]
    fn parallel_surface_matches_serial_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let terrain = root.join("map/terrain");
        fs::create_dir_all(&terrain).unwrap();
        fs::write(root.join("map/climate.txt"), "severe_winter = { 2 }").unwrap();
        fs::write(
            root.join("map/seasons.txt"),
            "winter = { start_date = 11.1 end_date = 2.28 } summer = { start_date = 6.1 end_date = 8.31 }",
        )
        .unwrap();

        // 1 × 1 BGR24 BMP with a padded row.
        let mut bmp = [0u8; 58];
        bmp[..2].copy_from_slice(b"BM");
        bmp[2..6].copy_from_slice(&58u32.to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&1u32.to_le_bytes());
        bmp[22..26].copy_from_slice(&1u32.to_le_bytes());
        bmp[26..30].copy_from_slice(&[1, 0, 24, 0]);
        bmp[54..58].copy_from_slice(&[201, 106, 34, 0]);
        fs::write(root.join("map/world_normal.bmp"), bmp).unwrap();

        let mut dds = [0u8; 136];
        dds[..4].copy_from_slice(b"DDS ");
        dds[12] = 4;
        dds[16] = 4;
        dds[84..88].copy_from_slice(b"DXT1");
        let mut atlas = dds.to_vec();
        atlas[28] = 3;
        atlas.extend_from_slice(&[0x55; 16]);
        fs::write(terrain.join(ATLAS_NORMAL), &atlas).unwrap();
        for (i, filename) in ["colormap_winter.dds", "fractal_noise.dds", "foam.dds"]
            .into_iter()
            .enumerate()
        {
            dds[128..130].copy_from_slice(&[255, 255 - i as u8 * 32]);
            fs::write(terrain.join(filename), dds).unwrap();
        }

        let ids: Vec<u32> = [1, 1, 1, 2, 2, 2, 0, 0].repeat(4);
        let political: Vec<u8> = ids
            .iter()
            .flat_map(|&id| [id as u8 * 80, 0, 0, u8::from(id != 0) * 255])
            .collect();
        let height = Pixels {
            width: 8,
            height: 4,
            channels: 4,
            bytes: ids
                .iter()
                .enumerate()
                .flat_map(|(i, &id)| {
                    let elevation = 94 + i as u8 * 3;
                    [elevation, u8::from(id == 0) * 255, 0, elevation]
                })
                .collect(),
        };
        let input = SurfaceInput {
            root,
            height: &height,
            ids: &ids,
            political: &political,
            areas: &BTreeMap::from([(1, 1), (2, 2)]),
            max_mapped_id: 2,
        };
        let serial_borders = input.bake_borders().unwrap();
        let serial_normal = input.read_normal().unwrap();
        let serial_light = input.bake_lighting().unwrap();
        let serial_seasons = input.read_seasons().unwrap();
        let serial_extra = ExtraImages::read(root).unwrap();
        let parallel = input.read().unwrap();
        assert_eq!(parallel.borders.grid, serial_borders.grid);
        assert_eq!(parallel.borders.links, serial_borders.links);
        assert_eq!(parallel.borders.segments, serial_borders.segments);
        assert_eq!(parallel.world_normal, serial_normal);
        assert_eq!(parallel.light_field, serial_light);
        assert_eq!(parallel.extra, serial_extra);
        assert_eq!(parallel.extra.atlas_normal, atlas);
        assert_eq!(parallel.seasons.len(), 2);
        assert!(parallel.seasons[0].1.is_some());
        assert!(parallel.seasons[1].1.is_none());
        for ((actual, pixels), (expected, serial_pixels)) in
            parallel.seasons.into_iter().zip(serial_seasons)
        {
            assert_eq!(actual.name, expected.name);
            assert_eq!(actual.start, expected.start);
            assert_eq!(actual.end, expected.end);
            assert_eq!(actual.hsv, expected.hsv);
            assert_eq!(actual.balance, expected.balance);
            assert_eq!(pixels, serial_pixels);
        }
    }
}
