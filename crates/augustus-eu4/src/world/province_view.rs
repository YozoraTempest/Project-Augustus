// SPDX-License-Identifier: GPL-3.0-only

//! 省名与州窗口入口的原版数据，所有书签共享一份。

use crate::encoding::Eu4Tape;
use crate::{Error, content::ContentRoot, script};
use augustus_core::Country;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub(super) struct Catalog {
    pub cultures: BTreeMap<String, String>,
    pub geography: super::geography::Attributes,
    pub colonial_regions: BTreeMap<u32, String>,
    pub colonial_declarations: Vec<(String, super::colonies::Region)>,
    pub colonial_modifiers:
        BTreeMap<String, Vec<(augustus_core::ModifierKey, augustus_core::ModifierValue)>>,
    pub modifier_pictures: BTreeMap<String, String>,
    names: BTreeMap<String, BTreeMap<u32, String>>,
}

impl Catalog {
    pub(super) fn load(
        content: &ContentRoot,
        geography: super::geography::Attributes,
    ) -> Result<Self, Error> {
        let mut catalog = Self {
            cultures: super::ideas::culture_groups(content)?,
            geography,
            ..Self::default()
        };
        super::colonies::load_regions(content, &mut catalog)?;
        for folder in ["common/static_modifiers", "common/event_modifiers"] {
            for path in content.text_files(folder)? {
                let file = content.read(path)?;
                let tape = script::parse(&file)?;
                for (key, _, value) in tape.eu4_reader().fields() {
                    let Ok(body) = value.read_object() else {
                        continue;
                    };
                    let key = key.read_str().into_owned();
                    if folder == "common/static_modifiers"
                        && matches!(key.as_str(), "large_colonial_nation" | "subject_nation")
                    {
                        let modifiers = body
                            .fields()
                            .filter_map(|(name, _, val)| {
                                use super::static_modifiers::{self, StaticBinding};
                                let name = name.read_str();
                                if key == "subject_nation"
                                    && !matches!(
                                        static_modifiers::country(&key, &name)?,
                                        StaticBinding::Settlement(_) | StaticBinding::Modifier(_)
                                    )
                                {
                                    return None;
                                }
                                static_modifiers::parse_value(&name, &val.read_str().ok()?)
                            })
                            .collect();
                        catalog.colonial_modifiers.insert(key.clone(), modifiers);
                    }
                    if let Some(picture) = body.fields().find_map(|(field, _, val)| {
                        (field.read_str() == "picture")
                            .then(|| val.read_string().ok())
                            .flatten()
                    }) {
                        catalog.modifier_pictures.insert(key, picture);
                    } else {
                        catalog.modifier_pictures.remove(&key);
                    }
                }
            }
        }
        for path in content.text_files("common/province_names")? {
            let file = content.read(&path)?;
            let tape = script::parse(&file)?;
            let mut names = BTreeMap::new();
            for (key, _, val) in tape.eu4_reader().fields() {
                let Ok(id) = key.read_str().parse::<u32>() else {
                    continue;
                };
                let name = val
                    .read_string()
                    .ok()
                    .or_else(|| val.read_array().ok()?.values().next()?.read_string().ok());
                if let Some(name) = name.filter(|s| !s.is_empty()) {
                    names.insert(id, name);
                }
            }
            if let Some(key) = path.file_stem().and_then(|n| n.to_str()) {
                catalog.names.insert(key.to_owned(), names);
            }
        }
        Ok(catalog)
    }

    pub(super) fn name(&self, owner: &Country, id: u32) -> Option<&str> {
        let culture = owner.primary_culture.as_deref();
        [
            Some(owner.tag()),
            culture,
            culture.and_then(|c| self.cultures.get(c).map(String::as_str)),
        ]
        .into_iter()
        .flatten()
        .find_map(|k| self.names.get(k)?.get(&id).map(String::as_str))
    }
}
