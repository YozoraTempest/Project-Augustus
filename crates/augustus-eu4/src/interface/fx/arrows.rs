// SPDX-License-Identifier: GPL-3.0-only

use std::{io::ErrorKind, path::Path};

use crate::{
    content::ContentStack,
    interface::{UiField, UiValue, value},
};

pub struct ArrowSpec {
    pub name: String,
    pub diffuse: String,
    pub normal: String,
    pub specular: String,
    pub effect_reference: String,
}

/// 从 arrows.gfx 解析箭头的效果与三张贴图。没有声明时返回空表。
pub fn load_map_arrows(content: &ContentStack) -> Result<Vec<ArrowSpec>, String> {
    let path = Path::new("interface/arrows.gfx");
    let file = match content.read(path) {
        Ok(file) => file,
        Err(crate::Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(error.to_string()),
    };
    let tape = jomini::TextTape::from_slice(&file.bytes).map_err(|error| error.to_string())?;
    let fields = value::read_root_fields(&tape, &mut value::Context::new(path))
        .map_err(|error| error.to_string())?;
    let lookup = |fields: Vec<UiField>, key: &str| {
        fields.into_iter().find_map(|field| match field.value {
            UiValue::Object(object) if field.key.eq_ignore_ascii_case(key) => Some(object),
            _ => None,
        })
    };
    let entries = lookup(fields, "objectTypes").ok_or("arrows.gfx 缺少 objectTypes")?;
    entries
        .into_iter()
        .filter(|field| field.key.eq_ignore_ascii_case("arrowType"))
        .map(|entry| {
            let UiValue::Object(fields) = entry.value else {
                return Err("arrowType 需要一个对象".into());
            };
            let property = |key: &str| {
                fields
                    .iter()
                    .find(|field| field.key.eq_ignore_ascii_case(key))
                    .and_then(|field| value::scalar_text(&field.value))
                    .ok_or_else(|| format!("arrows.gfx 的 arrowType 缺少 {key}"))
            };
            let name = property("name")?;
            let reference = property("effect")?;
            Ok(ArrowSpec {
                name,
                diffuse: property("texture")?,
                normal: property("normal")?,
                specular: property("specular")?,
                effect_reference: reference,
            })
        })
        .collect()
}
