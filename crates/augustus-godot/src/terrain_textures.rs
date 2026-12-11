// SPDX-License-Identifier: GPL-3.0-only

//! 在工作线程从 EU4 安装目录读取地表图层，在 Godot 主线程上传。

use augustus_eu4::{
    map::{graphics::GraphicsDefines, settlements::Settlements},
    world::OpeningWorld,
};
use std::path::Path;

use augustus_eu4::{
    assets::decode_dds_bytes,
    content::ContentStack,
    interface::fx::{FxLoadError, FxSource, translate_expression},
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
    terrain_lighting: Option<String>,
    terrain_light_direction: [f32; 3],
    rivers: Option<Pixels>,
    river_source: Option<RiverSource>,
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

/// 将已读取的原版定义交给地图、地名和小地图的绘制者。
pub fn graphics_parameters(graphics: &GraphicsDefines) -> VarDictionary {
    let [x, y, z] = graphics.shadow_direction;
    let mut colors = PackedColorArray::new();
    colors.push(Color::TRANSPARENT_BLACK);
    for [r, g, b] in graphics.minimap_units {
        colors.push(Color::from_rgb(
            f32::from(r) / 255.,
            f32::from(g) / 255.,
            f32::from(b) / 255.,
        ));
    }
    let mut result = VarDictionary::new();
    result.set("shadow_direction", Vector3::new(x, y, z));
    result.set("minimap_unit_colors", &colors);
    result.set("minimap_unit_blend", graphics.minimap_unit_blend);
    result.set("province_name_distance", graphics.province_name_distance);
    result.set("detailed_cutoff", graphics.detailed_cutoff);
    result.set("refraction_cutoff", graphics.refraction_cutoff);
    result.set("arrow_speed", graphics.arrow_speed);
    let [r, g, b, a] = graphics.selection_border_color;
    result.set("selection_border_color", Vector4::new(r, g, b, a));
    result
}

/// 返回 border.shader 的选中笔带函数；安装目录没有该文件时沿用内置笔带。
pub fn selection_border_source(content: &ContentStack) -> Result<Option<String>, String> {
    const BORDER_FX: &str = "gfx/FX/border.shader";
    match FxSource::load(content, BORDER_FX) {
        Ok(source) => source
            .selection_border()
            .map(Some)
            .ok_or_else(|| "border 的选中笔带超出已接入的表达式".into()),
        Err(FxLoadError::Missing(path)) if path == Path::new(BORDER_FX) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// 从原版 terrain 效果的包含链取得战争迷雾透光函数，绑定项目已有的云图和视野输入。
pub fn war_fog_source(content: &ContentStack) -> Result<Option<String>, String> {
    const MAP_FX: &str = "gfx/FX/pdxmap.shader";
    let source = match FxSource::load(content, MAP_FX) {
        Ok(source) => source,
        Err(FxLoadError::Missing(path)) if path == Path::new(MAP_FX) => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if !source
        .effect("terrain")
        .and_then(|effect| effect.pixel)
        .is_some_and(|pixel| pixel.contains("ApplyDistanceFog"))
    {
        return Err("pdxmap 的 terrain 效果没有调用原版迷雾函数".into());
    }
    source
        .shared_code()
        .find_map(translate_war_fog)
        .map(|mut fog| {
            if let Some(occupation) = source.occupation_color() {
                fog.push_str(&occupation);
            }
            Some(fog)
        })
        .ok_or_else(|| "standardfuncsgfx.fxh 的 GetFoW 超出已接入的标量表达式".into())
}

// shortcut: 地图视野及采样坐标仍由项目提供；原版 GetFoW 的标量透光运算由共享 FX 转译。
fn translate_war_fog(code: &str) -> Option<String> {
    let (_, function) = code.split_once("float GetFoW(")?;
    let (body, _) = function.split_once('{')?.1.split_once('}')?;
    let statements = body
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    let mut phase = None;
    let mut shade = None;
    let mut output = None;
    for statement in statements.split(';').map(str::trim) {
        if let Some(expression) = statement.strip_prefix("return ") {
            output = translate_expression(
                expression,
                &[
                    ("vShade", "shade"),
                    ("vIsFow", "visible_amount"),
                    ("vFoWOpacity_Time.x", "opacity"),
                ],
            );
        } else if let Some((left, expression)) = statement.split_once('=') {
            match left.trim() {
                "vFoWDiffuse" => {
                    phase = translate_expression(
                        expression,
                        &[("vFoWDiffuse", "cloud"), ("vFoWOpacity_Time.y", "clock")],
                    )
                }
                "float vShade" => {
                    shade = translate_expression(expression, &[("vFoWDiffuse", "cloud_phase")])
                }
                _ => {}
            }
        }
    }
    Some(format!(
        "float eu4_fog_transmission(float cloud, float clock, float visible_amount, float opacity) {{\n\tfloat cloud_phase = {};\n\tfloat shade = {};\n\treturn {};\n}}\n",
        phase?, shade?, output?
    ))
}

/// 从原版水面与水下地形入口取得颜色函数，缺失的入口保留内置材质。
pub fn water_reflection(content: &ContentStack) -> Vec<(&'static str, String)> {
    const WATER_FX: &str = "gfx/FX/pdxwater.shader";
    let source = match FxSource::load(content, "gfx/FX/pdxwater.lua") {
        Ok(source) => source,
        Err(FxLoadError::Missing(path)) if path == Path::new(WATER_FX) => return Vec::new(),
        Err(error) => {
            godot_warn!("水面使用内置反射材质：{error}");
            return Vec::new();
        }
    };
    let mut programs: Vec<_> = [
        ("water", "sea_reflection_source"),
        ("PdxLake", "lake_reflection_source"),
    ]
    .into_iter()
    .filter_map(|(effect, key)| match source.water_reflection(effect) {
        Some(code) => Some((key, code)),
        None => {
            godot_warn!("水面 {effect} 入口缺少可翻译的反射表达式，使用内置反射");
            None
        }
    })
    .collect();
    for (effect, key) in [
        ("water", "sea_surface_source"),
        ("PdxLake", "lake_surface_source"),
    ] {
        if let Some(code) = source.water_surface(effect) {
            programs.push((key, code));
        }
    }
    if let Ok(terrain) = FxSource::load(content, "gfx/FX/pdxmap.shader")
        && let Some(code) = terrain.underwater_color()
    {
        programs.push(("underwater_color_source", code));
    }
    if let Ok(border) = FxSource::load(content, "gfx/FX/border.lua")
        && let Some(code) = border.water_foam()
    {
        programs.push(("water_foam_source", code));
    }
    programs
}

fn terrain_lighting_source(content: &ContentStack) -> Result<Option<String>, String> {
    const MAP_FX: &str = "gfx/FX/pdxmap.shader";
    match FxSource::load(content, MAP_FX) {
        Ok(source) => source
            .terrain_lighting()
            .map(Some)
            .ok_or_else(|| "pdxmap 的地表图集或光照超出已接入的表达式".into()),
        Err(FxLoadError::Missing(path)) if path == Path::new(MAP_FX) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// 原版河流颜色入口及该入口使用的河床法线和入射光。
struct RiverSource {
    color: String,
    bed_normal: Pixels,
    incoming: [f32; 3],
}

impl RiverSource {
    fn read(content: &ContentStack, graphics: &GraphicsDefines) -> Result<Option<Self>, String> {
        const RIVER_FX: &str = "gfx/FX/river.shader";
        let source = match FxSource::load(content, RIVER_FX) {
            Ok(source) => source,
            Err(FxLoadError::Missing(path)) if path == Path::new(RIVER_FX) => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let color = source
            .river_color()
            .ok_or("river 效果缺少可翻译的河流颜色或光照表达式")?;
        let file = content
            .read("map/terrain/River_normal.bmp")
            .map_err(|error| error.to_string())?;
        let (width, height, bytes) = bitmap_rgb(&file.bytes)?;
        Ok(Some(Self {
            color,
            bed_normal: Pixels {
                width,
                height,
                channels: 3,
                bytes,
            },
            incoming: graphics.water_light_direction,
        }))
    }
}

/// 将地图的湖泊省份按省份编号存入 256 像素宽的 R8 查找图。
pub fn lake_lookup(world: &OpeningWorld) -> Option<Gd<ImageTexture>> {
    let provinces = world.state().provinces();
    let height = i32::try_from(provinces.last_key_value()?.0 / 256 + 1).ok()?;
    let mut mask = vec![0u8; height as usize * 256];
    for (&id, province) in provinces {
        if province.kind == augustus_core::ProvinceKind::Lake {
            mask[id as usize] = 255;
        }
    }
    Pixels {
        width: 256,
        height: height as u32,
        channels: 1,
        bytes: mask,
    }
    .upload(false)
    .ok()
}

impl TerrainImages {
    /// 解码与指定地图尺寸一致的地表；新增图层缺失时保留基础地形。
    pub fn read(
        root: &Path,
        content: &ContentStack,
        world: &OpeningWorld,
        political: &[u8],
        layers: TerrainLayers,
        graphics: &GraphicsDefines,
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
            let mut surface = SurfaceImages::read(
                root,
                height,
                political,
                world,
                layers.trees.into(),
                rivers,
                graphics,
            )?;
            match terrain_lighting_source(content) {
                Ok(source) => surface.terrain_lighting = source,
                Err(error) => godot_warn!("地表使用内置光照：{error}"),
            }
            if surface.rivers.is_some() {
                match RiverSource::read(content, graphics) {
                    Ok(source) => surface.river_source = source,
                    Err(error) => godot_warn!("河流使用内置材质：{error}"),
                }
            }
            Ok(surface)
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
    water_noise: Option<Vec<u8>>,
    ice_diffuse: Option<Pixels>,
    ice_normal: Option<Pixels>,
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
            water_noise: read(&root.join("map/terrain/fractal_noise.tga")).ok(),
            ice_diffuse: dds(root, "ice.dds").ok(),
            ice_normal: dds(root, "ice_normal.dds").ok(),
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
    graphics: &'a GraphicsDefines,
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
            Ok(b) => augustus_eu4::map::seasons::winter(&b, self.graphics.winter)?,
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
            bytes: crate::relief_light::bake(
                dimensions,
                &self.height.bytes,
                self.ids,
                &winter,
                self.graphics.shadow_direction,
            ),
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
        graphics: &GraphicsDefines,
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
            graphics,
        }
        .read()?;
        let settlements = Settlements::read(
            root,
            world,
            &height.bytes,
            rivers.as_ref().map(|r| r.bytes.as_slice()),
        );
        let [east, south, up] = graphics.water_light_direction;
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
            terrain_lighting: None,
            terrain_light_direction: [east, up, -south],
            extra,
            rivers,
            river_source: None,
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
        if let Some(code) = self.terrain_lighting {
            let [x, y, z] = self.terrain_light_direction;
            layers.set("terrain_lighting_source", code.as_str());
            layers.set(
                "terrain_light_direction",
                Vector3::new(x, y, z).normalized(),
            );
        }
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
        if let Some(bytes) = self.extra.water_noise {
            let mut image = Image::new_gd();
            if image.load_tga_from_buffer(&PackedByteArray::from(bytes.as_slice()))
                == godot::global::Error::OK
            {
                let _ = image.generate_mipmaps();
                if let Ok(texture) = texture_from_image(&image) {
                    layers.set("water_noise", &texture);
                }
            }
        }
        for (name, image, mipmaps) in [
            ("foam", self.extra.foam, true),
            ("ice_diffuse", self.extra.ice_diffuse, true),
            ("ice_normal", self.extra.ice_normal, true),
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
        if let Some(source) = self.river_source {
            match source.bed_normal.upload(true) {
                Ok(texture) => {
                    let [x, y, z] = source.incoming;
                    layers.set("river_color_source", source.color.as_str());
                    layers.set("river_bed_normal", &texture);
                    layers.set("river_light_direction", Vector3::new(x, y, z).normalized());
                }
                Err(error) => godot_warn!("河流使用内置材质：{error}"),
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
