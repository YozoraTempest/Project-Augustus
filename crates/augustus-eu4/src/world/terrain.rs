// SPDX-License-Identifier: GPL-3.0-only

//! 从地形定义和位图决定每个陆地省份的地形补给。海、湖和荒地不参与。

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use augustus_core::{Province, ProvinceKind};
use jomini::{Windows1252Encoding, text::ValueReader};

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    map::{
        ProvinceMap,
        indexed::{self, ClassifiedBitmap, IndexedBitmap},
    },
    script,
};

struct Category {
    name: String,
    supply_limit: u32,
    building_slots: i32,
    defence: u32,
    water: bool,
    inland_sea: bool,
    /// 该类别在地形段里出现过的最小调色板序号，树木改写用它打破平票。
    lowest_index: Option<u8>,
}

struct Tables {
    categories: Vec<Category>,
    index_category: [Option<u16>; 256],
    tree_category: [Option<u16>; 256],
    /// 省份首次出现的类别优先，值为地形类别索引。
    overrides: BTreeMap<u32, u16>,
}

struct MapPaths {
    terrain: PathBuf,
    rivers: PathBuf,
    definition: PathBuf,
    trees: PathBuf,
}

/// 开局规则已读过的三幅位图，交给渲染器消费。24 位河流图只有颜色，没有调色板序号。
pub struct TerrainLayers {
    pub(super) names: BTreeMap<u32, String>,
    pub(super) river_edges: BTreeSet<(u32, u32)>,
    pub(super) inland_seas: BTreeSet<u32>,
    pub terrain: IndexedBitmap,
    pub trees: IndexedBitmap,
    pub rivers: Option<IndexedBitmap>,
}

pub(super) fn apply(
    content: &ContentRoot,
    map: &ProvinceMap,
    provinces: &mut BTreeMap<u32, Province>,
) -> Result<TerrainLayers, Error> {
    let paths = map_paths(&content.read("map/default.map")?)?;
    let definition = content.read(&paths.definition)?;
    let tables = parse_tables(&definition)?;
    let terrain_file = content.read(&paths.terrain)?;
    let terrain = indexed::read_indexed(&terrain_file.bytes)
        .map_err(|error| Error::invalid(&terrain_file.path, error))?;
    let river_file = content.read(&paths.rivers)?;
    let rivers = indexed::read_classified(&river_file.bytes, is_river)
        .map_err(|error| Error::invalid(&river_file.path, error))?;
    let tree_file = content.read(&paths.trees)?;
    let trees = indexed::read_indexed(&tree_file.bytes)
        .map_err(|error| Error::invalid(&tree_file.path, error))?;
    let summary = map.summary();
    let names = assign(
        &tables,
        &TerrainMaps {
            terrain: &terrain,
            rivers: &rivers,
            trees: &trees,
            province_pixels: map.province_ids(),
            width: summary.width,
            height: summary.height,
            mapped: map.mapped_province_ids(),
            source: &definition.path,
        },
        provinces,
    )?;
    let river_edges = super::navigation::river_edges(map, provinces, &rivers);
    let inland_seas = inland_seas(&tables, &terrain, map, provinces);
    Ok(TerrainLayers {
        names,
        river_edges,
        inland_seas,
        terrain,
        trees,
        rivers: rivers.has_palette.then_some(rivers.image),
    })
}

fn inland_seas(
    tables: &Tables,
    terrain: &IndexedBitmap,
    map: &ProvinceMap,
    provinces: &BTreeMap<u32, Province>,
) -> BTreeSet<u32> {
    let mut votes: BTreeMap<_, BTreeMap<u16, usize>> = provinces
        .iter()
        .filter(|(_, p)| p.kind == ProvinceKind::Sea)
        .map(|(&id, _)| (id, BTreeMap::new()))
        .collect();
    let mut offset = 0;
    for run in map.province_ids().chunk_by(|a, b| a == b) {
        if let Some(votes) = votes.get_mut(&run[0])
            && !tables.overrides.contains_key(&run[0])
        {
            for &color in &terrain.indices[offset..offset + run.len()] {
                if let Some(ty) = tables.index_category[usize::from(color)]
                    && tables.categories[usize::from(ty)].water
                {
                    *votes.entry(ty).or_default() += 1;
                }
            }
        }
        offset += run.len();
    }
    votes
        .into_iter()
        .filter_map(|(id, votes)| {
            let ty = tables.overrides.get(&id).copied().or_else(|| {
                votes
                    .into_iter()
                    .max_by_key(|&(ty, count)| (count, std::cmp::Reverse(ty)))
                    .map(|(ty, _)| ty)
            })?;
            tables.categories[usize::from(ty)].inland_sea.then_some(id)
        })
        .collect()
}

struct TerrainMaps<'a> {
    terrain: &'a IndexedBitmap,
    rivers: &'a ClassifiedBitmap,
    trees: &'a IndexedBitmap,
    province_pixels: &'a [u32],
    width: u32,
    height: u32,
    mapped: &'a BTreeSet<u32>,
    source: &'a Path,
}

fn map_paths(file: &ContentFile) -> Result<MapPaths, Error> {
    let tape = script::parse(file)?;
    let mut terrain = None;
    let mut rivers = None;
    let mut definition = None;
    let mut trees = None;
    for (key, operator, value) in tape.windows1252_reader().fields() {
        let name = key.read_str();
        let slot = match name.as_ref() {
            "terrain" => &mut terrain,
            "rivers" => &mut rivers,
            "terrain_definition" => &mut definition,
            "tree_definition" => &mut trees,
            _ => continue,
        };
        script::equal(file, operator, &name)?;
        if slot.is_some() {
            return Err(Error::invalid(&file.path, format!("duplicate {name}")));
        }
        let filename = script::content_path(&value, file)?;
        if filename.is_empty() {
            return Err(Error::invalid(
                &file.path,
                format!("{name}: expected a filename"),
            ));
        }
        *slot = Some(PathBuf::from("map").join(filename));
    }
    let required = |value: Option<PathBuf>, name: &str| {
        value.ok_or_else(|| Error::invalid(&file.path, format!("missing {name}")))
    };
    Ok(MapPaths {
        terrain: required(terrain, "terrain")?,
        rivers: required(rivers, "rivers")?,
        definition: required(definition, "terrain_definition")?,
        trees: required(trees, "tree_definition")?,
    })
}

fn parse_tables(file: &ContentFile) -> Result<Tables, Error> {
    let tape = script::parse(file)?;
    let mut categories_object = None;
    let mut terrain_object = None;
    let mut tree_object = None;
    for (key, operator, value) in tape.windows1252_reader().fields() {
        let name = key.read_str();
        let slot = match name.as_ref() {
            "categories" => &mut categories_object,
            "terrain" => &mut terrain_object,
            "tree" => &mut tree_object,
            _ => continue,
        };
        script::equal(file, operator, &name)?;
        if slot.is_some() {
            return Err(Error::invalid(
                &file.path,
                format!("duplicate {name} section"),
            ));
        }
        *slot = Some(
            value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?,
        );
    }
    let categories_object = categories_object
        .ok_or_else(|| Error::invalid(&file.path, "missing categories section"))?;
    let terrain_object =
        terrain_object.ok_or_else(|| Error::invalid(&file.path, "missing terrain section"))?;
    let tree_object =
        tree_object.ok_or_else(|| Error::invalid(&file.path, "missing tree section"))?;

    let mut tables = Tables {
        categories: Vec::new(),
        index_category: [None; 256],
        tree_category: [None; 256],
        overrides: BTreeMap::new(),
    };
    let mut category_names = BTreeMap::new();
    for (key, operator, value) in categories_object.fields() {
        let name = key.read_str().into_owned();
        script::equal(file, operator, &name)?;
        if category_names.contains_key(&name) {
            return Err(Error::invalid(
                &file.path,
                format!("duplicate terrain category: {name}"),
            ));
        }
        let object = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        let mut supply_limit = 0;
        let mut building_slots = 0;
        let mut defence = 0;
        let mut water = false;
        let mut inland_sea = false;
        let mut overrides = Vec::new();
        for (key, operator, value) in object.fields() {
            let field = key.read_str();
            match field.as_ref() {
                "defence" => {
                    script::equal(file, operator, &field)?;
                    defence = whole_number(&value, file, "defence")?;
                }
                "supply_limit" => {
                    script::equal(file, operator, &field)?;
                    supply_limit = whole_number(&value, file, "supply_limit")?;
                }
                "allowed_num_of_buildings" => {
                    script::equal(file, operator, &field)?;
                    building_slots = value
                        .read_str()
                        .ok()
                        .and_then(|number| number.parse().ok())
                        .ok_or_else(|| {
                            Error::invalid(&file.path, "terrain building slots must be an integer")
                        })?;
                }
                "is_water" | "inland_sea" => {
                    script::equal(file, operator, &field)?;
                    let enabled = yes(&value, file, &field)?;
                    inland_sea |= enabled && field == "inland_sea";
                    water |= enabled;
                }
                "terrain_override" => {
                    script::equal(file, operator, &field)?;
                    overrides = province_ids(&value, file)?;
                }
                _ => (),
            }
        }
        let index = u16::try_from(tables.categories.len())
            .map_err(|_| Error::invalid(&file.path, "too many terrain categories"))?;
        for province in overrides {
            tables.overrides.entry(province).or_insert(index);
        }
        category_names.insert(name.clone(), index);
        tables.categories.push(Category {
            name,
            supply_limit,
            building_slots,
            defence,
            water,
            inland_sea,
            lowest_index: None,
        });
    }

    let mut graphics = BTreeMap::new();
    for (key, operator, value) in terrain_object.fields() {
        let name = key.read_str().into_owned();
        script::equal(file, operator, &name)?;
        if graphics.contains_key(&name) {
            return Err(Error::invalid(
                &file.path,
                format!("duplicate terrain graphic: {name}"),
            ));
        }
        let (category_name, colors) = typed_colors(&value, file, "type")?;
        let category = *category_names.get(&category_name).ok_or_else(|| {
            Error::invalid(
                &file.path,
                format!("unknown terrain category: {category_name}"),
            )
        })?;
        for color in colors {
            if tables.index_category[usize::from(color)].is_some() {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate terrain color index {color}"),
                ));
            }
            tables.index_category[usize::from(color)] = Some(category);
            let lowest = &mut tables.categories[usize::from(category)].lowest_index;
            *lowest = Some(lowest.map_or(color, |current| current.min(color)));
        }
        graphics.insert(name, category);
    }

    for (key, operator, value) in tree_object.fields() {
        let name = key.read_str();
        script::equal(file, operator, &name)?;
        let (terrain_name, colors) = typed_colors(&value, file, "terrain")?;
        // 原版树木项的 terrain 多数与地形图条目同名。forest 只有分类、没有同名地形图条目。
        let category = graphics
            .get(&terrain_name)
            .or_else(|| category_names.get(&terrain_name))
            .copied()
            .ok_or_else(|| {
                Error::invalid(&file.path, format!("unknown tree terrain: {terrain_name}"))
            })?;
        for color in colors {
            if tables.tree_category[usize::from(color)].is_some() {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate tree color index {color}"),
                ));
            }
            tables.tree_category[usize::from(color)] = Some(category);
        }
    }
    Ok(tables)
}

fn typed_colors(
    value: &ValueReader<'_, '_, Windows1252Encoding>,
    file: &ContentFile,
    type_field: &str,
) -> Result<(String, Vec<u8>), Error> {
    let object = value
        .read_object()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    let mut kind = None;
    let mut colors = None;
    for (key, operator, value) in object.fields() {
        let field = key.read_str();
        if field.as_ref() != type_field && field.as_ref() != "color" {
            continue;
        }
        script::equal(file, operator, &field)?;
        if field.as_ref() == type_field {
            kind = Some(
                value
                    .read_string()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?,
            );
        } else {
            colors = Some(color_indices(&value, file)?);
        }
    }
    Ok((
        kind.ok_or_else(|| Error::invalid(&file.path, format!("missing {type_field}")))?,
        colors.ok_or_else(|| Error::invalid(&file.path, "missing color"))?,
    ))
}

fn assign(
    tables: &Tables,
    maps: &TerrainMaps<'_>,
    provinces: &mut BTreeMap<u32, Province>,
) -> Result<BTreeMap<u32, String>, Error> {
    let TerrainMaps {
        terrain,
        rivers,
        trees,
        province_pixels,
        width,
        height,
        mapped,
        source,
    } = maps;
    let width = *width;
    let height = *height;
    if terrain.width != width
        || terrain.height != height
        || terrain.indices.len() != province_pixels.len()
        || rivers.image.width != width
        || rivers.image.height != height
        || rivers.image.indices.len() != province_pixels.len()
    {
        return Err(Error::invalid(
            source,
            format!("terrain bitmaps must be {width} x {height}, matching the province map"),
        ));
    }
    if trees.width == 0
        || trees.height == 0
        || trees.indices.len() != (trees.width as usize) * (trees.height as usize)
    {
        return Err(Error::invalid(source, "tree bitmap is empty"));
    }
    for &province in tables.overrides.keys() {
        if !provinces.contains_key(&province) {
            return Err(Error::invalid(
                source,
                format!("unknown terrain override province: {province}"),
            ));
        }
    }

    let mut resolved = BTreeMap::new();
    let mut ballots: BTreeMap<u32, BTreeMap<u16, (u32, u8)>> = BTreeMap::new();
    for (&id, province) in provinces.iter() {
        if province.kind != ProvinceKind::Land {
            continue;
        }
        if let Some(&supply) = tables.overrides.get(&id) {
            resolved.insert(id, supply);
        } else if mapped.contains(&id) {
            ballots.insert(id, BTreeMap::new());
        }
    }

    let trees = tree_mask(tables, trees, width, height);
    let mut end = 0;
    for run in province_pixels.chunk_by(|a, b| a == b) {
        let start = end;
        end += run.len();
        let Some(votes) = ballots.get_mut(&run[0]) else {
            continue;
        };
        for (offset, &tree) in trees[start..end].iter().enumerate() {
            let index = start + offset;
            if rivers.classes[usize::from(rivers.image.indices[index])] {
                continue;
            }
            let (category, tie) = if let Some(category) = tree {
                let tie = tables.categories[usize::from(category)]
                    .lowest_index
                    .unwrap_or(u8::MAX);
                (category, tie)
            } else {
                let color = terrain.indices[index];
                let Some(category) = tables.index_category[usize::from(color)] else {
                    continue;
                };
                (category, color)
            };
            if tables.categories[usize::from(category)].water {
                continue;
            }
            let tally = votes.entry(category).or_insert((0, tie));
            tally.0 = tally.0.saturating_add(1);
            tally.1 = tally.1.min(tie);
        }
    }

    for (province, votes) in ballots {
        let winner = votes
            .iter()
            .max_by(|left, right| left.1.0.cmp(&right.1.0).then(right.1.1.cmp(&left.1.1)))
            .map(|(category, _)| *category);
        let Some(category) = winner else {
            return Err(Error::invalid(
                source,
                format!("mapped land province {province} has no terrain"),
            ));
        };
        resolved.insert(province, category);
    }
    let mut names = BTreeMap::new();
    for (id, index) in resolved {
        let category = &tables.categories[usize::from(index)];
        names.insert(id, category.name.clone());
        let province = provinces.get_mut(&id).expect("已确认省份存在");
        province.terrain_supply = category.supply_limit;
        province.terrain_defence = category.defence;
        province.terrain_building_slots = category.building_slots;
    }
    Ok(names)
}

/// 原版河流位图只把这四种颜色当成河流。(0, 225, 255) 是河源或边界，仍然可以计算补给。
fn is_river(pixel: [u8; 3]) -> bool {
    matches!(
        pixel,
        [0, 200, 255] | [0, 100, 255] | [0, 0, 200] | [0, 150, 255]
    )
}

/// 树木图和地形图同尺寸时逐像素对应。原版树木图更小：每格起点是列号乘比例再减 2，负坐标裁掉。
fn tree_mask(tables: &Tables, trees: &IndexedBitmap, width: u32, height: u32) -> Vec<Option<u16>> {
    let mut mask = vec![None; (width as usize) * (height as usize)];
    if trees.width == width && trees.height == height {
        for (pixel, index) in mask.iter_mut().zip(&trees.indices) {
            *pixel = tables.tree_category[usize::from(*index)];
        }
        return mask;
    }
    let step_x = f64::from(width) / f64::from(trees.width);
    let step_y = f64::from(height) / f64::from(trees.height);
    let paint_w = step_x.round() as i64;
    let paint_h = (step_y - 1.0).round() as i64;
    if paint_w <= 0 || paint_h <= 0 {
        return mask;
    }
    for row in 0..trees.height {
        for col in 0..trees.width {
            let index = trees.indices[(row * trees.width + col) as usize];
            let Some(category) = tables.tree_category[usize::from(index)] else {
                continue;
            };
            let x0 = (f64::from(col) * step_x - 2.0).floor() as i64;
            let y0 = (f64::from(row) * step_y - 2.0).floor() as i64;
            let x_start = u32::try_from(x0.max(0)).unwrap_or(0);
            let y_start = u32::try_from(y0.max(0)).unwrap_or(0);
            let x_end = (x0 + paint_w).clamp(0, i64::from(width)) as u32;
            let y_end = (y0 + paint_h).clamp(0, i64::from(height)) as u32;
            for y in y_start..y_end {
                for x in x_start..x_end {
                    mask[(y * width + x) as usize] = Some(category);
                }
            }
        }
    }
    mask
}

fn whole_number(
    value: &ValueReader<'_, '_, Windows1252Encoding>,
    file: &ContentFile,
    field: &str,
) -> Result<u32, Error> {
    let scalar = value
        .read_scalar()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    if let Ok(number) = scalar.to_u64() {
        return u32::try_from(number)
            .map_err(|_| Error::invalid(&file.path, format!("{field} is out of range")));
    }
    let Ok(number) = scalar.to_f64() else {
        return Err(Error::invalid(&file.path, format!("invalid {field}")));
    };
    if number >= 0.0 && number.fract() == 0.0 && number <= u32::MAX as f64 {
        Ok(number as u32)
    } else {
        Err(Error::invalid(
            &file.path,
            format!("{field} must be a non-negative whole number"),
        ))
    }
}

fn yes(
    value: &ValueReader<'_, '_, Windows1252Encoding>,
    file: &ContentFile,
    field: &str,
) -> Result<bool, Error> {
    value
        .read_scalar()
        .ok()
        .and_then(|scalar| scalar.to_bool().ok())
        .ok_or_else(|| Error::invalid(&file.path, format!("{field} must be yes or no")))
}

fn color_indices(
    value: &ValueReader<'_, '_, Windows1252Encoding>,
    file: &ContentFile,
) -> Result<Vec<u8>, Error> {
    let array = value
        .read_array()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    array
        .values()
        .map(|value| {
            value
                .read_scalar()
                .ok()
                .and_then(|scalar| scalar.to_u64().ok())
                .and_then(|index| u8::try_from(index).ok())
                .ok_or_else(|| Error::invalid(&file.path, "terrain color index must be 0..=255"))
        })
        .collect()
}

fn province_ids(
    value: &ValueReader<'_, '_, Windows1252Encoding>,
    file: &ContentFile,
) -> Result<Vec<u32>, Error> {
    let read_one = |value: &ValueReader<'_, '_, Windows1252Encoding>| {
        value
            .read_scalar()
            .ok()
            .and_then(|scalar| scalar.to_u64().ok())
            .and_then(|id| u32::try_from(id).ok())
            .filter(|id| *id > 0)
            .ok_or_else(|| Error::invalid(&file.path, "expected a positive province ID"))
    };
    if let Ok(array) = value.read_array() {
        return array.values().map(|value| read_one(&value)).collect();
    }
    read_one(value).map(|id| vec![id])
}
