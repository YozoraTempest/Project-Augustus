// SPDX-License-Identifier: GPL-3.0-only

//! 将原版的兵模包、实体和动画表连接为地图模型。

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use augustus_core::{Country, UnitKind};
use jomini::{TextTape, Windows1252Encoding, text::ObjectReader};

use crate::{Error, content::ContentStack};

type Object<'a, 'b> = ObjectReader<'a, 'b, Windows1252Encoding>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoldierKind {
    Infantry,
    Cavalry,
    Artillery,
}

impl SoldierKind {
    const ALL: [Self; 3] = [Self::Infantry, Self::Cavalry, Self::Artillery];

    pub fn id(self) -> &'static str {
        ["infantry", "cavalry", "artillery"][self as usize]
    }
}

#[derive(Debug)]
pub struct SoldierModel {
    pub entity: String,
    pub mesh: String,
    pub scale: f32,
    pub animations: BTreeMap<String, String>,
    pub attachments: Vec<(String, Self)>,
    pub materials: Vec<SoldierMaterial>,
}

#[derive(Clone, Debug)]
pub struct SoldierMaterial {
    pub index: u32,
    pub diffuse: Option<String>,
    pub normal: Option<String>,
    pub specular: Option<String>,
}

#[derive(Clone, Default)]
struct Entity {
    mesh: Option<String>,
    parent: Option<String>,
    version: u32,
    states: BTreeMap<String, String>,
    attach: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Default)]
struct Mesh {
    file: String,
    scale: f32,
    clips: BTreeMap<String, String>,
    materials: Vec<SoldierMaterial>,
}

struct Pack {
    priority: i32,
    trigger: Trigger,
    graphics: Vec<String>,
    slots: BTreeMap<(usize, usize), String>,
}

struct Graphics {
    primary: Option<String>,
    secondary: Option<String>,
    group: Option<String>,
}

impl Graphics {
    fn read(obj: &Object<'_, '_>) -> Self {
        Self {
            primary: field(obj, "military_graphical_culture")
                .or_else(|| field(obj, "graphical_culture")),
            secondary: field(obj, "second_graphical_culture"),
            group: None,
        }
    }
}

enum Trigger {
    And(Vec<Self>),
    Or(Vec<Self>),
    Not(Vec<Self>),
    Test(String, String),
    Unknown,
}

impl Trigger {
    fn list(obj: &Object<'_, '_>) -> Vec<Self> {
        obj.fields()
            .filter(|(key, _, _)| key.read_str() != "factor")
            .map(|(key, _, value)| {
                let key = key.read_str().to_ascii_lowercase();
                if let Ok(group) = value.read_object() {
                    let group = Self::list(&group);
                    return match key.as_str() {
                        "and" => Self::And(group),
                        "or" => Self::Or(group),
                        "not" => Self::Not(group),
                        _ => Self::Unknown,
                    };
                }
                match value.read_string() {
                    Ok(value) => Self::Test(key, value),
                    Err(_) => Self::Unknown,
                }
            })
            .collect()
    }

    fn eval(&self, country: &Country, group: Option<&str>) -> Option<bool> {
        fn all(items: &[Trigger], c: &Country, g: Option<&str>) -> Option<bool> {
            let mut result = Some(true);
            for item in items {
                match item.eval(c, g) {
                    Some(false) => return Some(false),
                    None => result = None,
                    _ => {}
                }
            }
            result
        }
        match self {
            Self::And(items) => all(items, country, group),
            Self::Not(items) => all(items, country, group).map(|value| !value),
            Self::Or(items) => {
                let mut result = Some(false);
                for item in items {
                    match item.eval(country, group) {
                        Some(true) => return Some(true),
                        None => result = None,
                        _ => {}
                    }
                }
                result
            }
            Self::Test(key, value) => match key.as_str() {
                "always" => Some(value == "yes"),
                "tag" => Some(country.tag() == value),
                "primary_culture" | "culture" => {
                    country.primary_culture.as_deref().map(|c| c == value)
                }
                "culture_group" => group.map(|g| g == value),
                "religion" => country.religion.as_deref().map(|r| r == value),
                // shortcut: 改革、殖民和历史换标依赖尚未进入该世界查询的条件，接入对应状态后再启用这些包。
                _ => None,
            },
            Self::Unknown => None,
        }
    }
}

#[derive(Default)]
pub struct SoldierCatalog {
    levels: Vec<usize>,
    entities: BTreeMap<String, Entity>,
    meshes: BTreeMap<String, Mesh>,
    animations: BTreeMap<String, String>,
    packs: Vec<Pack>,
    countries: BTreeMap<String, Graphics>,
    cultures: BTreeMap<String, Graphics>,
    colors: BTreeMap<String, [Option<[u8; 3]>; 3]>,
    display_weights: BTreeMap<usize, (u32, Vec<(u32, Trigger)>)>,
}

/// 只登记影响军模定义的档案条目；网格、贴图、动画按需读取。
pub fn is_soldier_definition(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    (path.starts_with("gfx/sprite_packs/") || path.starts_with("gfx/sprite_packs_order/"))
        && path.ends_with(".txt")
        || path.starts_with("gfx/entities/") && path.ends_with(".asset")
        || path.starts_with("gfx/models/units/") && path.ends_with(".asset")
        || path.starts_with("interface/assets/") && path.ends_with(".gfx")
        || path.starts_with("common/country_colors/") && path.ends_with(".txt")
        || path.starts_with("common/units_display/") && path.ends_with(".txt")
}

impl SoldierCatalog {
    /// 从已挂载的目录和档案定义构建索引。档案条目以原版相对路径传入。
    pub fn load(
        content: &ContentStack,
        archives: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> Result<Self, Error> {
        let mut catalog = Self::default();
        let tech = content.read("common/technologies/mil.txt")?;
        let tape = crate::script::parse(&tech)?;
        let mut level = 0;
        for (key, _, value) in tape.windows1252_reader().fields() {
            if key.read_str() == "technology"
                && let Ok(obj) = value.read_object()
            {
                if let Some(next) = number::<usize>(&obj, "sprite_level") {
                    level = next.saturating_sub(1);
                }
                catalog.levels.push(level);
            }
        }
        let mut definitions = BTreeMap::new();
        for (dir, ext, recursive) in [
            ("gfx/sprite_packs_order", "txt", false),
            ("gfx/sprite_packs", "txt", false),
            ("gfx/entities", "asset", false),
            ("gfx/models/Units", "asset", true),
            ("interface/assets", "gfx", false),
            ("common/country_colors", "txt", false),
            ("common/units_display", "txt", false),
        ] {
            for path in content.list_files(dir, ext, recursive)? {
                definitions.insert(key_path(&path), content.read(&path)?.bytes);
            }
        }
        for (path, bytes) in archives {
            if is_soldier_definition(&path) {
                definitions.insert(path.to_ascii_lowercase(), bytes);
            }
        }
        let mut orders = BTreeMap::new();
        for (path, bytes) in &definitions {
            if path.starts_with("gfx/sprite_packs_order/") {
                let tape = parse(path, bytes)?;
                for (name, _, value) in tape.windows1252_reader().fields() {
                    if let Ok(value) = value.read_str()
                        && let Ok(priority) = value.parse::<i32>()
                    {
                        orders.insert(name.read_str().to_ascii_lowercase(), priority);
                    }
                }
            }
        }
        for (path, bytes) in definitions {
            let tape = parse(&path, &bytes)?;
            let root = tape.windows1252_reader();
            if path.starts_with("gfx/sprite_packs/") {
                catalog.read_packs(&root, &orders);
            } else if path.starts_with("gfx/entities/") {
                catalog.read_entities(&root);
            } else if path.starts_with("interface/assets/") {
                catalog.read_meshes(&root);
            } else if path.starts_with("gfx/models/") {
                for (key, _, value) in root.fields() {
                    if key.read_str() == "animation"
                        && let Ok(obj) = value.read_object()
                        && let (Some(name), Some(file)) = (field(&obj, "name"), field(&obj, "file"))
                    {
                        let relative = relative_to(&path, &file);
                        catalog
                            .animations
                            .insert(name.to_ascii_lowercase(), relative);
                    }
                }
            } else if path.starts_with("common/country_colors/") {
                for (tag, _, value) in root.fields() {
                    if let Ok(obj) = value.read_object() {
                        let colors = catalog.colors.entry(tag.read_string()).or_default();
                        for (slot, channel) in colors.iter_mut().zip(["color1", "color2", "color3"])
                        {
                            if let Some(color) = rgb(&obj, channel) {
                                *slot = Some(color);
                            }
                        }
                    }
                }
            } else if path.starts_with("common/units_display/") {
                catalog.read_weights(&root);
            }
        }
        catalog.packs.sort_by_key(|pack| pack.priority);
        catalog.read_countries(content)?;
        Ok(catalog)
    }

    fn read_packs(&mut self, root: &Object<'_, '_>, orders: &BTreeMap<String, i32>) {
        for (name, _, value) in root.fields() {
            let Ok(obj) = value.read_object() else {
                continue;
            };
            let mut pack = Pack {
                priority: orders
                    .get(&name.read_str().to_ascii_lowercase())
                    .copied()
                    .unwrap_or(0),
                trigger: Trigger::Unknown,
                graphics: Vec::new(),
                slots: BTreeMap::new(),
            };
            for (key, _, value) in obj.fields() {
                let key = key.read_str();
                if key == "country_trigger"
                    && let Ok(obj) = value.read_object()
                {
                    pack.trigger = Trigger::And(Trigger::list(&obj));
                } else if key == "graphical_cultures"
                    && let Ok(array) = value.read_array()
                {
                    pack.graphics = array
                        .values()
                        .filter_map(|e| e.read_string().ok())
                        .collect();
                } else if let Some(kind) = key.strip_prefix("sprite_").and_then(kind_index)
                    && let Ok(obj) = value.read_object()
                {
                    for (slot, _, value) in obj.fields() {
                        if let Ok(slot) = slot.read_str().parse::<usize>()
                            && let Ok(entity) = value.read_string()
                        {
                            pack.slots.insert((kind, slot), entity);
                        }
                    }
                }
            }
            if !pack.slots.is_empty() {
                self.packs.push(pack);
            }
        }
    }

    fn read_entities(&mut self, root: &Object<'_, '_>) {
        for (key, _, value) in root.fields() {
            if key.read_str() != "entity" {
                continue;
            }
            let Ok(obj) = value.read_object() else {
                continue;
            };
            let Some(name) = field(&obj, "name") else {
                continue;
            };
            let name = name.to_ascii_lowercase();
            let mut entity = Entity {
                mesh: field(&obj, "pdxmesh").map(|name| name.to_ascii_lowercase()),
                parent: field(&obj, "clone").map(|name| name.to_ascii_lowercase()),
                version: number(&obj, "version").unwrap_or_default(),
                ..Default::default()
            };
            for (field, _, value) in obj.fields() {
                let Ok(details) = value.read_object() else {
                    continue;
                };
                match field.read_str().as_ref() {
                    "state" => {
                        if let (Some(name), Some(animation)) = (
                            self::field(&details, "name"),
                            self::field(&details, "animation"),
                        ) {
                            entity.states.insert(name, animation.to_ascii_lowercase());
                        }
                    }
                    "attach" => {
                        let group = self::field(&details, "name").unwrap_or_default();
                        entity.attach.insert(
                            group,
                            details
                                .fields()
                                .filter(|(key, _, _)| key.read_str() != "name")
                                .filter_map(|(node, _, value)| {
                                    Some((
                                        node.read_string(),
                                        value.read_string().ok()?.to_ascii_lowercase(),
                                    ))
                                })
                                .collect(),
                        );
                    }
                    _ => {}
                }
            }
            if self
                .entities
                .get(&name)
                .is_none_or(|previous| previous.version <= entity.version)
            {
                self.entities.insert(name, entity);
            }
        }
    }

    fn read_meshes(&mut self, root: &Object<'_, '_>) {
        for (key, _, value) in root.fields() {
            let Ok(obj) = value.read_object() else {
                continue;
            };
            match key.read_str().as_ref() {
                "objectTypes" => self.read_meshes(&obj),
                "pdxmesh" => {
                    let (Some(name), Some(file)) = (field(&obj, "name"), field(&obj, "file"))
                    else {
                        continue;
                    };
                    let mut mesh = Mesh {
                        file,
                        scale: number(&obj, "scale").unwrap_or(1.0),
                        ..Default::default()
                    };
                    for (key, _, value) in obj.fields() {
                        let Ok(obj) = value.read_object() else {
                            continue;
                        };
                        match key.read_str().as_ref() {
                            "animation" => {
                                if let (Some(id), Some(clip)) =
                                    (field(&obj, "id"), field(&obj, "type"))
                                {
                                    mesh.clips
                                        .insert(id.to_ascii_lowercase(), clip.to_ascii_lowercase());
                                }
                            }
                            "meshsettings" => mesh.materials.push(SoldierMaterial {
                                index: number(&obj, "index").unwrap_or_default(),
                                diffuse: field(&obj, "texture_diffuse"),
                                normal: field(&obj, "texture_normal"),
                                specular: field(&obj, "texture_specular"),
                            }),
                            _ => {}
                        }
                    }
                    self.meshes.insert(name.to_ascii_lowercase(), mesh);
                }
                _ => {}
            }
        }
    }

    fn read_weights(&mut self, root: &Object<'_, '_>) {
        for (key, _, value) in root.fields() {
            let (Some(kind), Ok(obj)) = (kind_index(&key.read_str()), value.read_object()) else {
                continue;
            };
            let modifiers = obj
                .fields()
                .filter(|(key, _, _)| key.read_str() == "modifier")
                .filter_map(|(_, _, value)| {
                    let obj = value.read_object().ok()?;
                    let factor = number(&obj, "factor")?;
                    Some((factor, Trigger::And(Trigger::list(&obj))))
                })
                .collect();
            self.display_weights
                .insert(kind, (number(&obj, "factor").unwrap_or(1), modifiers));
        }
    }

    fn read_countries(&mut self, content: &ContentStack) -> Result<(), Error> {
        for path in content.list_files("common/country_tags", "txt", false)? {
            let file = content.read(&path)?;
            let tape = crate::script::parse(&file)?;
            for (tag, _, value) in tape.windows1252_reader().fields() {
                let path = crate::script::content_path(&value, &file)?;
                let definition = content.read(PathBuf::from("common").join(path))?;
                let tape = crate::script::parse(&definition)?;
                self.countries.insert(
                    tag.read_string(),
                    Graphics::read(&tape.windows1252_reader()),
                );
            }
        }
        for path in content.list_files("common/cultures", "txt", false)? {
            let file = content.read(&path)?;
            let tape = crate::script::parse(&file)?;
            for (group, _, value) in tape.windows1252_reader().fields() {
                let Ok(obj) = value.read_object() else {
                    continue;
                };
                let fallback = Graphics::read(&obj);
                for (culture, _, value) in obj.fields() {
                    let Ok(obj) = value.read_object() else {
                        continue;
                    };
                    let mut graphics = Graphics::read(&obj);
                    graphics.primary = graphics.primary.or_else(|| fallback.primary.clone());
                    graphics.secondary = graphics.secondary.or_else(|| fallback.secondary.clone());
                    graphics.group = Some(group.read_string());
                    self.cultures.insert(culture.read_string(), graphics);
                }
            }
        }
        Ok(())
    }

    /// 返回科技表上当前等级的零基图片槽。原版只在升级门槛声明新槽。
    pub fn level(&self, military_tech: Option<u32>) -> usize {
        self.levels
            .get(military_tech.unwrap_or_default() as usize)
            .or_else(|| self.levels.last())
            .copied()
            .unwrap_or_default()
    }

    /// 返回 shader 使用的三组 RGB8。只在原版配色表有缺项时读取旗面调色板。
    pub fn colors(&self, tag: &str, flag: impl FnOnce() -> Option<[[u8; 3]; 3]>) -> [[u8; 3]; 3] {
        let authored = self.colors.get(tag).copied().unwrap_or_default();
        if let [Some(a), Some(b), Some(c)] = authored {
            return [a, b, c];
        }
        let sampled = flag().unwrap_or([[255; 3]; 3]);
        std::array::from_fn(|slot| authored[slot].unwrap_or(sampled[slot]))
    }

    /// 按团数乘上原版兵种权重；票数相同时优先步兵。
    pub fn representative(
        &self,
        country: &Country,
        regiments: impl Iterator<Item = UnitKind>,
    ) -> SoldierKind {
        let mut counts = [0_u32; 3];
        for kind in regiments {
            counts[match kind {
                UnitKind::Infantry => 0,
                UnitKind::Cavalry => 1,
                UnitKind::Artillery => 2,
            }] += 1;
        }
        let group = self
            .culture_graphics(country)
            .and_then(|gfx| gfx.group.as_deref());
        for (kind, (base, modifiers)) in &self.display_weights {
            counts[*kind] *= base;
            for (factor, trigger) in modifiers {
                if trigger.eval(country, group) == Some(true) {
                    counts[*kind] *= factor;
                }
            }
        }
        SoldierKind::ALL
            .into_iter()
            .rev()
            .max_by_key(|kind| counts[*kind as usize])
            .unwrap()
    }

    fn culture_graphics(&self, country: &Country) -> Option<&Graphics> {
        self.cultures.get(country.primary_culture.as_deref()?)
    }

    /// 先匹配国家包并逐兵种、逐科技槽覆盖，再查图形文化默认包。
    pub fn resolve(
        &self,
        country: &Country,
        kind: SoldierKind,
        exists: impl Fn(&str) -> bool,
    ) -> Option<SoldierModel> {
        let level = self.level(country.mil_tech);
        let mut candidates = Vec::new();
        let culture = self.culture_graphics(country);
        for pack in self.packs.iter().rev() {
            if pack
                .trigger
                .eval(country, culture.and_then(|gfx| gfx.group.as_deref()))
                == Some(true)
                && let Some(entity) = pack.slots.get(&(kind as usize, level))
            {
                candidates.push(entity);
            }
        }
        for graphics in self.countries.get(country.tag()).into_iter().chain(culture) {
            for name in [graphics.primary.as_ref(), graphics.secondary.as_ref()]
                .into_iter()
                .flatten()
            {
                self.default_candidates(&mut candidates, name, kind, level);
            }
        }
        self.default_candidates(&mut candidates, "westerngfx", kind, level);
        candidates
            .into_iter()
            .find_map(|entity| self.model(entity, &exists, &mut Vec::new()))
    }

    fn default_candidates<'a>(
        &'a self,
        names: &mut Vec<&'a String>,
        gfx: &str,
        kind: SoldierKind,
        level: usize,
    ) {
        names.extend(self.packs.iter().rev().filter_map(|pack| {
            if pack.graphics.iter().any(|name| name == gfx) {
                pack.slots.get(&(kind as usize, level))
            } else {
                None
            }
        }));
    }

    fn inherited(&self, name: &str, ancestry: &mut Vec<String>) -> Option<Entity> {
        if ancestry.iter().any(|item| item == name) {
            return None;
        }
        let current = self.entities.get(name)?;
        let Some(parent) = &current.parent else {
            return Some(current.clone());
        };
        ancestry.push(name.to_owned());
        let mut entity = self.inherited(parent, ancestry)?;
        ancestry.pop();
        if let Some(mesh) = &current.mesh {
            entity.mesh = Some(mesh.clone());
        }
        entity.states.extend(current.states.clone());
        entity.attach.extend(current.attach.clone());
        Some(entity)
    }

    fn model(
        &self,
        name: &str,
        exists: &impl Fn(&str) -> bool,
        ancestry: &mut Vec<String>,
    ) -> Option<SoldierModel> {
        let key = name.to_ascii_lowercase();
        if ancestry.contains(&key) {
            return None;
        }
        let entity = self.inherited(&key, &mut Vec::new())?;
        let mesh = self.meshes.get(entity.mesh.as_ref()?)?;
        if !(exists)(&mesh.file) {
            return None;
        }
        let animations = entity
            .states
            .iter()
            .filter_map(|(state, id)| {
                let animation = mesh.clips.get(id)?;
                let relative = self.animations.get(animation)?;
                exists(relative).then(|| (state.clone(), relative.clone()))
            })
            .collect();
        ancestry.push(key);
        let attachments = entity
            .attach
            .values()
            .flatten()
            .filter_map(|(node, target)| {
                Some((node.clone(), self.model(target, exists, ancestry)?))
            })
            .collect();
        ancestry.pop();
        Some(SoldierModel {
            entity: name.to_owned(),
            mesh: mesh.file.clone(),
            scale: mesh.scale,
            animations,
            attachments,
            materials: mesh.materials.clone(),
        })
    }
}

/// 从原版旗面的 RGB8 像素生成军服三色：选三个相异的主色，第三色占比太小时沿用第一色。
pub fn flag_uniform_colors(pixels: impl IntoIterator<Item = [u8; 3]>) -> [[u8; 3]; 3] {
    let bin = |index: usize| {
        [
            ((index >> 6) & 7) as u8,
            ((index >> 3) & 7) as u8,
            (index & 7) as u8,
        ]
    };
    let mut frequencies = [0_u16; 512];
    for [r, g, b] in pixels {
        let index = (usize::from(r >> 5) << 6) | (usize::from(g >> 5) << 3) | usize::from(b >> 5);
        frequencies[index] = frequencies[index].saturating_add(1);
    }
    let mut winners = [[0_u8; 3]; 3];
    let mut primary_count = 0;
    let mut colors = [[255; 3]; 3];
    for slot in 0..3 {
        let mut best = 0;
        for (index, &count) in frequencies.iter().enumerate() {
            if count <= best {
                continue;
            }
            let candidate = bin(index);
            if winners[..slot]
                .iter()
                .any(|color| color.iter().zip(candidate).all(|(a, b)| a.abs_diff(b) <= 4))
            {
                continue;
            }
            winners[slot] = candidate;
            best = count;
        }
        if slot == 0 {
            primary_count = best;
        }
        if slot == 2 && (f32::from(best) <= f32::from(primary_count) * 0.1) {
            colors[slot] = colors[0];
        } else if best > 0 {
            colors[slot] = winners[slot].map(|channel| (channel << 5) + 16);
        }
    }
    colors
}

fn key_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase()
}

fn relative_to(source: &str, path: &str) -> String {
    if path.starts_with("gfx/") {
        return path.to_owned();
    }
    format!(
        "{}/{path}",
        source.rsplit_once('/').map_or("", |(dir, _)| dir)
    )
}

fn parse<'a>(path: &str, bytes: &'a [u8]) -> Result<TextTape<'a>, Error> {
    TextTape::from_slice(bytes).map_err(|error| Error::invalid(path, error.to_string()))
}

fn field(obj: &Object<'_, '_>, name: &str) -> Option<String> {
    obj.fields()
        .find(|(key, _, _)| key.read_str() == name)?
        .2
        .read_string()
        .ok()
}

fn number<T: std::str::FromStr>(obj: &Object<'_, '_>, key: &str) -> Option<T> {
    field(obj, key)?.parse().ok()
}

fn rgb(obj: &Object<'_, '_>, name: &str) -> Option<[u8; 3]> {
    let array = obj
        .fields()
        .find(|(key, _, _)| key.read_str() == name)?
        .2
        .read_array()
        .ok()?;
    let mut values = array.values();
    let mut channel = || values.next()?.read_str().ok()?.parse::<u8>().ok();
    Some([channel()?, channel()?, channel()?])
}

fn kind_index(name: &str) -> Option<usize> {
    SoldierKind::ALL.iter().position(|kind| kind.id() == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn flag_uniform_colors_keep_slots_and_authored_overrides() {
        let palette = |blue, green, red| {
            flag_uniform_colors(
                std::iter::repeat_n([255, 255, 255], 100)
                    .chain(std::iter::repeat_n([26, 56, 141], blue))
                    .chain(std::iter::repeat_n([0, 224, 0], green))
                    .chain(std::iter::repeat_n([192, 192, 192], red)),
            )
        };
        let expected = [[240; 3], [16, 48, 144], [240; 3]];
        assert_eq!(palette(45, 10, 70), expected);
        assert_eq!(palette(45, 11, 70)[2], [16, 240, 16]);
        let mut catalog = SoldierCatalog::default();
        catalog
            .colors
            .insert("AAA".into(), [Some([10, 20, 30]), None, None]);
        assert_eq!(
            catalog.colors("AAA", || Some(expected)),
            [[10, 20, 30], expected[1], expected[2]],
        );
    }

    #[test]
    #[ignore = "requires AUGUSTUS_EU4_DIR and tar"]
    fn installed_soldiers_follow_technology_sprites_colors_and_mounted_pack() {
        let root = PathBuf::from(std::env::var_os("AUGUSTUS_EU4_DIR").expect("AUGUSTUS_EU4_DIR"));
        let content = ContentStack::single_base(&root);
        let catalog = SoldierCatalog::load(&content, []).unwrap();
        let exists = |file: &str| {
            // Case-independent matching of the same relative asset names as Godot.
            let path = Path::new(file);
            let mut base = root.clone();
            for comp in path {
                let Some(part) = std::fs::read_dir(&base)
                    .ok()
                    .into_iter()
                    .flatten()
                    .flatten()
                    .find(|entry| entry.file_name().eq_ignore_ascii_case(comp))
                else {
                    return false;
                };
                base.push(part.file_name());
            }
            base.is_file()
        };
        for (tech, expected) in [
            (3, 0),
            (11, 0),
            (12, 1),
            (20, 1),
            (21, 2),
            (25, 2),
            (26, 3),
            (32, 3),
        ] {
            assert_eq!(catalog.level(Some(tech)), expected, "tech {tech}");
        }
        let mut france = Country::new("FRA");
        france.mil_tech = Some(11);
        let early = catalog
            .resolve(&france, SoldierKind::Infantry, exists)
            .unwrap();
        assert_eq!(early.entity, "FRA_INFANTRY_1");
        assert!(
            early.mesh.ends_with("western_generic_01_type5.mesh"),
            "{early:?}"
        );
        assert_eq!(early.attachments[0].0, "Right_hand_node");
        assert!(
            early.attachments[0]
                .1
                .mesh
                .ends_with("western_halbard.mesh")
        );
        for state in ["idle", "walk", "attack", "retreat"] {
            assert!(exists(&early.animations[state]));
        }
        assert_eq!(
            catalog.colors("FRA", || None),
            [[62, 122, 189], [248, 229, 12], [62, 122, 189]]
        );
        france.mil_tech = Some(12);
        assert_eq!(
            catalog
                .resolve(&france, SoldierKind::Infantry, exists)
                .unwrap()
                .entity,
            "FRA_INFANTRY_2"
        );
        let ottomans = Country::new("TUR");
        assert_eq!(
            catalog
                .resolve(&ottomans, SoldierKind::Infantry, exists)
                .unwrap()
                .entity,
            "TUR_INFANTRY_1"
        );
        let mut poland = Country::new("POL");
        poland.primary_culture = Some("polish".to_owned());
        assert_eq!(
            catalog.representative(
                &poland,
                [UnitKind::Infantry, UnitKind::Infantry, UnitKind::Cavalry].into_iter()
            ),
            SoldierKind::Cavalry
        );
        let mounted = catalog
            .resolve(&poland, SoldierKind::Cavalry, exists)
            .unwrap();
        assert_eq!(mounted.entity, "POL_CAVALRY_1");
        assert_eq!(mounted.attachments[0].0, "Saddle_Node");
        assert!(!mounted.attachments[0].1.attachments.is_empty());
        assert!(
            catalog
                .resolve(&poland, SoldierKind::Artillery, exists)
                .is_some()
        );

        let archive = root.join("dlc/dlc003_winged_hussars_unit_pack/dlc003.zip");
        let list = Command::new("tar")
            .arg("-tf")
            .arg(&archive)
            .output()
            .unwrap();
        assert!(list.status.success());
        let files = String::from_utf8(list.stdout).unwrap();
        let definitions = files
            .lines()
            .filter(|path| is_soldier_definition(path))
            .map(|path| {
                let output = Command::new("tar")
                    .arg("-xOf")
                    .arg(&archive)
                    .arg(path)
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{path}");
                (path.to_owned(), output.stdout)
            });
        let enabled = SoldierCatalog::load(&content, definitions).unwrap();
        let mounted = enabled
            .resolve(&poland, SoldierKind::Cavalry, |rel| {
                files.lines().any(|p| p.eq_ignore_ascii_case(rel)) || exists(rel)
            })
            .unwrap();
        assert_eq!(mounted.entity, "POL_CAVALRY_1_hussar");
        assert!(mounted.mesh.to_ascii_lowercase().contains("whup"));
        assert!(mounted.animations.contains_key("attack"));
        assert!(!mounted.attachments.is_empty());
    }
}
