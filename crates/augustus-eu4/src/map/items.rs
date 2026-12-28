// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::{collections::BTreeMap, path::Path};

use jomini::text::{ObjectReader, ValueReader};

use crate::{content::ContentStack, script};

const MODELS: &str = "interface/assets/mapitems.gfx";
const ENTITIES: &str = "gfx/entities/mapitems.asset";
const ANIMATIONS: &str = "gfx/models/Mapitems/mapitemes_animation.asset";

pub(super) type Object<'a, 'b> = ObjectReader<'a, 'b, Utf8OrWindows1252>;
type Value<'a, 'b> = ValueReader<'a, 'b, Utf8OrWindows1252>;

pub struct Model {
    pub mesh: String,
    pub scale: f32,
    pub idle: Option<String>,
}

pub struct Frame {
    pub entity: String,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: f32,
}

pub(super) fn field<'a, 'b>(obj: &Object<'a, 'b>, key: &str) -> Option<Value<'a, 'b>> {
    obj.fields()
        .find(|(name, _, _)| name.read_str() == key)
        .map(|(_, _, value)| value)
}

pub(super) fn string(obj: &Object<'_, '_>, key: &str) -> Option<String> {
    field(obj, key)?.read_string().ok()
}

pub(super) fn objects<'a, 'b>(
    obj: &Object<'a, 'b>,
    key: &'static str,
) -> impl Iterator<Item = Object<'a, 'b>> + use<'a, 'b> {
    obj.fields().filter_map(move |(name, _, value)| {
        (name.read_str() == key)
            .then(|| value.read_object().ok())
            .flatten()
    })
}

pub(super) fn scale(obj: &Object<'_, '_>) -> f32 {
    string(obj, "scale")
        .and_then(|v| v.trim_end_matches('f').parse().ok())
        .unwrap_or(1.0)
}

pub(super) fn vector(obj: &Object<'_, '_>, key: &str) -> Option<[f32; 3]> {
    let array = field(obj, key)?.read_array().ok()?;
    let mut components = array.values().map(|v| v.read_string().ok()?.parse().ok());
    Some([
        components.next()??,
        components.next()??,
        components.next()??,
    ])
}

fn is_frame(name: &str) -> bool {
    name.starts_with("frame_top_") || name.starts_with("frame_bottom_")
}

/// 从摆位表读取可见的南北框架。位置和欧拉角保留原版坐标，渲染端负责转换。
pub fn frames(content: &ContentStack) -> Vec<Frame> {
    let Ok(file) = content.read("map/ambient_object.txt") else {
        return Vec::new();
    };
    let Ok(tape) = script::parse(&file) else {
        return Vec::new();
    };
    objects(&tape.eu4_reader(), "type")
        .filter_map(|group| {
            let entity = string(&group, "type").filter(|name| is_frame(name))?;
            let scale = scale(&group);
            Some(objects(&group, "object").filter_map(move |obj| {
                if string(&obj, "hidden_on_start").as_deref() == Some("yes") {
                    return None;
                }
                Some(Frame {
                    entity: entity.clone(),
                    position: vector(&obj, "position")?,
                    rotation: vector(&obj, "rotation").unwrap_or_default(),
                    scale,
                })
            }))
        })
        .flatten()
        .collect()
}

/// 将地图实体连到它的网格、缩放和 idle 骨骼动画。
pub fn models(content: &ContentStack) -> BTreeMap<String, Model> {
    let Ok(entities) = content.read(ENTITIES) else {
        return BTreeMap::new();
    };
    let Ok(models) = content.read(MODELS) else {
        return BTreeMap::new();
    };
    let (Ok(entities), Ok(tape)) = (script::parse(&entities), script::parse(&models)) else {
        return BTreeMap::new();
    };
    let definitions: BTreeMap<_, _> = objects(&tape.eu4_reader(), "objectTypes")
        .flat_map(|group| objects(&group, "pdxmesh"))
        .filter_map(|mesh| Some((string(&mesh, "name")?, mesh)))
        .collect();
    let animations = content.read(ANIMATIONS).ok();
    let clips = animations
        .as_ref()
        .and_then(|file| script::parse(file).ok());
    objects(&entities.eu4_reader(), "entity")
        .filter_map(|entity| {
            let name = string(&entity, "name").filter(|name| {
                matches!(name.as_str(), "selection" | "selection_navy") || is_frame(name)
            })?;
            let model = definitions.get(&string(&entity, "pdxmesh")?)?;
            let mesh = script::content_path(&field(model, "file")?, &models).ok()?;
            let idle = objects(&entity, "state")
                .find(|obj| string(obj, "name").as_deref() == Some("idle"))
                .and_then(|state| string(&state, "animation"))
                .and_then(|id| {
                    objects(model, "animation")
                        .find(|obj| string(obj, "id").as_deref() == Some(id.as_str()))
                })
                .and_then(|clip| string(&clip, "type"))
                .and_then(|name| {
                    objects(&clips.as_ref()?.eu4_reader(), "animation")
                        .find(|obj| string(obj, "name").as_deref() == Some(name.as_str()))
                })
                .and_then(|clip| {
                    script::content_path(&field(&clip, "file")?, animations.as_ref()?).ok()
                })
                .map(|path| {
                    if path.starts_with("gfx/") {
                        path
                    } else {
                        Path::new(ANIMATIONS)
                            .parent()
                            .expect("asset directory")
                            .join(path)
                            .to_string_lossy()
                            .replace('\\', "/")
                    }
                });
            Some((
                name,
                Model {
                    mesh,
                    scale: scale(model) * scale(&entity),
                    idle,
                },
            ))
        })
        .collect()
}
