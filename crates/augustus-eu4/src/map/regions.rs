// SPDX-License-Identifier: GPL-3.0-only

//! 面积区（area）提供省份名单，大区（region）给地图上的飞地命名。

use super::*;
use crate::encoding::Eu4Tape;
use crate::{content::ContentFile, script};
use jomini::{TextTape, TextToken};

#[derive(Debug, Default)]
pub(crate) struct LabelRegions {
    pub(super) areas: BTreeMap<u32, u32>,
    per_province: Vec<u32>,
    keys: Vec<String>,
    area_keys: Vec<String>,
    members: Vec<Vec<u32>>,
}

pub(super) fn areas(bytes: &[u8]) -> Result<(BTreeMap<u32, u32>, Vec<String>), String> {
    let tape = TextTape::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut provinces = BTreeMap::new();
    let mut keys = vec![String::new()];
    let mut depth = 0;
    let mut key = String::new();
    for token in tape.tokens() {
        match token {
            TextToken::Unquoted(s) | TextToken::Quoted(s) if depth == 0 => {
                key = crate::encoding::decode_eu4_text(s.as_bytes()).into_owned()
            }
            TextToken::Array { .. } | TextToken::Object { .. } => {
                if depth == 0 {
                    keys.push(std::mem::take(&mut key));
                }
                depth += 1;
            }
            TextToken::End(_) => depth -= 1,
            TextToken::Unquoted(s) | TextToken::Quoted(s) if depth == 1 => {
                if let Some(id) = s.to_u64().ok().and_then(|v| u32::try_from(v).ok()) {
                    provinces.insert(id, (keys.len() - 1) as u32);
                }
            }
            _ => {}
        }
    }
    Ok((provinces, keys))
}

impl LabelRegions {
    pub(crate) fn load(
        content: &ContentRoot,
        area: &str,
        region: &str,
        count: usize,
    ) -> Result<Self, Error> {
        let optional = |name: &str| match content.read(Path::new("map").join(name)) {
            Ok(file) => Ok(Some(file)),
            Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                Ok(None)
            }
            Err(e) => Err(e),
        };
        let Some(area) = optional(area)? else {
            return Ok(Self::default());
        };
        let (areas, names) = areas(&area.bytes).map_err(|e| Error::invalid(area.path, e))?;
        let mut members = vec![Vec::new(); names.len()];
        for (&id, &area) in &areas {
            members[area as usize].push(id);
        }
        let mut result = Self {
            areas,
            members,
            ..Default::default()
        };
        if let Some(file) = optional(region)? {
            result.bind_regions(&file, &names, count)?;
        }
        result.area_keys = names;
        Ok(result)
    }

    fn bind_regions(
        &mut self,
        file: &ContentFile,
        areas: &[String],
        count: usize,
    ) -> Result<(), Error> {
        let tape = script::parse(file)?;
        let mut by_area = BTreeMap::new();
        self.keys.push(String::new());
        for (name, _, v) in tape.eu4_reader().fields() {
            let region = self.keys.len() as u32;
            self.keys.push(name.read_string());
            let bad = |e: jomini::DeserializeError| Error::invalid(&file.path, e.to_string());
            for (field, _, list) in v.read_object().map_err(bad)?.fields() {
                if field.read_str() != "areas" {
                    continue;
                }
                for item in list.read_array().map_err(bad)?.values() {
                    by_area.insert(item.read_string().map_err(bad)?, region);
                }
            }
        }
        let area_regions: Vec<_> = areas
            .iter()
            .map(|k| by_area.get(k).copied().unwrap_or(0))
            .collect();
        self.per_province.resize(count, 0);
        for (&p, &area) in &self.areas {
            if let Some(slot) = self.per_province.get_mut(p as usize) {
                *slot = area_regions[area as usize];
            }
        }
        Ok(())
    }

    pub(crate) fn province_regions(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.per_province
            .iter()
            .enumerate()
            .filter_map(|(province, &region)| (region != 0).then_some((province as u32, region)))
    }

    pub(crate) fn province_keys(&self, province: u32) -> (Option<&str>, Option<&str>) {
        let area = self
            .areas
            .get(&province)
            .and_then(|i| self.area_keys.get(*i as usize));
        (area.map(String::as_str), self.key(self.region(province)))
    }

    pub(crate) fn area_members(&self, id: u32) -> &[u32] {
        self.areas
            .get(&id)
            .and_then(|a| self.members.get(*a as usize))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub(super) fn region(&self, province: u32) -> u32 {
        self.per_province
            .get(province as usize)
            .copied()
            .unwrap_or(0)
    }

    pub(super) fn key(&self, region: u32) -> Option<&str> {
        self.keys
            .get(region as usize)
            .map(String::as_str)
            .filter(|k| !k.is_empty())
    }
}
