// SPDX-License-Identifier: GPL-3.0-only

//! Resolve visible ambient landmarks during opening, leaving mesh uploads to the map view.

use std::collections::BTreeMap;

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
}

#[derive(Clone)]
pub struct Landmark {
    pub model: String,
    pub host: i64,
    pub site: [f32; 4],
    pub landmark_scale: f32,
}

#[derive(Default)]
pub struct Landmarks {
    pub tiles: BTreeMap<(i32, i32), Vec<Landmark>>,
    pub urban: BTreeMap<i64, Vec<Landmark>>,
    pub models: BTreeMap<String, ModelDef>,
}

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
        },
    )]);
    let mut meshes = BTreeMap::new();
    for file in definitions(stack, "interface/assets", "gfx", |name| {
        name.contains("ambient_objects")
    })? {
        let tape = script::parse(&file)?;
        for group in objects(&tape.windows1252_reader(), "objectTypes") {
            for mesh in objects(&group, "pdxmesh") {
                if let (Some(name), Some(path)) = (string(&mesh, "name"), field(&mesh, "file")) {
                    meshes.insert(
                        name,
                        ModelDef {
                            file: script::content_path(&path, &file)?,
                            scale: scale(&mesh),
                            layer_id: file.layer_id.clone(),
                        },
                    );
                }
            }
        }
    }
    for file in definitions(stack, "gfx/entities", "asset", |name| {
        name.starts_with("ambient_object_")
    })? {
        let tape = script::parse(&file)?;
        for entity in objects(&tape.windows1252_reader(), "entity") {
            if let (Some(name), Some(mesh)) = (string(&entity, "name"), string(&entity, "pdxmesh"))
                && let Some(model) = meshes.get(&mesh)
            {
                entities.insert(name, model.clone());
            }
        }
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
        for (name, _, value) in tape.windows1252_reader().fields() {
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
        let file = stack.read("map/ambient_object.txt")?;
        let tape = script::parse(&file)?;
        for group in objects(&tape.windows1252_reader(), "type") {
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
                let host = if matches!(kind, "mount_fuji" | "old_faithful_geyser") {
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
