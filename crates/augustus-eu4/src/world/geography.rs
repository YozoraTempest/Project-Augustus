// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use std::{collections::BTreeMap, path::Path};

use augustus_core::{Province, ProvinceKind};

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

#[derive(Debug, Default)]
pub(super) struct Attributes {
    pub weather: augustus_core::climate::ClimateRules,
    pub superregions: BTreeMap<String, String>,
    pub continents: BTreeMap<u32, String>,
    pub mainland_seeds: Vec<u32>,
}

pub(super) fn apply(
    content: &ContentRoot,
    provinces: &mut BTreeMap<u32, Province>,
) -> Result<(crate::map::regions::LabelRegions, Attributes), Error> {
    let file = content.read("map/default.map")?;
    let tape = script::parse(&file)?;
    let mut climate = None;
    let mut seasons = None;
    let mut monsoon = BTreeMap::new();
    let mut continent = None;
    let mut superregion = None;
    let (mut area, mut region) = ("area.txt".to_owned(), "region.txt".to_owned());
    for (key, operator, value) in tape.eu4_reader().fields() {
        let name = key.read_str();
        let kind = match name.as_ref() {
            "sea_starts" => ProvinceKind::Sea,
            "lakes" => ProvinceKind::Lake,
            "area" | "region" => {
                script::equal(&file, operator, &name)?;
                *(if name == "area" {
                    &mut area
                } else {
                    &mut region
                }) = script::content_path(&value, &file)?;
                continue;
            }
            "seasons" => {
                script::equal(&file, operator, &name)?;
                seasons = Some(script::content_path(&value, &file)?);
                continue;
            }
            "climate" => {
                script::equal(&file, operator, &name)?;
                if climate
                    .replace(script::content_path(&value, &file)?)
                    .is_some()
                {
                    return Err(Error::invalid(&file.path, "duplicate climate reference"));
                }
                continue;
            }
            "superregion" => {
                script::equal(&file, operator, &name)?;
                superregion = Some(script::content_path(&value, &file)?);
                continue;
            }
            "continent" => {
                script::equal(&file, operator, &name)?;
                continent = Some(script::content_path(&value, &file)?);
                continue;
            }
            _ => continue,
        };
        script::equal(&file, operator, &name)?;
        classify(
            &file,
            script::province_list(&value, &file)?,
            kind,
            provinces,
        )?;
    }
    let mut attributes = Attributes::default();
    if let Some(name) = superregion {
        let file = content.read(Path::new("map").join(name))?;
        let tape = script::parse(&file)?;
        let bad = |e: jomini::DeserializeError| Error::invalid(&file.path, e.to_string());
        for (key, _, list) in tape.eu4_reader().fields() {
            for region in list.read_array().map_err(bad)?.values() {
                attributes
                    .superregions
                    .insert(region.read_string().map_err(bad)?, key.read_string());
            }
        }
    }
    if let Some(climate) = climate {
        let file = content.read(Path::new("map").join(climate))?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let name = key.read_str();
            match name.as_ref() {
                "impassable" => {
                    script::equal(&file, operator, &name)?;
                    classify(
                        &file,
                        script::province_list(&value, &file)?,
                        ProvinceKind::Wasteland,
                        provinces,
                    )?;
                }
                "arctic" | "arid" | "tropical" | "mild_winter" | "normal_winter"
                | "severe_winter" | "mild_monsoon" | "normal_monsoon" | "severe_monsoon" => {
                    script::equal(&file, operator, &name)?;
                    for id in script::province_list(&value, &file)? {
                        let group = if name.ends_with("_winter") {
                            &mut attributes.weather.winter
                        } else if name.ends_with("_monsoon") {
                            &mut monsoon
                        } else {
                            &mut attributes.weather.climate
                        };
                        group.insert(id, name.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(continent) = continent {
        let file = content.read(Path::new("map").join(continent))?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let name = key.read_str();
            if name == "island_check_provinces" {
                script::equal(&file, operator, &name)?;
                attributes.mainland_seeds = script::province_list(&value, &file)?;
                continue;
            }
            if name == "new_world" {
                continue;
            }
            script::equal(&file, operator, &name)?;
            for id in script::province_list(&value, &file)? {
                attributes.continents.insert(id, name.to_string());
            }
        }
    }
    let regions = crate::map::regions::LabelRegions::load(
        content,
        &area,
        &region,
        provinces.keys().next_back().copied().unwrap_or(0) as usize + 1,
    )?;
    for (id, region) in regions.province_regions() {
        if let Some(name) = monsoon.remove(&id)
            && let Some(windows) = regions.monsoons.get(&region)
        {
            attributes
                .weather
                .monsoon
                .insert(id, (name, windows.clone()));
        }
    }
    // Use the declared ground winter interval, never the tree transitions.
    if !attributes.weather.winter.is_empty()
        && let Some(path) = seasons
    {
        let file = content.read(Path::new("map").join(path))?;
        let invalid = |err| Error::invalid(&file.path, err);
        if let Some(winter) = crate::map::seasons::palette(&file.bytes)
            .map_err(invalid)?
            .into_iter()
            .find(|s| s.name == "winter")
        {
            attributes.weather.winter_window =
                Some(crate::map::seasons::window(&winter.start, &winter.end).map_err(invalid)?);
        }
    }
    Ok((regions, attributes))
}

fn classify(
    file: &ContentFile,
    ids: Vec<u32>,
    kind: ProvinceKind,
    provinces: &mut BTreeMap<u32, Province>,
) -> Result<(), Error> {
    for id in ids {
        let province = provinces
            .get_mut(&id)
            .ok_or_else(|| Error::invalid(&file.path, format!("unknown province: {id}")))?;
        // impassable 描述不可通行性，原版也列入了湖泊；水域分类优先于陆地荒地。
        if kind == ProvinceKind::Wasteland
            && matches!(province.kind, ProvinceKind::Sea | ProvinceKind::Lake)
        {
            continue;
        }
        if province.kind != ProvinceKind::Land && province.kind != kind {
            return Err(Error::invalid(
                &file.path,
                format!("conflicting geography for province {id}"),
            ));
        }
        province.kind = kind;
    }
    Ok(())
}
