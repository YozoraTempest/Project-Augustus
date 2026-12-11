// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use augustus_core::{Army, Country};
use augustus_eu4::{
    Error,
    assets::soldiers::{
        SoldierCatalog, SoldierKind, SoldierModel, flag_uniform_colors, is_soldier_definition,
    },
    content::ContentStack,
    world::OpeningWorld,
};
use godot::{
    classes::{Image, Os, ZipReader, image::Format, os::SystemDir},
    prelude::*,
};

#[derive(Default)]
pub(crate) struct SoldierAssets {
    catalog: SoldierCatalog,
    content: Option<std::sync::Arc<ContentStack>>,
    paths: BTreeMap<String, Source>,
    archives: Vec<Gd<ZipReader>>,
}

enum Source {
    Directory(PathBuf),
    Archive(usize, String),
}

pub(crate) type ModelIdentity = (SoldierKind, usize);

impl SoldierAssets {
    pub(crate) fn load(content: std::sync::Arc<ContentStack>) -> Result<Self, Error> {
        let mut assets = Self::default();
        for (folder, ext) in [
            ("gfx/models", "mesh"),
            ("gfx/models", "anim"),
            ("gfx/models", "dds"),
            ("gfx/flags", "tga"),
        ] {
            for path in content.list_files(folder, ext, true)? {
                let key = path
                    .to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase();
                assets.paths.insert(key, Source::Directory(path));
            }
        }
        let mut definitions = Vec::new();
        let documents = Os::singleton().get_system_dir(SystemDir::DOCUMENTS);
        for relative in
            crate::soldier_dlc::active_archives(&content, Path::new(&documents.to_string()))?
        {
            let Some(path) = crate::asset_bridge::normalize_relative_path(&relative) else {
                continue;
            };
            let source = match content.resolve(&path) {
                Ok(source) => source,
                Err(Error::Read { source, .. })
                    if source.kind() == std::io::ErrorKind::NotFound =>
                {
                    continue;
                }
                Err(error) => {
                    godot_warn!("Could not resolve DLC archive {}: {error}", path.display());
                    continue;
                }
            };
            let file = source.source_path;
            let mut archive = ZipReader::new_gd();
            if archive.open(&GString::from(file.to_string_lossy().as_ref()))
                != godot::global::Error::OK
            {
                continue;
            }
            let index = assets.archives.len();
            for entry in archive.get_files().as_slice() {
                let relative = entry.to_string();
                if is_soldier_definition(&relative) {
                    definitions.push((relative.clone(), archive.read_file(entry).to_vec()));
                }
                if relative.starts_with("gfx/") && !relative.ends_with('/') {
                    assets.paths.insert(
                        relative.to_ascii_lowercase(),
                        Source::Archive(index, relative),
                    );
                }
            }
            assets.archives.push(archive);
        }
        assets.catalog = SoldierCatalog::load(&content, definitions)?;
        assets.content = Some(content);
        Ok(assets)
    }

    pub(crate) fn kind_and_level(&self, country: &Country, army: &Army) -> ModelIdentity {
        let kind = self.catalog.representative(
            country,
            army.regiments
                .iter()
                .filter(|r| r.strength > 0)
                .map(|r| r.kind),
        );
        (kind, self.catalog.level(country.mil_tech))
    }

    pub(crate) fn spec(&self, country: &Country, army: &Army) -> Option<VarDictionary> {
        let (kind, _) = self.kind_and_level(country, army);
        let model = self.catalog.resolve(country, kind, |file| {
            self.paths.contains_key(&file.to_ascii_lowercase())
        })?;
        let mut result = encode_model(&model);
        let flag_path = format!("gfx/flags/{}.tga", country.tag());
        let colors: Array<Color> = self
            .catalog
            .colors(country.tag(), || self.flag_colors(&flag_path))
            .into_iter()
            .map(|[r, g, b]| {
                Color::from_rgb(
                    f32::from(r) / 255.0,
                    f32::from(g) / 255.0,
                    f32::from(b) / 255.0,
                )
            })
            .collect();
        result.set("colors", &colors);
        result.set("flag", flag_path.as_str());
        Some(result)
    }

    fn flag_colors(&self, path: &str) -> Option<[[u8; 3]; 3]> {
        let bytes = self.bytes(path);
        if bytes.is_empty() {
            return None;
        }
        let mut image = Image::new_gd();
        if image.load_tga_from_buffer(&bytes) != godot::global::Error::OK {
            return None;
        }
        image.convert(Format::RGB8);
        let pixels = image.get_data();
        Some(flag_uniform_colors(
            pixels
                .as_slice()
                .chunks_exact(3)
                .map(|rgb| [rgb[0], rgb[1], rgb[2]]),
        ))
    }

    pub(crate) fn bytes(&self, relative: &str) -> PackedByteArray {
        let normalized = relative.replace('\\', "/").to_ascii_lowercase();
        match self.paths.get(&normalized) {
            Some(Source::Directory(path)) => self
                .content
                .as_ref()
                .and_then(|content| content.read(path).ok())
                .map_or_else(PackedByteArray::new, |file| {
                    PackedByteArray::from(file.bytes.as_slice())
                }),
            Some(Source::Archive(index, entry)) => self.archives[*index]
                .clone()
                .read_file(&GString::from(entry.as_str())),
            None => PackedByteArray::new(),
        }
    }

    /// 写入地图层刷新所需的轻量状态；不加载网格或构造整军面板。
    pub(crate) fn marker_fields(&self, row: &mut VarDictionary, world: &OpeningWorld, army: &Army) {
        if let Some(country) = world.state().country(&army.country) {
            let (kind, level) = self.kind_and_level(country, army);
            row.set(
                "model_key",
                format!(
                    "{}:{}:{}:{}:{}",
                    army.country,
                    level,
                    kind.id(),
                    country.primary_culture.as_deref().unwrap_or_default(),
                    country.religion.as_deref().unwrap_or_default()
                )
                .as_str(),
            );
        }
        let side = army
            .battle_id()
            .and_then(|id| world.state().battle(id))
            .and_then(|battle| (0..2).find(|&side| battle.side_armies(side).contains(&army.id())));
        let state = if let Some(side) = side {
            row.set("battle_side", ["attacker", "defender"][side]);
            "attack"
        } else if army.is_retreating() {
            "retreat"
        } else if army.movement.is_some() {
            "walk"
        } else {
            "idle"
        };
        row.set("model_state", state);
        if let Some(movement) = &army.movement {
            row.set(
                "destination_position",
                crate::movement::anchor(world, movement.current_leg().to),
            );
        }
    }
}

fn encode_model(model: &SoldierModel) -> VarDictionary {
    let mut result = VarDictionary::new();
    result.set("entity", model.entity.as_str());
    result.set("mesh", model.mesh.as_str());
    result.set("scale", model.scale);
    let mut animations = VarDictionary::new();
    for (key, path) in &model.animations {
        animations.set(key.as_str(), path.as_str());
    }
    result.set("animations", &animations);
    let attachments: Array<VarDictionary> = model
        .attachments
        .iter()
        .map(|(node, model)| {
            let mut result = encode_model(model);
            result.set("node", node.as_str());
            result
        })
        .collect();
    result.set("attachments", &attachments);
    let materials: Array<VarDictionary> = model
        .materials
        .iter()
        .map(|material| {
            let mut row = VarDictionary::new();
            row.set("index", i64::from(material.index));
            for (key, path) in [
                ("diffuse", &material.diffuse),
                ("normal", &material.normal),
                ("specular", &material.specular),
            ] {
                if let Some(path) = path {
                    let path = if path.starts_with("gfx/") {
                        path.clone()
                    } else {
                        Path::new(&model.mesh)
                            .parent()
                            .unwrap_or(Path::new(""))
                            .join(path)
                            .to_string_lossy()
                            .replace('\\', "/")
                    };
                    row.set(key, path.as_str());
                }
            }
            row
        })
        .collect();
    result.set("materials", &materials);
    result
}
