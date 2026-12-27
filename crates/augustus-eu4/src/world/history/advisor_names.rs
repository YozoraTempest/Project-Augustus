// SPDX-License-Identifier: GPL-3.0-only

use super::{
    BTreeMap, ContentFile, ContentRoot, Error, Eu4Tape, ObjectReader, Utf8OrWindows1252, script,
};
use std::path::Path;

type Pool = [Vec<String>; 3];

#[derive(Debug, Clone, Default)]
pub(super) struct Pools {
    pub countries: BTreeMap<String, Pool>,
    pub cultures: BTreeMap<String, Pool>,
}

fn names(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<Pool, Error> {
    let mut out = Pool::default();
    for (field, op, value) in object.fields() {
        let key = field.read_str();
        let index = match key.as_ref() {
            "male_names" => 0,
            "female_names" => 1,
            "leader_names" | "dynasty_names" => 2,
            "monarch_names" => {
                script::equal(file, op, &key)?;
                let list = value
                    .read_object()
                    .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                for (name, _, weight) in list.fields() {
                    let name = name.read_str();
                    let first = name.split('#').next().unwrap_or_default().trim();
                    if !first.is_empty() {
                        let female = weight.read_str().is_ok_and(|w| w.starts_with('-'));
                        out[usize::from(female)].push(first.to_owned());
                    }
                }
                continue;
            }
            _ => continue,
        };
        script::equal(file, op, &key)?;
        let list = value
            .read_array()
            .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
        for name in list.values() {
            let name = super::text_value(file, &name, &key)?;
            if !name.trim().is_empty() {
                out[index].push(name);
            }
        }
    }
    Ok(out)
}

pub(super) fn load(content: &ContentRoot) -> Result<Pools, Error> {
    let mut pools = Pools::default();
    let culture_files = match content.text_files("common/cultures") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Vec::new()
        }
        Err(error) => return Err(error),
    };
    for path in culture_files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (_, _, value) in tape.eu4_reader().fields() {
            let Ok(group) = value.read_object() else {
                continue;
            };
            let defaults = names(&file, &group)?;
            for (key, _, value) in group.fields() {
                if key.read_str().ends_with("_names") {
                    continue;
                }
                let Ok(culture) = value.read_object() else {
                    continue;
                };
                let mut pool = names(&file, &culture)?;
                for (list, fallback) in pool.iter_mut().zip(&defaults) {
                    if list.is_empty() {
                        list.clone_from(fallback);
                    }
                }
                pools.cultures.insert(key.read_string(), pool);
            }
        }
    }
    for path in content.text_files("common/country_tags")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (tag, _, value) in tape.eu4_reader().fields() {
            let relative = script::content_path(&value, &file)?;
            if !Path::new(&relative).starts_with("countries") {
                return Err(Error::invalid(
                    &file.path,
                    "expected a countries/ definition path",
                ));
            }
            let definition = content.read(Path::new("common").join(relative))?;
            let tape = script::parse(&definition)?;
            pools
                .countries
                .insert(tag.read_string(), names(&definition, &tape.eu4_reader())?);
        }
    }
    Ok(pools)
}
