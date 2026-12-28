// SPDX-License-Identifier: GPL-3.0-only

//! Resolve visible ambient landmarks during opening, leaving mesh uploads to the map view.

use crate::encoding::Eu4Tape;
use std::{collections::BTreeMap, path::Path};

use super::items::{Object, field, objects, scale, string, vector};
use crate::{
    Error,
    content::{ContentFile, ContentStack},
    script,
    world::OpeningWorld,
};

#[derive(Clone)]
pub struct ModelDef {
    pub file: String,
    pub scale: f32,
    pub layer_id: String,
    pub animation: String,
    pub animation_layer_id: String,
}

#[derive(Clone)]
pub struct Landmark {
    pub model: String,
    pub host: i64,
    pub site: [f32; 4],
    pub landmark_scale: f32,
    pub ambient: bool,
}

#[derive(Default)]
pub struct Landmarks {
    pub tiles: BTreeMap<(i32, i32), Vec<Landmark>>,
    pub urban: BTreeMap<i64, Vec<Landmark>>,
    pub models: BTreeMap<String, ModelDef>,
    pub routes: Vec<Vec<[f32; 2]>>,
    pub graphics: BTreeMap<String, f32>,
}

#[path = "landmark_trade.rs"]
mod trade;

// List through the merged stack so replace_paths and same-path overrides apply
// before processing distinct files in mount order.
fn definitions(
    stack: &ContentStack,
    directory: &str,
    extension: &str,
    matches: impl Fn(&str) -> bool,
) -> Result<Vec<ContentFile>, Error> {
    let mut files = Vec::new();
    for path in stack.list_files(directory, extension, false)? {
        if path
            .file_name()
            .is_some_and(|s| matches(&s.to_string_lossy().to_ascii_lowercase()))
        {
            files.push(stack.read(path)?);
        }
    }
    files.sort_by_key(|file| {
        stack
            .layers()
            .iter()
            .position(|layer| layer.id == file.layer_id)
    });
    Ok(files)
}

fn models(stack: &ContentStack) -> Result<BTreeMap<String, ModelDef>, Error> {
    let pyramids = "gfx/models/Buildings/Muslim/pyramids.mesh";
    let mut entities = BTreeMap::from([(
        "pyramids".into(),
        ModelDef {
            file: pyramids.into(),
            scale: 1.0,
            layer_id: stack
                .resolve(pyramids)
                .map(|source| source.layer_id)
                .unwrap_or_default(),
            animation: String::new(),
            animation_layer_id: String::new(),
        },
    )]);
    let mut animations = BTreeMap::new();
    for path in [
        "gfx/models/animated_mapobjects/ambient_objects_animation.asset",
        "gfx/models/Mapitems/mapitemes_animation.asset",
    ] {
        let Ok(file) = stack.read(path) else { continue };
        let tape = script::parse(&file)?;
        for clip in objects(&tape.eu4_reader(), "animation") {
            if let (Some(name), Some(value)) = (string(&clip, "name"), field(&clip, "file")) {
                let path_to_clip = script::content_path(&value, &file)?;
                let path_to_clip = if path_to_clip.starts_with("gfx/") {
                    path_to_clip
                } else {
                    format!(
                        "{}/{}",
                        Path::new(path).parent().unwrap().display(),
                        path_to_clip
                    )
                    .replace('\\', "/")
                };
                if let Ok(source) = stack.resolve(&path_to_clip) {
                    animations.insert(name, (path_to_clip, source.layer_id));
                }
            }
        }
    }
    let mut meshes = BTreeMap::new();
    for file in definitions(stack, "interface/assets", "gfx", |name| {
        name.contains("ambient_objects") || matches!(name, "mapitems.gfx" | "buildings.gfx")
    })? {
        let tape = script::parse(&file)?;
        for group in objects(&tape.eu4_reader(), "objectTypes") {
            for mesh in objects(&group, "pdxmesh") {
                if let (Some(name), Some(path)) = (string(&mesh, "name"), field(&mesh, "file")) {
                    let file_path = script::content_path(&path, &file)?;
                    let layer_id = stack
                        .resolve(&file_path)
                        .map_or_else(|_| file.layer_id.clone(), |source| source.layer_id);
                    let clips = objects(&mesh, "animation")
                        .filter_map(|clip| Some((string(&clip, "id")?, string(&clip, "type")?)))
                        .collect::<BTreeMap<_, _>>();
                    meshes.insert(
                        name,
                        (
                            ModelDef {
                                file: file_path,
                                scale: scale(&mesh),
                                layer_id,
                                animation: String::new(),
                                animation_layer_id: String::new(),
                            },
                            clips,
                        ),
                    );
                }
            }
        }
    }
    let mut declarations = BTreeMap::new();
    for file in definitions(stack, "gfx/entities", "asset", |name| {
        name.starts_with("ambient_object") || matches!(name, "mapitems.asset" | "buildings.asset")
    })? {
        let tape = script::parse(&file)?;
        for entity in objects(&tape.eu4_reader(), "entity") {
            let Some(name) = string(&entity, "name") else {
                continue;
            };
            let idle = objects(&entity, "state")
                .find(|state| string(state, "name").as_deref() == Some("idle"))
                .and_then(|state| string(&state, "animation"));
            declarations.insert(
                name,
                (
                    string(&entity, "pdxmesh"),
                    string(&entity, "clone"),
                    idle,
                    scale(&entity),
                ),
            );
        }
    }
    for name in declarations.keys() {
        let mut key = name;
        let mut idle = None;
        let mut mesh = None;
        let mut factor = 1.0;
        for _ in 0..declarations.len() {
            let Some((own_mesh, parent, own_idle, entity_scale)) = declarations.get(key) else {
                break;
            };
            idle = idle.or(own_idle.as_ref());
            mesh = mesh.or(own_mesh.as_ref());
            factor *= entity_scale;
            let Some(parent) = parent else { break };
            key = parent;
        }
        let Some((model, clips)) = mesh.and_then(|mesh| meshes.get(mesh)) else {
            continue;
        };
        let mut model = model.clone();
        model.scale *= factor;
        if let Some((path, layer)) = idle
            .and_then(|id| clips.get(id))
            .and_then(|clip| animations.get(clip))
        {
            model.animation.clone_from(path);
            model.animation_layer_id.clone_from(layer);
        }
        entities.insert(name.clone(), model);
    }
    Ok(entities)
}

fn aliases(obj: &Object<'_, '_>, province: i64, homes: &mut BTreeMap<String, i64>) {
    for (key, _, value) in obj.fields() {
        if key.read_str() == "show_ambient_object" {
            if let Ok(name) = value.read_string() {
                homes.insert(name, province);
            }
        } else if let Ok(child) = value.read_object() {
            aliases(&child, province, homes);
        }
    }
}

fn project_homes(stack: &ContentStack) -> Result<BTreeMap<String, i64>, Error> {
    let mut homes = BTreeMap::new();
    for file in definitions(stack, "common/great_projects", "txt", |_| true)? {
        let tape = script::parse(&file)?;
        for (name, _, value) in tape.eu4_reader().fields() {
            if let Ok(project) = value.read_object()
                && let Some(id) = string(&project, "start").and_then(|s| s.parse().ok())
            {
                homes.insert(name.read_string(), id);
                aliases(&project, id, &mut homes);
            }
        }
    }
    Ok(homes)
}

impl Landmarks {
    pub fn read_from_stack(stack: &ContentStack, world: &OpeningWorld) -> Result<Self, Error> {
        let mut index = Self::default();
        let entities = models(stack)?;
        let homes = project_homes(stack)?;
        let map = world.map();
        let dimensions = map.summary();
        for (name, model) in &entities {
            if name.ends_with("_port")
                || name.contains("_traderoute_")
                || matches!(
                    name.as_str(),
                    "flag" | "capital_indicator" | "tradenode" | "tradenode_terrain" | "coin"
                )
                || matches!(
                    name.as_str(),
                    "construction_building"
                        | "construction_military"
                        | "construction_navalmilitary"
                )
            {
                index.models.insert(name.clone(), model.clone());
            }
        }
        trade::populate(&mut index, stack, world)?;
        let file = stack.read("map/ambient_object.txt")?;
        let tape = script::parse(&file)?;
        for group in objects(&tape.eu4_reader(), "type") {
            let Some(name) = string(&group, "type") else {
                continue;
            };
            let Some(model) = entities.get(&name) else {
                continue;
            };
            index.models.insert(name.clone(), model.clone());
            let kind = name
                .strip_prefix("nammi2_")
                .or_else(|| name.strip_prefix("nammi_"))
                .unwrap_or(&name);
            let kind = kind.strip_suffix("_entity").unwrap_or(kind);
            let project = if kind == "pyramids" {
                "pyramid_of_cheops"
            } else {
                kind
            };
            let landmark_scale = model.scale * scale(&group);
            let ambient = string(&group, "use_animation").as_deref() == Some("yes");
            for obj in objects(&group, "object") {
                if string(&obj, "hidden_on_start").as_deref() != Some("no") {
                    continue;
                }
                let (Some(site), Some([x, y, z]), Some([_, yaw, _])) = (
                    string(&obj, "name"),
                    vector(&obj, "position"),
                    vector(&obj, "rotation"),
                ) else {
                    continue;
                };
                let x = x.rem_euclid(dimensions.width as f32);
                let z = dimensions.height as f32 - z;
                let host = if ambient || matches!(kind, "mount_fuji" | "old_faithful_geyser") {
                    0
                } else if let Some(&id) = homes
                    .get(&site)
                    .or_else(|| homes.get(project))
                    .filter(|&&id| id != 0)
                {
                    id
                } else if z < 0.0 {
                    -1
                } else {
                    map.province_at(x as u32, z as u32)
                        .map(|id| i64::from(id.unwrap_or_default()))
                        .unwrap_or(-1)
                };
                let row = Landmark {
                    model: name.clone(),
                    host,
                    site: [x, z, y, -yaw.to_radians()],
                    landmark_scale,
                    ambient,
                };
                if host > 0 {
                    index.urban.entry(host).or_default().push(row.clone());
                }
                index
                    .tiles
                    .entry(((x / 128.) as i32, (z / 128.) as i32))
                    .or_default()
                    .push(row);
            }
        }
        Ok(index)
    }
}
