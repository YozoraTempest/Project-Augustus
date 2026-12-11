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

#[cfg(test)]
mod tests {
    use std::{
        collections::{BTreeMap, BTreeSet},
        path::PathBuf,
    };

    use augustus_core::{Province, ProvinceKind};

    use super::{TerrainMaps, assign, map_paths, parse_tables};
    use crate::{
        content::ContentFile,
        map::indexed::{ClassifiedBitmap, IndexedBitmap},
    };

    const RULES: &str = "
categories = {
    ocean = { inland_sea = yes }
    plains = { supply_limit = 1 }
    forest = { supply_limit = 9.0 }
    farmlands = { supply_limit = 3 }
    hills = { supply_limit = 8 }
}
terrain = {
    woods = { type = forest color = { 1 } }
    sea = { type = ocean color = { 2 } }
    grasslands = { type = plains color = { 4 } }
    farms = { type = farmlands color = { 5 } }
    highlands = { type = hills color = { 8 } }
}
tree = {
    forest = { terrain = woods color = { 7 } }
}
";

    fn file(path: &str, text: &str) -> ContentFile {
        ContentFile {
            path: PathBuf::from(path),
            bytes: text.as_bytes().to_vec(),
        }
    }

    fn province(kind: ProvinceKind) -> Province {
        Province::new(kind)
    }

    fn indexed(width: u32, height: u32, indices: &[u8]) -> IndexedBitmap {
        IndexedBitmap {
            width,
            height,
            indices: indices.to_vec(),
        }
    }

    fn rgb(width: u32, height: u32, pixels: &[[u8; 3]]) -> ClassifiedBitmap {
        let mut classes = [false; 256];
        classes[1] = true;
        ClassifiedBitmap {
            image: IndexedBitmap {
                width,
                height,
                indices: pixels
                    .iter()
                    .map(|&p| u8::from(super::is_river(p)))
                    .collect(),
            },
            has_palette: false,
            classes,
        }
    }

    fn run(
        text: &str,
        provinces_pixels: &[u32],
        colors: &[u8],
        rivers: &[[u8; 3]],
        trees: &IndexedBitmap,
        provinces: &[(u32, ProvinceKind)],
    ) -> Result<BTreeMap<u32, Province>, crate::Error> {
        let width = u32::try_from(provinces_pixels.len()).expect("宽度有效");
        let definition = file("map/terrain.txt", text);
        let tables = parse_tables(&definition)?;
        let mut states = provinces
            .iter()
            .map(|(id, kind)| (*id, province(*kind)))
            .collect();
        let mapped = provinces_pixels
            .iter()
            .copied()
            .filter(|id| *id > 0)
            .collect();
        assign(
            &tables,
            &TerrainMaps {
                terrain: &indexed(width, 1, colors),
                rivers: &rgb(width, 1, rivers),
                trees,
                province_pixels: provinces_pixels,
                width,
                height: 1,
                mapped: &mapped,
                source: definition.path.as_path(),
            },
            &mut states,
        )?;
        Ok(states)
    }

    #[test]
    fn renderer_receives_the_same_mod_river_indices_as_terrain_rules() {
        use crate::content::{ContentLayer, ContentRoot, ContentStack, LayerKind};
        use crate::map::{ProvinceMap, indexed::tests::encode};
        use std::fs;

        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        let overlay = dir.path().join("overlay");
        fs::create_dir_all(base.join("map")).unwrap();
        fs::create_dir_all(overlay.join("map")).unwrap();
        fs::write(base.join("map/default.map"), "width=2 height=1 max_provinces=2 definitions=def.csv provinces=p.bmp terrain=t.bmp rivers=custom.bmp tree_definition=wood.bmp terrain_definition=terrain.txt").unwrap();
        fs::write(base.join("map/def.csv"), "id;r;g;b;name\n1;1;2;3;Land\n").unwrap();
        fs::write(
            base.join("map/p.bmp"),
            encode(2, 1, 24, &[3, 2, 1, 3, 2, 1], &[]),
        )
        .unwrap();
        fs::write(base.join("map/terrain.txt"), RULES).unwrap();
        let mut palette = [[0; 4]; 9];
        palette[3] = [255, 200, 0, 0];
        for (name, indices) in [
            ("t.bmp", [8, 1]),
            ("wood.bmp", [0, 0]),
            ("custom.bmp", [0, 3]),
        ] {
            fs::write(
                base.join("map").join(name),
                encode(2, 1, 8, &indices, &palette),
            )
            .unwrap();
        }
        fs::write(
            overlay.join("map/custom.bmp"),
            encode(2, 1, 8, &[3, 0], &palette),
        )
        .unwrap();
        let stack = ContentStack::from_layers(vec![
            ContentLayer {
                id: "base".into(),
                kind: LayerKind::Base,
                root: base,
                replace_paths: vec![],
            },
            ContentLayer {
                id: "mod".into(),
                kind: LayerKind::Mod,
                root: overlay,
                replace_paths: vec![],
            },
        ]);
        let map = ProvinceMap::load_from_stack(&stack).unwrap();
        let mut provinces = BTreeMap::from([(1, province(ProvinceKind::Land))]);
        let layers = super::apply(&ContentRoot::from_stack(stack), &map, &mut provinces).unwrap();
        assert_eq!(provinces[&1].terrain_supply, 9);
        assert_eq!(layers.rivers.unwrap().indices, [3, 0]);
        assert_eq!(layers.terrain.indices, [8, 1]);
        assert_eq!(layers.trees.indices, [0, 0]);
    }

    #[test]
    fn votes_skip_water_and_overrides_keep_file_order() {
        let trees = indexed(2, 1, &[0, 0]);
        let states = run(
            RULES
                .replace(
                    "farmlands = { supply_limit = 3 }",
                    "farmlands = { supply_limit = 3 terrain_override = { 1 7 } }",
                )
                .replace(
                    "hills = { supply_limit = 8 }",
                    "hills = { supply_limit = 8 terrain_override = { 1 } }",
                )
                .as_str(),
            &[1, 1],
            &[8, 8],
            &[[0, 0, 0], [0, 0, 0]],
            &trees,
            &[(1, ProvinceKind::Land), (7, ProvinceKind::Sea)],
        )
        .expect("地形有效");
        // 省份 1 同时被 farmlands 和 hills 指定，文件中 farmlands 在前。像素全是 hills。
        assert_eq!(states[&1].terrain_supply, 3);
        assert_eq!(states[&7].terrain_supply, 0);

        let tied = run(
            RULES,
            &[8, 8],
            &[1, 4],
            &[[0, 0, 0], [0, 0, 0]],
            &trees,
            &[(8, ProvinceKind::Land)],
        )
        .expect("平票可决定");
        // 序号 1 与 4 各一票，较小序号属于 forest。
        assert_eq!(tied[&8].terrain_supply, 9);

        let dry = run(
            RULES,
            &[6, 6],
            &[2, 4],
            &[[0, 0, 0], [0, 0, 0]],
            &trees,
            &[(6, ProvinceKind::Land)],
        )
        .expect("水域不投票");
        // 若水域也投票，较小序号会让 ocean 胜出。
        assert_eq!(dry[&6].terrain_supply, 1);

        let pale = run(
            RULES,
            &[6, 6],
            &[1, 4],
            &[[0, 225, 255], [0, 0, 0]],
            &trees,
            &[(6, ProvinceKind::Land)],
        )
        .expect("浅青不是河流");
        // 若把 (0, 225, 255) 当成河流，只剩 plains 一票。
        assert_eq!(pale[&6].terrain_supply, 9);
    }

    #[test]
    fn river_pixel_cannot_win_a_tie() {
        let trees = indexed(2, 1, &[0, 0]);
        let states = run(
            RULES,
            &[5, 5],
            &[1, 4],
            &[[0, 100, 255], [0, 0, 0]],
            &trees,
            &[(5, ProvinceKind::Land)],
        )
        .expect("河流被排除");
        assert_eq!(states[&5].terrain_supply, 1);
    }

    #[test]
    fn unmapped_land_and_sea_do_not_need_a_terrain() {
        let trees = indexed(1, 1, &[0]);
        let definition = file("map/terrain.txt", RULES);
        let tables = parse_tables(&definition).expect("定义有效");
        let mut states = BTreeMap::from([
            (3, province(ProvinceKind::Land)),
            (4, province(ProvinceKind::Sea)),
        ]);
        assign(
            &tables,
            &TerrainMaps {
                terrain: &indexed(1, 1, &[4]),
                rivers: &rgb(1, 1, &[[0, 0, 0]]),
                trees: &trees,
                province_pixels: &[4],
                width: 1,
                height: 1,
                mapped: &BTreeSet::from([4]),
                source: definition.path.as_path(),
            },
            &mut states,
        )
        .expect("未绘制陆地和海洋不必有地形");
        assert_eq!(states[&3].terrain_supply, 0);
        assert_eq!(states[&4].terrain_supply, 0);
    }

    #[test]
    fn water_only_land_duplicate_color_and_unknown_override_fail() {
        let trees = indexed(1, 1, &[0]);
        let water = run(
            RULES,
            &[5],
            &[2],
            &[[0, 0, 0]],
            &trees,
            &[(5, ProvinceKind::Land)],
        );
        assert!(water.unwrap_err().to_string().contains("province 5"));

        let duplicate = parse_tables(&file(
            "map/terrain.txt",
            "
categories = { plains = { supply_limit = 1 } }
terrain = {
    one = { type = plains color = { 4 } }
    two = { type = plains color = { 4 } }
}
tree = {}
",
        ));
        assert!(
            duplicate
                .map(|_| ())
                .unwrap_err()
                .to_string()
                .contains("duplicate terrain color")
        );

        let unknown = "
categories = { plains = { terrain_override = { 99 } } }
terrain = { grass = { type = plains color = { 4 } } }
tree = {}
";
        let failed = run(
            unknown,
            &[1],
            &[4],
            &[[0, 0, 0]],
            &trees,
            &[(1, ProvinceKind::Land)],
        );
        assert!(failed.unwrap_err().to_string().contains("province: 99"));
    }

    #[test]
    fn tree_terrain_uses_a_category_when_no_graphic_has_that_name() {
        let trees = indexed(1, 1, &[3]);
        let states = run(
            "
categories = {
    forest = { supply_limit = 4 }
    plains = { supply_limit = 1 }
}
terrain = {
    forest_12 = { type = forest color = { 12 } }
    grasslands = { type = plains color = { 0 } }
}
tree = { forest = { terrain = forest color = { 3 } } }
",
            &[1],
            &[0],
            &[[0, 0, 0]],
            &trees,
            &[(1, ProvinceKind::Land)],
        )
        .expect("分类名可解析");
        // 地形图像素是 plains。树木颜色 3 指向分类 forest，否则补给应是 1。
        assert_eq!(states[&1].terrain_supply, 4);
    }

    #[test]
    fn scaled_trees_paint_before_the_vote_and_matching_sizes_do_not_shift() {
        let definition = file("map/terrain.txt", RULES);
        let tables = parse_tables(&definition).expect("定义有效");
        let mut terrain_indices = vec![2u8; 48];
        terrain_indices[47] = 4;
        let mut provinces = vec![1u32; 48];
        provinces[47] = 2;
        let mut states = BTreeMap::from([
            (1, province(ProvinceKind::Land)),
            (2, province(ProvinceKind::Land)),
        ]);
        assign(
            &tables,
            &TerrainMaps {
                terrain: &indexed(8, 6, &terrain_indices),
                rivers: &rgb(8, 6, &[[0, 0, 0]; 48]),
                trees: &indexed(1, 1, &[7]),
                province_pixels: &provinces,
                width: 8,
                height: 6,
                mapped: &BTreeSet::from([1, 2]),
                source: definition.path.as_path(),
            },
            &mut states,
        )
        .expect("缩放涂色有效");
        assert_eq!(states[&1].terrain_supply, 9);
        assert_eq!(states[&2].terrain_supply, 1);

        let mut same = BTreeMap::from([(1, province(ProvinceKind::Land))]);
        assign(
            &tables,
            &TerrainMaps {
                terrain: &indexed(2, 2, &[2, 2, 2, 2]),
                rivers: &rgb(2, 2, &[[0, 0, 0]; 4]),
                trees: &indexed(2, 2, &[0, 7, 0, 0]),
                province_pixels: &[0, 1, 0, 0],
                width: 2,
                height: 2,
                mapped: &BTreeSet::from([1]),
                source: definition.path.as_path(),
            },
            &mut same,
        )
        .expect("同尺寸树木不位移");
        assert_eq!(same[&1].terrain_supply, 9);
    }

    #[test]
    fn default_map_paths_join_the_map_directory() {
        let file = file(
            "map/default.map",
            "terrain = terrain.bmp\nrivers = \"rivers.bmp\"\nterrain_definition = \"defs\\\\terrain.txt\"\ntree_definition = trees.bmp\n",
        );
        let paths = map_paths(&file).expect("路径有效");
        assert_eq!(paths.terrain, PathBuf::from("map/terrain.bmp"));
        assert_eq!(paths.rivers, PathBuf::from("map/rivers.bmp"));
        assert_eq!(paths.definition, PathBuf::from("map/defs/terrain.txt"));
        assert_eq!(paths.trees, PathBuf::from("map/trees.bmp"));
    }
}
