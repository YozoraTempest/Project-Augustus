// SPDX-License-Identifier: GPL-3.0-only

//! 省名与州窗口入口的原版数据，所有书签共享一份。

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use crate::{
    Error,
    content::{ContentRoot, ContentStack},
    script,
};
use augustus_core::Country;
use jomini::text::ObjectReader;
use std::collections::{BTreeMap, BTreeSet};

type Object<'a, 'b> = ObjectReader<'a, 'b, Utf8OrWindows1252>;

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
    reforms: BTreeMap<String, [Option<bool>; 2]>,
}

impl Catalog {
    pub(super) fn load(
        content: &ContentRoot,
        stack: &ContentStack,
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
                                script::parse_modifier_value(
                                    &name.read_str(),
                                    &val.read_str().ok()?,
                                )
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
        let dlcs = crate::assets::load_dlcs(stack)?
            .entries
            .into_iter()
            .map(|d| d.name)
            .collect();
        for path in content.text_files("common/government_reforms")? {
            let file = content.read(path)?;
            let tape = script::parse(&file)?;
            for (key, _, val) in tape.eu4_reader().fields() {
                let Ok(body) = val.read_object() else {
                    continue;
                };
                let mut actions = [None; 2];
                read_actions(&body, &dlcs, &mut actions);
                if actions != [None; 2] {
                    catalog.reforms.insert(key.read_str().into_owned(), actions);
                }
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

    pub(super) fn actions(&self, reforms: &[String]) -> (bool, bool) {
        let mut flags = [false; 2];
        for r in reforms.iter().filter_map(|k| self.reforms.get(k)) {
            for (active, rule) in flags.iter_mut().zip(r) {
                if let Some(value) = rule {
                    *active = *value;
                }
            }
        }
        (flags[0], flags[1])
    }
}

fn read_actions(body: &Object, dlcs: &BTreeSet<String>, actions: &mut [Option<bool>; 2]) {
    for (key, _, val) in body.fields() {
        match key.read_str().as_ref() {
            flag @ ("has_pashas" | "has_janissaries") => {
                actions[usize::from(flag == "has_janissaries")] =
                    val.read_scalar().ok().and_then(|s| s.to_bool().ok());
            }
            "custom_attributes" => {
                if let Ok(block) = val.read_object() {
                    read_actions(&block, dlcs, actions);
                }
            }
            "conditional" => {
                if let Ok(block) = val.read_object()
                    && block
                        .fields()
                        .filter(|(k, _, _)| k.read_str() == "allow")
                        .all(|(_, _, v)| {
                            v.read_object().ok().and_then(|o| dlc_condition(&o, dlcs)) == Some(true)
                        })
                {
                    read_actions(&block, dlcs, actions);
                }
            }
            _ => {}
        }
    }
}

fn dlc_condition(body: &Object, dlcs: &BTreeSet<String>) -> Option<bool> {
    for (key, _, val) in body.fields() {
        let matches = match key.read_str().as_ref() {
            "has_dlc" => dlcs.contains(&val.read_string().ok()?),
            "NOT" => !dlc_condition(&val.read_object().ok()?, dlcs)?,
            _ => return None,
        };
        if !matches {
            return Some(false);
        }
    }
    Some(true)
}
