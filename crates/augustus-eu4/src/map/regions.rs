// SPDX-License-Identifier: GPL-3.0-only

//! 面积区（area）提供省份名单，大区（region）给地图上的飞地命名。

use super::*;
use crate::encoding::Eu4Tape;
use crate::{content::ContentFile, script};
use jomini::{TextTape, TextToken};

#[derive(Debug, Default)]
pub struct DeclaredArea {
    pub first_province: Option<u32>,
    pub provinces: Vec<u32>,
}

#[derive(Debug, Default)]
pub(crate) struct LabelRegions {
    pub(super) areas: BTreeMap<u32, u32>,
    per_province: Vec<u32>,
    pub(crate) monsoons: BTreeMap<u32, Vec<augustus_core::climate::SeasonWindow>>,
    keys: Vec<String>,
    area_keys: Vec<String>,
    members: Vec<Vec<u32>>,
    declared: Vec<DeclaredArea>,
}

pub(super) fn areas(bytes: &[u8]) -> Result<(BTreeMap<u32, u32>, Vec<String>), String> {
    let parsed = parse_areas(bytes)?;
    Ok((parsed.areas, parsed.area_keys))
}

fn parse_areas(bytes: &[u8]) -> Result<LabelRegions, String> {
    let mut declared = vec![DeclaredArea::default()];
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
                    declared.push(DeclaredArea::default());
                    keys.push(std::mem::take(&mut key));
                }
                depth += 1;
            }
            TextToken::End(_) => depth -= 1,
            TextToken::Unquoted(s) | TextToken::Quoted(s) if depth == 1 => {
                if let Some(id) = s.to_u64().ok().and_then(|v| u32::try_from(v).ok()) {
                    let area = &mut declared[keys.len() - 1];
                    area.first_province.get_or_insert(id);
                    area.provinces.push(id);
                    provinces.insert(id, (keys.len() - 1) as u32);
                }
            }
            _ => {}
        }
    }
    Ok(LabelRegions {
        areas: provinces,
        area_keys: keys,
        declared,
        ..Default::default()
    })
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
        let mut result = parse_areas(&area.bytes).map_err(|e| Error::invalid(area.path, e))?;
        let mut members = vec![Vec::new(); result.area_keys.len()];
        for (&id, &area) in &result.areas {
            members[area as usize].push(id);
        }
        result.members = members;
        if let Some(file) = optional(region)? {
            result.bind_regions(&file, count)?;
        }
        Ok(result)
    }

    fn bind_regions(&mut self, file: &ContentFile, count: usize) -> Result<(), Error> {
        let tape = script::parse(file)?;
        let mut by_area = BTreeMap::new();
        self.keys.push(String::new());
        for (name, _, v) in tape.eu4_reader().fields() {
            let region = self.keys.len() as u32;
            self.keys.push(name.read_string());
            let bad = |e: jomini::DeserializeError| Error::invalid(&file.path, e.to_string());
            for (field, _, list) in v.read_object().map_err(bad)?.fields() {
                if field.read_str() == "monsoon" {
                    let dates = list
                        .read_array()
                        .map_err(bad)?
                        .values()
                        .map(|item| item.read_string().map_err(bad))
                        .collect::<Result<Vec<_>, _>>()?;
                    let [start, end] = dates.as_slice() else {
                        return Err(Error::invalid(&file.path, "expected two monsoon dates"));
                    };
                    self.monsoons.entry(region).or_default().push(
                        super::seasons::window(start, end)
                            .map_err(|err| Error::invalid(&file.path, err))?,
                    );
                    continue;
                }
                if field.read_str() != "areas" {
                    continue;
                }
                for item in list.read_array().map_err(bad)?.values() {
                    by_area.insert(item.read_string().map_err(bad)?, region);
                }
            }
        }
        let area_regions: Vec<_> = self
            .area_keys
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

    /// 与按省号排序的 area_members 分开，保留脚本作用域所需的声明顺序。
    pub(crate) fn into_declared_areas(self) -> BTreeMap<String, DeclaredArea> {
        self.area_keys
            .into_iter()
            .zip(self.declared)
            .skip(1)
            .collect()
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
