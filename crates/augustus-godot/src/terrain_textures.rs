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
    atlas: Pixels,
    indices: Pixels,
    water_color: Pixels,
    water_detail: Pixels,
    country_border: Option<Pixels>,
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
    atlas_normal: Pixels,
    water_noise: Option<Pixels>,
    foam: Option<Pixels>,
    rivers: Option<Pixels>,
    forest: Pixels,
    seasons: Vec<(augustus_eu4::map::seasons::Season, Option<Pixels>)>,
    border_tint: Option<Pixels>,
    clouds: Option<Pixels>,
    river_bed: Option<Pixels>,
    river_surface: Option<Pixels>,
    river_normal: Option<Pixels>,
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
        std::thread::scope(|scope| {
            let land = scope.spawn(|| {
                Ok::<_, String>((dds(root, "colormap_summer.dds")?, dds(root, "atlas0.dds")?))
            });
            let water = scope.spawn(|| {
                Ok::<_, String>((
                    dds(root, "colormap_water.dds")?,
                    dds(root, "underwater_terrain.dds")?,
                    dds(root, "border7.dds").ok(),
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
            let indices = Pixels::from(layers.terrain);
            let details = SurfaceImages::read(
                root,
                dimensions,
                &indices,
                political,
                world,
                layers.trees.into(),
                || rivers.join().expect("river layer worker"),
            );
            let (color, atlas) = land.join().map_err(|_| "陆地纹理解码线程意外退出")??;
            let (water_color, water_detail, country_border, province_border) =
                water.join().map_err(|_| "水面纹理解码线程意外退出")??;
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
            atlas: self.atlas.upload(true)?,
            indices: self.indices.upload(false)?,
            water_color: self.water_color.upload(true)?,
            water_detail: self.water_detail.upload(true)?,
            country_border: self
                .country_border
                .and_then(|image| image.upload(true).ok()),
            province_border: self
                .province_border
                .and_then(|image| image.upload(true).ok()),
            details,
        })
    }
}

impl SurfaceImages {
    fn read(
        root: &Path,
        dimensions: (u32, u32),
        terrain: &Pixels,
        political: &[u8],
        world: &OpeningWorld,
        forest: Pixels,
        rivers: impl FnOnce() -> Option<Pixels>,
    ) -> Result<Self, String> {
        let map = world.map();
        let ids = map.province_ids();
        let height = read_indices(&root.join("map/heightmap.bmp"))?;
        if (height.width, height.height) != dimensions
            || (terrain.width, terrain.height) != dimensions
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
        let field = crate::border_field::bake(
            ids,
            political,
            dimensions.0 as usize,
            dimensions.1 as usize,
            map.province_areas(),
        )?;
        let normal_path = root.join("map/world_normal.bmp");
        let (width, height, bytes) = bitmap_rgb(&read(&normal_path)?)?;
        let climate = match std::fs::read(root.join("map/climate.txt")) {
            Ok(b) => augustus_eu4::map::seasons::winter(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(e) => return Err(e.to_string()),
        };
        let mut winter =
            vec![0u8; map.mapped_province_ids().last().copied().unwrap_or(0) as usize + 1];
        for (id, strength) in climate {
            if let Some(slot) = winter.get_mut(id as usize) {
                *slot = strength;
            }
        }
        let light_field = crate::relief_light::bake(dimensions, &layers, ids, &winter);
        let seasons = match std::fs::read(root.join("map/seasons.txt")) {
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
        };
        let rivers = rivers();
        let settlements = Settlements::read(
            root,
            world,
            &layers,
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
            height_coast: Pixels {
                width: dimensions.0,
                height: dimensions.1,
                channels: 4,
                bytes: layers,
            },
            world_normal: Pixels {
                width,
                height,
                channels: 3,
                bytes,
            },
            light_field: Pixels {
                width: dimensions.0.div_ceil(2),
                height: dimensions.1.div_ceil(2),
                channels: 4,
                bytes: light_field,
            },
            atlas_normal: dds(root, "atlas_normal0.dds")?,
            water_noise: dds(root, "fractal_noise.dds").ok(),
            foam: dds(root, "foam.dds").ok(),
            rivers,
            seasons,
            border_tint: dds(root, "border7data.dds").ok(),
            clouds: dds(root, "Fogofwar.dds").ok(),
            river_bed: dds(root, "Riverbottom_Diffuse.dds").ok(),
            river_surface: dds(root, "RiverSurface_diffuse.dds").ok(),
            river_normal: dds(root, "RiverSurface_normal.dds").ok(),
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
        layers.set("atlas_normal", &self.atlas_normal.upload(true)?);
        for (name, image, mipmaps) in [
            ("water_noise", self.water_noise, true),
            ("foam", self.foam, true),
            ("rivers", self.rivers, true),
            ("river_bed", self.river_bed, true),
            ("river_surface", self.river_surface, true),
            ("river_normal", self.river_normal, true),
            ("border_tint", self.border_tint, true),
            ("clouds", self.clouds, true),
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
