// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    BuildingDefinition, Country, CourtPerson, MAX_AUTONOMY_MILLI, Money, Province,
};

use super::{CountryPresentation, DiplomaticTie};
use jomini::{TextTape, Windows1252Encoding, common::Date, text::ValueReader};

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

pub(super) struct CountryHistory {
    pub conflicts: BTreeSet<String>,
    /// 开局日期及之前最后一次写出的科技组和兵种组。没有历史文件的国家不在这里。
    pub groups: BTreeMap<String, CountryGroups>,
    /// 开局日期及之前仍然立着的国家旗。历史没写过的旗不在这里。
    pub flags: BTreeMap<String, BTreeSet<String>>,
    pub presentations: BTreeMap<String, CountryPresentation>,
}

pub(super) struct CountryGroups {
    pub technology_group: Option<String>,
    pub unit_type: Option<String>,
}

/// 顾问类型和顾问池。不是已经雇上的人。
#[derive(Debug)]
pub(super) struct AdvisorBook {
    types: BTreeMap<String, AdvisorPower>,
    pool: Vec<PooledAdvisor>,
}

impl AdvisorBook {
    pub(super) fn stored(&self) -> usize {
        self.types.len() + self.pool.len()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AdvisorPower {
    Adm,
    Dip,
    Mil,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct PooledAdvisor {
    pub name: String,
    pub skill: u32,
    pub kind: String,
    pub power: AdvisorPower,
}

pub(super) fn apply_countries(
    content: &ContentRoot,
    at: Date,
    countries: &mut BTreeMap<String, Country>,
) -> Result<CountryHistory, Error> {
    let files = match content.text_files("history/countries") {
        Ok(files) => files,
        // 特殊国家和自制内容可以没有国家历史，未提供的属性保留 None。
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(CountryHistory {
                conflicts: BTreeSet::new(),
                groups: BTreeMap::new(),
                flags: BTreeMap::new(),
                presentations: BTreeMap::new(),
            });
        }
        Err(error) => return Err(error),
    };
    let mut loaded = BTreeSet::new();
    let mut conflicts = BTreeSet::new();
    let mut groups = BTreeMap::new();
    let mut flags = BTreeMap::new();
    let mut presentations = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tag = history_id(&file)?;
        let target = countries.get_mut(&tag).ok_or_else(|| {
            Error::invalid(
                &file.path,
                format!("history references unknown country {tag}"),
            )
        })?;
        let mut country = Country::new(&tag);
        let mut presentation = CountryPresentation::default();
        let mut technology_group = None;
        let mut unit_type = None;
        let tape = script::parse(&file)?;
        let country_flags = country_flags(&file, &tape, at)?;
        for block in script::history_blocks(&file, &tape, at)? {
            for (key, operator, value) in block.fields() {
                let name = key.read_str();
                script::equal(&file, operator, &name)?;
                if name == "monarch" || name == "heir" {
                    let slot = if name == "monarch" {
                        &mut country.monarch
                    } else {
                        &mut country.heir
                    };
                    if let Some(dynasty) = apply_court_person(&file, &value, slot)?
                        && name == "monarch"
                    {
                        presentation.dynasty = dynasty;
                    }
                    continue;
                }
                if !matches!(
                    name.as_ref(),
                    "capital"
                        | "primary_culture"
                        | "religion"
                        | "secondary_religion"
                        | "technology_group"
                        | "unit_type"
                        | "government"
                        | "add_government_reform"
                        | "historical_rival"
                        | "historical_friend"
                        | "add_historical_rival"
                        | "add_historical_friend"
                ) {
                    continue;
                }
                if name == "capital" {
                    country.capital = Some(
                        u32::try_from(integer(&value, &file)?)
                            .ok()
                            .filter(|id| *id > 0)
                            .ok_or_else(|| {
                                Error::invalid(&file.path, "capital must be a positive province ID")
                            })?,
                    );
                } else {
                    let text = optional_text(&value, &file)?;
                    match name.as_ref() {
                        "primary_culture" => country.primary_culture = text,
                        "religion" => country.religion = text,
                        "secondary_religion" => country.secondary_religion = text,
                        "technology_group" => technology_group = text,
                        "unit_type" => unit_type = text,
                        "government" => presentation.government = text,
                        "add_government_reform" => {
                            if let Some(reform) = text {
                                presentation.government_reforms.push(reform);
                            }
                        }
                        "historical_rival" | "add_historical_rival" => {
                            if let Some(other) = text {
                                presentation.diplomacy.push(DiplomaticTie {
                                    allied_or_subject: false,
                                    presentation_only_subject: false,
                                    label: "historical_rival".to_owned(),
                                    other,
                                    icon: "GFX_rival_indication".to_owned(),
                                    tooltip: None,
                                });
                            }
                        }
                        "historical_friend" | "add_historical_friend" => {
                            if let Some(other) = text {
                                presentation.diplomacy.push(DiplomaticTie {
                                    allied_or_subject: false,
                                    presentation_only_subject: false,
                                    label: "historical_friend".to_owned(),
                                    other,
                                    icon: "GFX_diplomacy_action_relation".to_owned(),
                                    tooltip: None,
                                });
                            }
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        let origin = CountryGroups {
            technology_group,
            unit_type,
        };
        if loaded.insert(tag.clone()) {
            target.capital = country.capital;
            target.primary_culture = country.primary_culture;
            target.religion = country.religion;
            target.secondary_religion = country.secondary_religion;
            target.monarch = country.monarch;
            target.heir = country.heir;
            presentations.insert(tag.clone(), presentation);
            groups.insert(tag.clone(), origin);
            flags.insert(tag.clone(), country_flags);
        } else {
            let previous = groups.get(&tag).expect("重复历史仍有第一次的科技组");
            if previous.technology_group != origin.technology_group
                || previous.unit_type != origin.unit_type
            {
                return Err(Error::invalid(
                    &file.path,
                    format!("conflicting technology group or unit type for {tag}"),
                ));
            }
            // 原版 SOF 存在两份不同历史；仅保留所有候选一致的字段，不猜测加载优先级。
            if target.capital != country.capital {
                target.capital = None;
                conflicts.insert(tag.clone());
            }
            if target.primary_culture != country.primary_culture {
                target.primary_culture = None;
                conflicts.insert(tag.clone());
            }
            if target.religion != country.religion {
                target.religion = None;
                conflicts.insert(tag.clone());
            }
            if target.secondary_religion != country.secondary_religion {
                target.secondary_religion = None;
                conflicts.insert(tag.clone());
            }
            if target.monarch != country.monarch {
                target.monarch = None;
                conflicts.insert(tag.clone());
            }
            if target.heir != country.heir {
                target.heir = None;
                conflicts.insert(tag.clone());
            }
            let previous_presentation = presentations
                .get_mut(&tag)
                .expect("duplicate history has an initial presentation");
            if *previous_presentation != presentation {
                *previous_presentation = CountryPresentation::default();
                conflicts.insert(tag);
            }
        }
    }
    // 对历史冲突的国家使用核心层的君主能力回退规则。
    for tag in &conflicts {
        countries.get_mut(tag).expect("loaded country").monarch = None;
    }
    Ok(CountryHistory {
        conflicts,
        groups,
        flags,
        presentations,
    })
}

pub(super) struct ProvinceHistory<'a> {
    id: u32,
    file: &'a ContentFile,
    tape: TextTape<'a>,
}

pub(super) struct ProvinceFiles {
    files: Vec<ContentFile>,
    read_error: Option<Error>,
}

impl ProvinceFiles {
    pub(super) fn read(content: &ContentRoot) -> Result<Self, Error> {
        let paths = content.text_files("history/provinces")?;
        let mut files = Vec::with_capacity(paths.len());
        let read_error = paths.into_iter().find_map(|path| match content.read(path) {
            Ok(file) => {
                files.push(file);
                None
            }
            Err(error) => Some(error),
        });
        Ok(Self { files, read_error })
    }

    pub(super) fn parse(
        &mut self,
        max_id: u32,
    ) -> impl Iterator<Item = Result<ProvinceHistory<'_>, Error>> {
        // 先处理成功读取的文件，再返回首个读取错误，保持原来的错误顺序。
        self.files
            .iter()
            .map(move |file| ProvinceHistory::parse_for_timeline(file, max_id))
            .chain(self.read_error.take().map(Err))
    }
}

impl<'a> ProvinceHistory<'a> {
    fn parse(file: &'a ContentFile, id: u32) -> Result<Self, Error> {
        Ok(Self {
            id,
            file,
            tape: script::parse(file)?,
        })
    }

    fn parse_for_timeline(file: &'a ContentFile, max_id: u32) -> Result<Self, Error> {
        let id = history_id(file)?
            .parse::<usize>()
            .map_err(|_| Error::invalid(&file.path, "invalid province ID"))?;
        if id > max_id as usize {
            return Err(Error::invalid(&file.path, "unknown province"));
        }
        Self::parse(file, id as u32)
    }
}

/// 每省只保存改变归属或控制权的历史节点。开局时建立一次，切日期时直接二分。
#[derive(Debug)]
pub(super) struct PoliticalTimeline {
    entries: Vec<Vec<(Date, u32, u32)>>,
    pub(super) tags: Vec<String>,
    colors: Vec<[u8; 3]>,
}

impl PoliticalTimeline {
    pub(super) fn build<'a>(
        parsed: impl Iterator<Item = Result<ProvinceHistory<'a>, Error>>,
        definitions: &BTreeMap<String, [u8; 3]>,
        max_id: u32,
    ) -> Result<(Self, Vec<ProvinceHistory<'a>>), Error> {
        let tags: Vec<_> = std::iter::once(String::new())
            .chain(definitions.keys().cloned())
            .collect();
        let colors = std::iter::once([170, 164, 145])
            .chain(definitions.values().copied())
            .collect();
        let ids: BTreeMap<_, _> = tags
            .iter()
            .enumerate()
            .map(|(i, t)| (t.as_str(), i as u32))
            .collect();
        let mut entries = vec![Vec::new(); max_id as usize + 1];
        let mut histories = Vec::new();
        for history in parsed {
            let history = history?;
            let ProvinceHistory { id, file, tape } = &history;
            let line = &mut entries[*id as usize];
            let mut owner = 0;
            let mut controller = None;
            for (date, block) in
                std::iter::once((Date::from_ymd(1, 1, 1), tape.windows1252_reader()))
                    .chain(script::dated_blocks(file, tape)?)
            {
                if date > Date::from_ymd(1821, 1, 1) {
                    break;
                }
                let old = (owner, controller);
                for (key, op, value) in block.fields() {
                    let key = key.read_str();
                    if !matches!(key.as_ref(), "owner" | "controller") {
                        continue;
                    }
                    script::equal(file, op, &key)?;
                    let tag = optional_text(&value, file)?;
                    let n = tag
                        .as_deref()
                        .and_then(|t| ids.get(t))
                        .copied()
                        .unwrap_or(0);
                    if key == "owner" {
                        owner = n;
                    } else {
                        controller = Some(n);
                    }
                }
                if (owner, controller) != old {
                    let paint = controller.filter(|&c| c != 0).unwrap_or(owner);
                    line.push((date, owner, paint));
                }
            }
            histories.push(history);
        }
        Ok((
            Self {
                entries,
                tags,
                colors,
            },
            histories,
        ))
    }

    pub(super) fn sample(&self, id: usize, at: Date) -> (u32, [u8; 3]) {
        let line = &self.entries[id];
        let n = line.partition_point(|e| e.0 <= at);
        let (_, owner, paint) = if n > 0 { line[n - 1] } else { (at, 0, 0) };
        (owner, self.colors[paint as usize])
    }
}

pub(super) fn apply_provinces(
    content: &ContentRoot,
    histories: Option<&[ProvinceHistory<'_>]>,
    at: Date,
    countries: &BTreeMap<String, [u8; 3]>,
    provinces: &mut BTreeMap<u32, Province>,
    buildings: &BTreeMap<String, BuildingDefinition>,
) -> Result<BTreeSet<u32>, Error> {
    let mut loaded = BTreeSet::new();
    fn target<'a>(
        provinces: &'a mut BTreeMap<u32, Province>,
        loaded: &mut BTreeSet<u32>,
        file: &ContentFile,
        id: u32,
    ) -> Result<&'a mut Province, Error> {
        let province = provinces.get_mut(&id).ok_or_else(|| {
            Error::invalid(
                &file.path,
                format!("history references unknown province {id}"),
            )
        })?;
        if !loaded.insert(id) {
            return Err(Error::invalid(
                &file.path,
                format!("duplicate province history: {id}"),
            ));
        }
        Ok(province)
    }
    if let Some(histories) = histories {
        for ProvinceHistory { id, file, tape } in histories {
            let province = target(provinces, &mut loaded, file, *id)?;
            replay_province_history(file, tape, at, countries, province, buildings)?;
        }
    } else {
        for path in content.text_files("history/provinces")? {
            let file = content.read(path)?;
            let id = history_id(&file)?
                .parse::<u32>()
                .map_err(|_| Error::invalid(&file.path, "invalid province history filename"))?;
            let province = target(provinces, &mut loaded, &file, id)?;
            replay_province_history(
                &file,
                &script::parse(&file)?,
                at,
                countries,
                province,
                buildings,
            )?;
        }
    }
    Ok(loaded)
}

fn replay_province_history(
    file: &ContentFile,
    tape: &TextTape<'_>,
    at: Date,
    countries: &BTreeMap<String, [u8; 3]>,
    province: &mut Province,
    buildings: &BTreeMap<String, BuildingDefinition>,
) -> Result<(), Error> {
    let mut controller_supplied = false;
    for block in script::history_blocks(file, tape, at)? {
        for (key, operator, value) in block.fields() {
            let name = key.read_str();
            match name.as_ref() {
                "owner" | "controller" => {
                    script::equal(file, operator, &name)?;
                    let tag = optional_text(&value, file)?;
                    if let Some(tag) = &tag
                        && !countries.contains_key(tag)
                    {
                        return Err(Error::invalid(
                            &file.path,
                            format!("unknown province {name}: {tag}"),
                        ));
                    }
                    if name == "owner" {
                        province.owner = tag;
                    } else {
                        province.controller = tag;
                        controller_supplied = true;
                    }
                }
                "add_core" | "remove_core" => {
                    script::equal(file, operator, &name)?;
                    let tag = value
                        .read_string()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    if tag.len() != 3
                        || !tag
                            .bytes()
                            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
                    {
                        return Err(Error::invalid(
                            &file.path,
                            format!("{name}: invalid country tag {tag}"),
                        ));
                    }
                    if name == "add_core" {
                        province.cores.insert(tag);
                    } else {
                        province.cores.remove(&tag);
                    }
                }
                "local_autonomy" => {
                    script::equal(file, operator, &name)?;
                    let text = value
                        .read_string()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    province.local_autonomy_milli = parse_local_autonomy(file, &text)?;
                }
                "culture" | "religion" | "trade_goods" => {
                    script::equal(file, operator, &name)?;
                    let slot = match name.as_ref() {
                        "culture" => &mut province.culture,
                        "religion" => &mut province.religion,
                        _ => &mut province.trade_good,
                    };
                    *slot = optional_text(&value, file)?;
                }
                "base_tax"
                | "add_base_tax"
                | "base_production"
                | "add_base_production"
                | "base_manpower"
                | "add_base_manpower" => {
                    script::equal(file, operator, &name)?;
                    let slot = match name.as_ref() {
                        "base_tax" | "add_base_tax" => &mut province.development.tax,
                        "base_production" | "add_base_production" => {
                            &mut province.development.production
                        }
                        _ => &mut province.development.manpower,
                    };
                    let value = i128::from(integer(&value, file)?);
                    let value = if name.starts_with("add_") {
                        i128::from(slot.ok_or_else(|| {
                            Error::invalid(&file.path, format!("{name} requires an initial value"))
                        })?) + value
                    } else {
                        value
                    };
                    *slot = Some(u32::try_from(value).map_err(|_| {
                        Error::invalid(
                            &file.path,
                            format!("{name}: development must be a nonnegative integer in range"),
                        )
                    })?);
                }
                _ if buildings.contains_key(name.as_ref()) => {
                    script::equal(file, operator, &name)?;
                    let present = value
                        .read_scalar()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
                        .to_bool()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    if present {
                        province.buildings.insert(name.into_owned());
                    } else {
                        province.buildings.remove(name.as_ref());
                    }
                }
                _ => (),
            }
        }
    }
    // 没有单独指定控制者时，初始控制权随所有者；显式 --- 不会被覆盖。
    if !controller_supplied {
        province.controller = province.owner.clone();
    }
    Ok(())
}

fn parse_local_autonomy(file: &ContentFile, text: &str) -> Result<u32, Error> {
    let milli = text
        .parse::<Money>()
        .ok()
        .filter(|value| (Money::ZERO..=Money::from(100)).contains(value))
        .map(|percent| percent * Money::from(1_000))
        .filter(|milli| milli.fract().is_zero())
        .and_then(|milli| u32::try_from(milli).ok())
        .filter(|&milli| milli <= MAX_AUTONOMY_MILLI);
    milli.ok_or_else(|| {
        Error::invalid(
            &file.path,
            "local_autonomy must be in 0..=100 with at most three decimal places",
        )
    })
}

pub(super) fn load_advisors(content: &ContentRoot) -> Result<AdvisorBook, Error> {
    let types = advisor_types(content)?;
    let mut pool = Vec::new();
    for path in content.text_files("history/advisors")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.windows1252_reader().fields() {
            if key.read_str() != "advisor" {
                continue;
            }
            script::equal(&file, operator, "advisor")?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            let mut name = None;
            let mut skill = None;
            let mut kind = None;
            for (key, operator, value) in object.fields() {
                let field = key.read_str();
                match field.as_ref() {
                    "name" | "skill" | "type" => script::equal(&file, operator, &field)?,
                    _ => continue,
                }
                match field.as_ref() {
                    "name" => name = Some(text_value(&file, &value, "name")?),
                    "skill" => skill = Some(whole(&file, &value, "skill")?),
                    "type" => kind = Some(text_value(&file, &value, "type")?),
                    _ => unreachable!(),
                }
            }
            let name =
                name.ok_or_else(|| Error::invalid(&file.path, "advisor is missing a name"))?;
            let skill = skill
                .ok_or_else(|| Error::invalid(&file.path, format!("{name} is missing skill")))?;
            let kind = kind
                .ok_or_else(|| Error::invalid(&file.path, format!("{name} is missing a type")))?;
            let power = types.get(&kind).copied().ok_or_else(|| {
                Error::invalid(
                    &file.path,
                    format!("{name} has unknown advisor type {kind}"),
                )
            })?;
            pool.push(PooledAdvisor {
                name,
                skill,
                kind,
                power,
            });
        }
    }
    Ok(AdvisorBook { types, pool })
}

fn advisor_types(content: &ContentRoot) -> Result<BTreeMap<String, AdvisorPower>, Error> {
    let mut types = BTreeMap::new();
    for path in content.text_files("common/advisortypes")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.windows1252_reader().fields() {
            let name = key.read_str().into_owned();
            script::equal(&file, operator, &name)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            let mut power = None;
            for (key, operator, value) in object.fields() {
                if key.read_str() != "monarch_power" {
                    continue;
                }
                script::equal(&file, operator, "monarch_power")?;
                if power.is_some() {
                    return Err(Error::invalid(
                        &file.path,
                        format!("{name} specifies monarch_power twice"),
                    ));
                }
                let text = text_value(&file, &value, "monarch_power")?;
                power = Some(match text.as_str() {
                    "ADM" => AdvisorPower::Adm,
                    "DIP" => AdvisorPower::Dip,
                    "MIL" => AdvisorPower::Mil,
                    _ => {
                        return Err(Error::invalid(
                            &file.path,
                            format!("{name} has unknown monarch_power {text}"),
                        ));
                    }
                });
            }
            let power = power.ok_or_else(|| {
                Error::invalid(&file.path, format!("{name} is missing monarch_power"))
            })?;
            if types.insert(name.clone(), power).is_some() {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate advisor type {name}"),
                ));
            }
        }
    }
    Ok(types)
}

fn apply_court_person(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, jomini::Windows1252Encoding>,
    slot: &mut Option<CourtPerson>,
) -> Result<Option<Option<String>>, Error> {
    let object = value
        .read_object()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    let mut dynasty = None;
    let mut name = None;
    let mut adm = None;
    let mut dip = None;
    let mut mil = None;
    for (key, operator, value) in object.fields() {
        let field = key.read_str();
        let kind = field.to_ascii_lowercase();
        match kind.as_str() {
            "name" | "dynasty" | "adm" | "dip" | "mil" => script::equal(file, operator, &field)?,
            _ => continue,
        }
        match kind.as_str() {
            "dynasty" => dynasty = Some(text_value(file, &value, "dynasty")?),
            "name" => name = Some(text_value(file, &value, "name")?),
            "adm" => adm = Some(whole(file, &value, "adm")?),
            "dip" => dip = Some(whole(file, &value, "dip")?),
            "mil" => mil = Some(whole(file, &value, "mil")?),
            _ => unreachable!(),
        }
    }
    if let Some(name) = name {
        *slot = Some(CourtPerson {
            name,
            adm: adm.ok_or_else(|| Error::invalid(&file.path, "person is missing adm"))?,
            dip: dip.ok_or_else(|| Error::invalid(&file.path, "person is missing dip"))?,
            mil: mil.ok_or_else(|| Error::invalid(&file.path, "person is missing mil"))?,
        });
        return Ok(Some(dynasty));
    }
    // 摄政只改能力，不另造一个没有名字的人。
    if let Some(person) = slot.as_mut() {
        if let Some(value) = adm {
            person.adm = value;
        }
        if let Some(value) = dip {
            person.dip = value;
        }
        if let Some(value) = mil {
            person.mil = value;
        }
    }
    Ok(dynasty.map(Some))
}

fn text_value(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, jomini::Windows1252Encoding>,
    field: &str,
) -> Result<String, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, format!("{field}: {error}")))
}

fn whole(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, jomini::Windows1252Encoding>,
    field: &str,
) -> Result<u32, Error> {
    let scalar = value
        .read_scalar()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    scalar
        .to_u64()
        .ok()
        .and_then(|number| u32::try_from(number).ok())
        .ok_or_else(|| Error::invalid(&file.path, format!("{field} must be a nonnegative integer")))
}

fn country_flags(
    file: &ContentFile,
    tape: &jomini::TextTape<'_>,
    at: Date,
) -> Result<BTreeSet<String>, Error> {
    let mut flags = BTreeSet::new();
    for block in script::history_blocks(file, tape, at)? {
        for (key, operator, value) in block.fields() {
            let name = key.read_str();
            if name != "set_country_flag" && name != "clr_country_flag" {
                continue;
            }
            script::equal(file, operator, &name)?;
            let Some(flag) = optional_text(&value, file)? else {
                continue;
            };
            if name == "set_country_flag" {
                flags.insert(flag);
            } else {
                flags.remove(&flag);
            }
        }
    }
    Ok(flags)
}

fn history_id(file: &ContentFile) -> Result<String, Error> {
    file.path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.split([' ', '-']).next())
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| Error::invalid(&file.path, "invalid history filename"))
}

fn optional_text(
    value: &ValueReader<'_, '_, Windows1252Encoding>,
    file: &ContentFile,
) -> Result<Option<String>, Error> {
    let text = value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    Ok((text != "---" && !text.is_empty()).then_some(text))
}

fn integer(
    value: &ValueReader<'_, '_, Windows1252Encoding>,
    file: &ContentFile,
) -> Result<i64, Error> {
    value
        .read_scalar()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
        .to_i64()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use augustus_core::Country;

    use crate::content::ContentRoot;

    use super::apply_countries;

    #[test]
    fn conflicting_country_history_uses_the_fallback_even_if_the_monarch_agrees() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("history/countries");
        fs::create_dir_all(&directory).unwrap();
        let monarch = "monarch = { name = Test adm = 1 dip = 2 mil = 6 }";
        fs::write(
            directory.join("SOF - First.txt"),
            format!("capital = 1 {monarch}"),
        )
        .unwrap();
        fs::write(
            directory.join("SOF - Second.txt"),
            format!("capital = 2 {monarch}"),
        )
        .unwrap();
        let mut countries = BTreeMap::from([("SOF".into(), Country::new("SOF"))]);
        let history = apply_countries(
            &ContentRoot::new(root.path()),
            jomini::common::Date::parse("1444.11.11").unwrap(),
            &mut countries,
        )
        .unwrap();
        assert!(history.conflicts.contains("SOF"));
        assert!(countries["SOF"].monarch.is_none());
    }

    #[test]
    fn unit_type_overrides_technology_group_until_the_start_date() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "augustus-unit-group-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("history/countries")).unwrap();
        fs::write(
            root.join("history/countries/FRA - France.txt"),
            r#"
                technology_group = eastern
                unit_type = western
                1400.1.1 = { unit_type = muslim }
                1500.1.1 = { unit_type = ottoman }
            "#,
        )
        .unwrap();
        let mut countries = BTreeMap::from([("FRA".to_owned(), Country::new("FRA"))]);
        let history = apply_countries(
            &ContentRoot::new(&root),
            jomini::common::Date::from_ymd(1444, 11, 11),
            &mut countries,
        )
        .unwrap();
        let _ = fs::remove_dir_all(&root);
        let groups = history.groups.get("FRA").unwrap();
        assert_eq!(groups.technology_group.as_deref(), Some("eastern"));
        // 1444 之前最后一次 unit_type 覆盖科技组；开局之后的日期不生效。
        assert_eq!(groups.unit_type.as_deref(), Some("muslim"));
    }

    #[test]
    fn secondary_religion_stops_at_the_start_date() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "augustus-secondary-religion-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("history/countries")).unwrap();
        fs::write(
            root.join("history/countries/HMI - Kara Del.txt"),
            r#"
                religion = tengri_pagan_reformed
                secondary_religion = orthodox
                1400.1.1 = { secondary_religion = vajrayana }
                1500.1.1 = { secondary_religion = shiite }
            "#,
        )
        .unwrap();
        let mut countries = BTreeMap::from([("HMI".to_owned(), Country::new("HMI"))]);
        apply_countries(
            &ContentRoot::new(&root),
            jomini::common::Date::from_ymd(1444, 11, 11),
            &mut countries,
        )
        .unwrap();
        let _ = fs::remove_dir_all(&root);
        let country = countries.get("HMI").unwrap();
        assert_eq!(country.religion.as_deref(), Some("tengri_pagan_reformed"));
        assert_eq!(country.secondary_religion.as_deref(), Some("vajrayana"));
    }

    #[test]
    fn monarch_and_heir_keep_the_last_entry_on_or_before_the_start_date() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "augustus-court-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("history/countries")).unwrap();
        fs::write(
            root.join("history/countries/TUR - Ottomans.txt"),
            r#"
                1440.1.1 = {
                    monarch = { name = "Murad II" adm = 3 dip = 2 mil = 1 }
                    heir = { name = "Mehmed" adm = 6 dip = 4 mil = 6 }
                }
                1444.1.1 = {
                    monarch = { name = "Mehmed II Fatih" adm = 6 dip = 4 mil = 6 }
                }
                1446.1.1 = {
                    monarch = { name = "Later" adm = 0 dip = 0 mil = 0 }
                    heir = { name = "Later Heir" adm = 1 dip = 1 mil = 1 }
                }
            "#,
        )
        .unwrap();
        let mut countries = BTreeMap::from([("TUR".to_owned(), Country::new("TUR"))]);
        apply_countries(
            &ContentRoot::new(&root),
            jomini::common::Date::from_ymd(1444, 11, 11),
            &mut countries,
        )
        .unwrap();
        let _ = fs::remove_dir_all(&root);
        let country = countries.get("TUR").unwrap();
        let monarch = country.monarch.as_ref().unwrap();
        assert_eq!(monarch.name, "Mehmed II Fatih");
        assert_eq!((monarch.adm, monarch.dip, monarch.mil), (6, 4, 6));
        let heir = country.heir.as_ref().unwrap();
        assert_eq!(heir.name, "Mehmed");
        assert_eq!((heir.adm, heir.dip, heir.mil), (6, 4, 6));
    }

    #[test]
    fn government_keeps_reforms_on_or_before_the_start_date() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "augustus-government-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("history/countries")).unwrap();
        fs::write(
            root.join("history/countries/TUR - Ottomans.txt"),
            r#"
                government = monarchy
                add_government_reform = ottoman_government
                1400.1.1 = { add_government_reform = feudalism_reform }
                1459.1.1 = { government_rank = 3 government = republic }
            "#,
        )
        .unwrap();
        let mut countries = BTreeMap::from([("TUR".to_owned(), Country::new("TUR"))]);
        let history = apply_countries(
            &ContentRoot::new(&root),
            jomini::common::Date::from_ymd(1444, 11, 11),
            &mut countries,
        )
        .unwrap();
        let _ = fs::remove_dir_all(&root);
        let presentation = history.presentations.get("TUR").unwrap();
        assert_eq!(presentation.government.as_deref(), Some("monarchy"));
        assert_eq!(
            presentation.government_reforms,
            [
                "ottoman_government".to_owned(),
                "feudalism_reform".to_owned()
            ]
        );
    }

    #[test]
    fn advisors_stay_in_the_pool() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "augustus-advisors-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("common/advisortypes")).unwrap();
        fs::create_dir_all(root.join("history/advisors")).unwrap();
        fs::write(
            root.join("common/advisortypes/00_advisortypes.txt"),
            "philosopher = { monarch_power = ADM }\nstatesman = { monarch_power = DIP }\n",
        )
        .unwrap();
        fs::write(
            root.join("history/advisors/Europe.txt"),
            r#"
                advisor = { name = "Kosem" skill = 1 type = statesman date = 1623.1.1 }
            "#,
        )
        .unwrap();
        let book = super::load_advisors(&ContentRoot::new(&root)).unwrap();
        let _ = fs::remove_dir_all(&root);
        assert_eq!(book.pool.len(), 1);
        assert_eq!(book.pool[0].name, "Kosem");
        assert_eq!(book.pool[0].skill, 1);
        assert_eq!(book.pool[0].power, super::AdvisorPower::Dip);
        assert!(book.types.contains_key("philosopher"));
    }
}

#[cfg(test)]
mod province_politics_tests {
    use super::*;
    use augustus_core::ProvinceKind;

    fn replay(script: &str) -> Result<Province, Error> {
        let file = ContentFile {
            path: "1 - Province.txt".into(),
            bytes: script.as_bytes().to_vec(),
        };
        let countries = BTreeMap::from([("AAA".into(), [0, 0, 0]), ("BBB".into(), [0, 0, 0])]);
        let mut province = Province::new(ProvinceKind::Land);
        replay_province_history(
            &file,
            &script::parse(&file)?,
            Date::parse("1444.11.11").unwrap(),
            &countries,
            &mut province,
            &BTreeMap::new(),
        )?;
        Ok(province)
    }

    fn province_files(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let history = dir.path().join("history/provinces");
        std::fs::create_dir_all(&history).unwrap();
        for (name, text) in files {
            std::fs::write(history.join(name), text).unwrap();
        }
        dir
    }

    #[test]
    fn timeline_and_opening_reuse_one_parse_in_source_order() {
        let dir = province_files(&[(
            "1 - Province.txt",
            "owner = AAA base_tax = 2 \
            1444.11.11 = { owner = AAA add_base_tax = 2 } \
            1444.1.1 = { base_tax = 5 } \
            1444.11.11 = { owner = BBB controller = AAA add_core = AAA add_base_tax = 3 } \
            1444.11.12 = { controller = --- remove_core = AAA }",
        )]);
        let content = ContentRoot::new(dir.path());
        let countries = BTreeMap::from([("AAA".into(), [1, 2, 3]), ("BBB".into(), [4, 5, 6])]);
        let mut files = ProvinceFiles::read(&content).unwrap();
        let (timeline, parsed) = PoliticalTimeline::build(files.parse(1), &countries, 1).unwrap();
        let opening = Date::from_ymd(1444, 11, 11);
        assert_eq!(timeline.sample(1, opening), (2, [1, 2, 3]));
        assert_eq!(
            timeline.sample(1, Date::from_ymd(1444, 11, 12)),
            (2, [4, 5, 6])
        );
        for date in [opening, Date::from_ymd(1444, 11, 12)] {
            let mut serial = BTreeMap::from([(1, Province::new(ProvinceKind::Land))]);
            let mut reused = serial.clone();
            let serial_ids = apply_provinces(
                &content,
                None,
                date,
                &countries,
                &mut serial,
                &BTreeMap::new(),
            )
            .unwrap();
            let reused_ids = apply_provinces(
                &content,
                Some(&parsed),
                date,
                &countries,
                &mut reused,
                &BTreeMap::new(),
            )
            .unwrap();
            assert_eq!(serial_ids, reused_ids);
            assert_eq!(serial, reused);
            assert_eq!(reused[&1].development.tax, Some(10));
            assert_eq!(reused[&1].owner.as_deref(), Some("BBB"));
        }
    }

    #[test]
    fn reused_history_preserves_opening_errors() {
        let countries = BTreeMap::from([("AAA".into(), [1, 2, 3])]);
        let date = Date::from_ymd(1444, 11, 11);
        for (files, expected) in [
            (
                vec![
                    ("1 - Z.txt", "culture = { x = y }"),
                    ("1 - A.txt", "owner = AAA"),
                ],
                "duplicate province history: 1",
            ),
            (
                vec![("2 - Province.txt", "owner = AAA")],
                "history references unknown province 2",
            ),
            (
                vec![("1 - Province.txt", "owner = ZZZ")],
                "unknown province owner: ZZZ",
            ),
            (
                vec![("1 - Province.txt", "base_tax > 2")],
                "base_tax: expected '='",
            ),
        ] {
            let dir = province_files(&files);
            let content = ContentRoot::new(dir.path());
            let mut sources = ProvinceFiles::read(&content).unwrap();
            let (_, parsed) = PoliticalTimeline::build(sources.parse(2), &countries, 2).unwrap();
            let apply = |histories| {
                apply_provinces(
                    &content,
                    histories,
                    date,
                    &countries,
                    &mut BTreeMap::from([(1, Province::new(ProvinceKind::Land))]),
                    &BTreeMap::new(),
                )
                .unwrap_err()
                .to_string()
            };
            let serial_error = apply(None);
            assert!(serial_error.ends_with(expected), "{serial_error}");
            assert_eq!(apply(Some(&parsed)), serial_error);
        }
    }

    #[test]
    fn timeline_error_precedes_later_read_error() {
        let dir = province_files(&[("1 - Province.txt", "controller > AAA")]);
        let content = ContentRoot::new(dir.path());
        let mut files = ProvinceFiles::read(&content).unwrap();
        files.read_error = Some(Error::Read {
            path: "2 - Province.txt".into(),
            source: std::io::ErrorKind::NotFound.into(),
        });
        let Err(error) = PoliticalTimeline::build(files.parse(2), &BTreeMap::new(), 2) else {
            panic!("invalid timeline succeeded");
        };
        assert!(error.to_string().ends_with("controller: expected '='"));
    }

    #[test]
    fn province_core_operations_replay_in_date_and_source_order() {
        let province = replay(
            r#"
            owner = AAA add_core = AAA add_core = BBB
            1444.11.11 = { remove_core = AAA }
            1444.1.1 = { remove_core = BBB }
            1444.11.11 = { add_core = BBB }
            1444.11.12 = { add_core = AAA }
        "#,
        )
        .unwrap();
        assert_eq!(province.cores, BTreeSet::from(["BBB".into()]));
    }

    #[test]
    fn province_core_history_preserves_empty_and_foreign_sets() {
        let empty = replay("owner = AAA add_core = AAA remove_core = AAA").unwrap();
        assert!(empty.cores.is_empty());
        let missing_at_bookmark = replay("owner = AAA 1492.1.1 = { add_core = AAA }").unwrap();
        assert!(missing_at_bookmark.cores.is_empty());
        let foreign = replay("owner = AAA add_core = BBB").unwrap();
        assert_eq!(foreign.cores, BTreeSet::from(["BBB".into()]));
    }

    #[test]
    fn province_core_history_rejects_malformed_tags_and_values() {
        for input in [
            "add_core = { AAA }",
            "remove_core = ---",
            "add_core = aaa",
            "remove_core > AAA",
        ] {
            assert!(replay(input).is_err(), "{input}");
        }
    }

    #[test]
    fn province_autonomy_parses_exact_thousandths_and_date_overwrites() {
        let province = replay("local_autonomy = 9.15 1444.11.11 = { local_autonomy = 63.125 } 1444.11.12 = { local_autonomy = 100 }").unwrap();
        assert_eq!(province.local_autonomy_milli, 63_125);
        assert_eq!(
            replay("local_autonomy = 100").unwrap().local_autonomy_milli,
            100_000
        );
    }

    #[test]
    fn province_autonomy_rejects_out_of_range_and_fractional_milli_values() {
        for input in [
            "local_autonomy = -0.001",
            "local_autonomy = 100.001",
            "local_autonomy = 1.0001",
            "local_autonomy = no",
            "local_autonomy = { 40 }",
        ] {
            assert!(replay(input).is_err(), "{input}");
        }
    }
}
