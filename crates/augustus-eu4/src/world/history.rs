// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    BuildingDefinition, Country, CourtPerson, GameDate, MAX_AUTONOMY_MILLI, Money, Province,
};

use super::{ColonyHistory, CountryPresentation, DiplomaticTie};
use jomini::{
    Windows1252Encoding,
    common::{Date, PdsDate},
    text::ValueReader,
};

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

pub(super) type CapitalHistory = BTreeMap<String, Vec<Vec<(Option<Date>, u32)>>>;

pub(super) struct CountryHistory {
    pub capitals: CapitalHistory,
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
#[derive(Debug, Clone)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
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
                capitals: Default::default(),
                conflicts: BTreeSet::new(),
                groups: BTreeMap::new(),
                flags: BTreeMap::new(),
                presentations: BTreeMap::new(),
            });
        }
        Err(error) => return Err(error),
    };
    let mut capitals = CapitalHistory::new();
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
        let mut seats = Vec::new();
        let (mut ruler, mut heir, mut consort) = (None, None, None);
        let dated = script::dated_blocks(&file, &tape)?;
        for (day, block) in std::iter::once((None, tape.windows1252_reader()))
            .chain(dated.into_iter().map(|(day, block)| (Some(day), block)))
        {
            for (key, operator, value) in block.fields() {
                let name = key.read_str();
                if day.is_some_and(|d| d > at) {
                    if name == "capital"
                        && let Ok(id) = integer(&value, &file)
                        && let Ok(id) = u32::try_from(id)
                    {
                        seats.push((day, id));
                    }
                    continue;
                }
                script::equal(&file, operator, &name)?;
                if matches!(name.as_ref(), "monarch" | "heir" | "queen") {
                    match name.as_ref() {
                        "monarch" => {
                            let previous = ruler.as_ref().map(|r: &HistoricalCourtPerson| {
                                (r.person.name.clone(), r.person.birth_date)
                            });
                            apply_court_person(&file, &value, day, &mut ruler)?;
                            if let Some(r) = &ruler
                                && previous.as_ref().is_none_or(|(name, birth)| {
                                    name != &r.person.name || *birth != r.person.birth_date
                                })
                                && consort
                                    .as_ref()
                                    .is_some_and(|c: &HistoricalCourtPerson| c.since < day)
                            {
                                consort = None;
                            }
                        }
                        "heir" => apply_court_person(&file, &value, day, &mut heir)?,
                        "queen" => apply_court_person(&file, &value, day, &mut consort)?,
                        _ => unreachable!(),
                    }
                    if let (Some(r), Some(h)) = (&ruler, &heir)
                        && h.is_now_ruler(&r.person)
                    {
                        heir = None;
                    }
                    continue;
                }
                if !matches!(
                    name.as_ref(),
                    "capital"
                        | "primary_culture"
                        | "add_accepted_culture"
                        | "remove_accepted_culture"
                        | "religion"
                        | "secondary_religion"
                        | "technology_group"
                        | "unit_type"
                        | "government"
                        | "government_rank"
                        | "add_prestige"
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
                    seats.push((day, country.capital.unwrap()));
                } else if name == "add_prestige" {
                    country.prestige = (i64::from(country.prestige) + integer(&value, &file)?)
                        .clamp(-100, 100) as i8;
                } else if name == "government_rank" {
                    presentation.government_rank = u8::try_from(integer(&value, &file)?)
                        .ok()
                        .filter(|rank| *rank > 0);
                } else {
                    let text = optional_text(&value, &file)?;
                    match name.as_ref() {
                        "primary_culture" => country.primary_culture = text,
                        "add_accepted_culture" => {
                            if let Some(c) = text {
                                country.accepted_cultures.insert(c);
                            }
                        }
                        "remove_accepted_culture" => {
                            if let Some(c) = text {
                                country.accepted_cultures.remove(&c);
                            }
                        }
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
                                    tooltip: None,
                                    label: "historical_rival".to_owned(),
                                    allied_or_subject: false,
                                    presentation_only_subject: false,
                                    other,
                                    icon: "GFX_rival_indication".to_owned(),
                                });
                            }
                        }
                        "historical_friend" | "add_historical_friend" => {
                            if let Some(other) = text {
                                presentation.diplomacy.push(DiplomaticTie {
                                    tooltip: None,
                                    label: "historical_friend".to_owned(),
                                    allied_or_subject: false,
                                    presentation_only_subject: false,
                                    other,
                                    icon: "GFX_diplomacy_action_relation".to_owned(),
                                });
                            }
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        country.monarch = ruler.map(|r| r.person);
        country.heir = active_at(heir, at);
        country.consort = active_at(consort, at);
        presentation.dynasty = country.monarch.as_ref().and_then(|r| r.dynasty.clone());
        capitals.entry(tag.clone()).or_default().push(seats);
        let origin = CountryGroups {
            technology_group,
            unit_type,
        };
        if loaded.insert(tag.clone()) {
            target.capital = country.capital;
            target.prestige = country.prestige;
            target.primary_culture = country.primary_culture;
            target.accepted_cultures = country.accepted_cultures;
            target.religion = country.religion;
            target.secondary_religion = country.secondary_religion;
            target.monarch = country.monarch;
            target.heir = country.heir;
            target.consort = country.consort;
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
            if target.accepted_cultures != country.accepted_cultures {
                target
                    .accepted_cultures
                    .retain(|c| country.accepted_cultures.contains(c));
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
            if target.consort != country.consort {
                target.consort = None;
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
        capitals,
        conflicts,
        groups,
        flags,
        presentations,
    })
}

/// 每省只保存改变归属或控制权的历史节点。开局时建立一次，切日期时直接二分。
#[derive(Debug)]
pub(super) struct PoliticalTimeline {
    entries: Vec<Vec<(Date, u32, u32)>>,
    pub(super) tags: Vec<String>,
    colors: Vec<[u8; 3]>,
}

/// 首次开局临时保留省份文件及其解析结果，时间轴和开局回放共享；换日期仍读取调用方的内容栈。
pub(super) struct ParsedProvince<'a> {
    id: u32,
    file: &'a ContentFile,
    tape: jomini::TextTape<'a>,
}

impl PoliticalTimeline {
    pub(super) fn read<'a>(
        files: &'a [ContentFile],
        definitions: &BTreeMap<String, [u8; 3]>,
        max_id: u32,
        read_status: Result<(), Error>,
    ) -> Result<(Self, Vec<ParsedProvince<'a>>), Error> {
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
        let mut parsed = Vec::with_capacity(files.len());
        for file in files {
            let id = history_id(file)?
                .parse::<usize>()
                .map_err(|_| Error::invalid(&file.path, "invalid province ID"))?;
            let line = entries
                .get_mut(id)
                .ok_or_else(|| Error::invalid(&file.path, "unknown province"))?;
            let tape = script::parse(file)?;
            let mut owner = 0;
            let mut controller = None;
            for (date, block) in
                std::iter::once((Date::from_ymd(1, 1, 1), tape.windows1252_reader()))
                    .chain(script::dated_blocks(file, &tape)?)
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
            parsed.push(ParsedProvince {
                id: id as u32,
                file,
                tape,
            });
        }
        // A parse error in an earlier file takes precedence over the next read failure.
        read_status?;
        Ok((
            Self {
                entries,
                tags,
                colors,
            },
            parsed,
        ))
    }

    pub(super) fn sample(&self, id: usize, at: Date) -> (u32, [u8; 3], Option<[u8; 3]>) {
        let line = &self.entries[id];
        let n = line.partition_point(|e| e.0 <= at);
        let (_, owner, paint) = if n > 0 { line[n - 1] } else { (at, 0, 0) };
        (
            owner,
            self.colors[owner as usize],
            (owner != 0 && paint != owner).then(|| self.colors[paint as usize]),
        )
    }
}

pub(super) fn apply_provinces(
    content: &ContentRoot,
    prepared: Option<&[ParsedProvince<'_>]>,
    at: Date,
    countries: &BTreeMap<String, [u8; 3]>,
    provinces: &mut BTreeMap<u32, Province>,
    buildings: &BTreeMap<String, BuildingDefinition>,
) -> Result<ProvinceHistory, Error> {
    let mut loaded = BTreeSet::new();
    let mut discoveries: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut colonies = BTreeMap::new();
    let mut apply =
        |id: u32, file: &ContentFile, parsed: Option<&jomini::TextTape<'_>>| -> Result<(), Error> {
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
            let fresh;
            let tape = match parsed {
                Some(tape) => tape,
                None => {
                    fresh = script::parse(file)?;
                    &fresh
                }
            };
            let (observations, colony) =
                replay_province_history(file, tape, at, countries, province, buildings)?;
            for observer in observations {
                discoveries.entry(observer).or_default().push(id);
            }
            if colony != ColonyHistory::default() {
                colonies.insert(id, colony);
            }
            Ok(())
        };
    if let Some(prepared) = prepared {
        for ParsedProvince { id, file, tape } in prepared {
            apply(*id, file, Some(tape))?;
        }
    } else {
        for path in content.text_files("history/provinces")? {
            let file = content.read(path)?;
            let id = history_id(&file)?
                .parse::<u32>()
                .map_err(|_| Error::invalid(&file.path, "invalid province history filename"))?;
            apply(id, &file, None)?;
        }
    }
    Ok(ProvinceHistory {
        loaded,
        discoveries,
        colonies,
    })
}

#[derive(Debug)]
pub(super) struct ProvinceHistory {
    pub loaded: BTreeSet<u32>,
    pub discoveries: BTreeMap<String, Vec<u32>>,
    pub colonies: BTreeMap<u32, ColonyHistory>,
}

fn replay_province_history(
    file: &ContentFile,
    tape: &jomini::TextTape<'_>,
    at: Date,
    countries: &BTreeMap<String, [u8; 3]>,
    province: &mut Province,
    buildings: &BTreeMap<String, BuildingDefinition>,
) -> Result<(BTreeSet<String>, ColonyHistory), Error> {
    let mut controller_supplied = false;
    let mut discoveries = BTreeSet::new();
    let mut colony = ColonyHistory::default();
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
                "discovered_by" => {
                    script::equal(file, operator, &name)?;
                    discoveries.insert(
                        value
                            .read_string()
                            .map_err(|error| Error::invalid(&file.path, error.to_string()))?,
                    );
                }
                "is_city" => {
                    script::equal(file, operator, &name)?;
                    colony.is_city = Some(
                        value
                            .read_scalar()
                            .map_err(|error| Error::invalid(&file.path, error.to_string()))?
                            .to_bool()
                            .map_err(|error| Error::invalid(&file.path, error.to_string()))?,
                    );
                }
                "native_size" | "native_hostileness" | "native_ferocity" => {
                    script::equal(file, operator, &name)?;
                    let slot = match name.as_ref() {
                        "native_size" => &mut colony.native_size,
                        "native_hostileness" => &mut colony.native_aggressiveness,
                        _ => &mut colony.native_ferocity,
                    };
                    *slot = Some(u32::try_from(integer(&value, file)?).map_err(|_| {
                        Error::invalid(
                            &file.path,
                            format!("{name}: expected a nonnegative integer"),
                        )
                    })?);
                }
                "latent_trade_goods" => {
                    script::equal(file, operator, &name)?;
                    let goods = value
                        .read_array()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    colony.latent_trade_goods = goods
                        .values()
                        .map(|item| {
                            item.read_string()
                                .map_err(|error| Error::invalid(&file.path, error.to_string()))
                        })
                        .collect::<Result<_, _>>()?;
                }
                "add_permanent_province_modifier" => {
                    script::equal(file, operator, &name)?;
                    let modifier = value
                        .read_object()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    for (key, op, val) in modifier.fields() {
                        if key.read_str() == "name" {
                            script::equal(file, op, "name")?;
                            if let Some(key) = optional_text(&val, file)? {
                                colony.modifiers.insert(key);
                            }
                        }
                    }
                }
                "remove_province_modifier" => {
                    script::equal(file, operator, &name)?;
                    if let Some(key) = optional_text(&value, file)? {
                        colony.modifiers.remove(&key);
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
                "capital" | "culture" | "religion" | "trade_goods" => {
                    script::equal(file, operator, &name)?;
                    let slot = match name.as_ref() {
                        "capital" => &mut province.city_name,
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
    Ok((discoveries, colony))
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

struct HistoricalCourtPerson {
    person: CourtPerson,
    monarch_name: Option<String>,
    death_date: Option<Date>,
    since: Option<Date>,
}

impl HistoricalCourtPerson {
    fn is_now_ruler(&self, ruler: &CourtPerson) -> bool {
        (self.person.name == ruler.name
            || self.monarch_name.as_deref() == Some(ruler.name.as_str()))
            && self
                .person
                .birth_date
                .zip(ruler.birth_date)
                .is_none_or(|(heir, monarch)| heir == monarch)
    }
}

fn active_at(slot: Option<HistoricalCourtPerson>, at: Date) -> Option<CourtPerson> {
    slot.filter(|entry| entry.death_date.is_none_or(|death| at < death))
        .map(|entry| entry.person)
}

fn apply_court_person(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, jomini::Windows1252Encoding>,
    day: Option<Date>,
    slot: &mut Option<HistoricalCourtPerson>,
) -> Result<(), Error> {
    if value.read_scalar().is_ok_and(|s| s.as_bytes() == b"no") {
        *slot = None;
        return Ok(());
    }
    let object = value
        .read_object()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    let mut dynasty = None;
    let mut name = None;
    let mut monarch_name = None;
    let mut birth_date = None;
    let mut death_date = None;
    let mut female = None;
    let mut adm = None;
    let mut dip = None;
    let mut mil = None;
    for (key, operator, value) in object.fields() {
        let field = key.read_str();
        let kind = field.to_ascii_lowercase();
        match kind.as_str() {
            "name" | "dynasty" | "adm" | "dip" | "mil" | "monarch_name" | "birth_date"
            | "death_date" | "female" => {
                script::equal(file, operator, &field)?;
            }
            _ => continue,
        }
        match kind.as_str() {
            "dynasty" => dynasty = Some(text_value(file, &value, "dynasty")?),
            "name" => name = Some(text_value(file, &value, "name")?),
            "monarch_name" => monarch_name = Some(text_value(file, &value, "monarch_name")?),
            "birth_date" => {
                birth_date = Date::parse(text_value(file, &value, "birth_date")?)
                    .ok()
                    .and_then(|date| GameDate::new(date.year(), date.month(), date.day()));
            }
            "death_date" => death_date = Date::parse(text_value(file, &value, "death_date")?).ok(),
            "female" => {
                female = Some(
                    value
                        .read_scalar()
                        .ok()
                        .and_then(|s| s.to_bool().ok())
                        .ok_or_else(|| Error::invalid(&file.path, "female: expected yes or no"))?,
                );
            }
            "adm" => adm = Some(whole(file, &value, "adm")?),
            "dip" => dip = Some(whole(file, &value, "dip")?),
            "mil" => mil = Some(whole(file, &value, "mil")?),
            _ => unreachable!(),
        }
    }
    if let Some(name) = name {
        *slot = Some(HistoricalCourtPerson {
            person: CourtPerson {
                name,
                adm: adm.ok_or_else(|| Error::invalid(&file.path, "person is missing adm"))?,
                dip: dip.ok_or_else(|| Error::invalid(&file.path, "person is missing dip"))?,
                mil: mil.ok_or_else(|| Error::invalid(&file.path, "person is missing mil"))?,
                dynasty,
                birth_date,
                female: female.unwrap_or_default(),
            },
            monarch_name,
            death_date,
            since: day,
        });
        return Ok(());
    }
    // 摄政只改能力，不另造一个没有名字的人。
    if let Some(entry) = slot.as_mut() {
        let person = &mut entry.person;
        if let Some(value) = adm {
            person.adm = value;
        }
        if let Some(value) = dip {
            person.dip = value;
        }
        if let Some(value) = mil {
            person.mil = value;
        }
        if dynasty.is_some() {
            person.dynasty = dynasty;
        }
    }
    Ok(())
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

    use augustus_core::{Country, GameDate};
    use jomini::common::Date;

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
    fn court_replays_birthdays_succession_and_death_at_the_bookmark() {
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
                    heir = {
                        name = "Mehmed" monarch_name = "Mehmed II Fatih"
                        dynasty = Osmanoglu birth_date = 1432.3.30 adm = 6 dip = 4 mil = 6
                    }
                    queen = {
                        name = Consort female = yes dynasty = Test
                        birth_date = 1420.2.2 death_date = 1443.8.20 adm = 1 dip = 2 mil = 3
                    }
                }
                1444.3.30 = {
                    monarch = {
                        name = "Mehmed II Fatih" dynasty = Osmanoglu
                        birth_date = 1432.3.30 adm = 6 dip = 4 mil = 6
                    }
                }
                1446.1.1 = {
                    heir = { name = "Later Heir" adm = 1 dip = 1 mil = 1 }
                }
                1446.2.1 = { heir = no }
            "#,
        )
        .unwrap();
        let at = |year, month, day| {
            let mut countries = BTreeMap::from([("TUR".to_owned(), Country::new("TUR"))]);
            apply_countries(
                &ContentRoot::new(&root),
                Date::from_ymd(year, month, day),
                &mut countries,
            )
            .unwrap();
            countries.remove("TUR").unwrap()
        };
        let consort = at(1443, 8, 19).consort.unwrap();
        assert_eq!(consort.name, "Consort");
        assert!(consort.female);
        assert!(at(1443, 8, 20).consort.is_none());
        let before = at(1444, 3, 29);
        assert_eq!(before.monarch.unwrap().name, "Murad II");
        assert_eq!(
            before
                .heir
                .unwrap()
                .age_at(GameDate::new(1444, 3, 29).unwrap()),
            Some(11)
        );
        let accession = at(1444, 3, 30);
        assert!(accession.heir.is_none());
        let monarch = accession.monarch.unwrap();
        assert_eq!(monarch.name, "Mehmed II Fatih");
        assert_eq!(monarch.dynasty.as_deref(), Some("Osmanoglu"));
        assert_eq!(
            monarch.age_at(GameDate::new(1444, 3, 30).unwrap()),
            Some(12)
        );
        assert_eq!((monarch.adm, monarch.dip, monarch.mil), (6, 4, 6));
        let heir = at(1446, 1, 1).heir.unwrap();
        assert_eq!(heir.age_at(GameDate::new(1446, 1, 1).unwrap()), None);
        assert!(at(1446, 2, 1).heir.is_none());
        let _ = fs::remove_dir_all(&root);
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
    fn colonial_history_replays_changes_at_the_bookmark() {
        let dir = province_files(&[(
            "1 - Colony.txt",
            "native_size = 15 native_hostileness = 2 native_ferocity = 1\n\
             latent_trade_goods = { coal }\n\
             add_permanent_province_modifier = { name = estuary duration = -1 }\n\
             1500.1.1 = { owner = AAA is_city = no }\n\
             1501.1.1 = { is_city = yes native_size = 1 remove_province_modifier = estuary\n\
                          latent_trade_goods = {} }",
        )]);
        let content = ContentRoot::new(dir.path());
        let at = |date| {
            let mut provinces = BTreeMap::from([(1, Province::new(ProvinceKind::Land))]);
            let history = apply_provinces(
                &content,
                None,
                Date::parse(date).unwrap(),
                &BTreeMap::from([("AAA".into(), [0; 3])]),
                &mut provinces,
                &BTreeMap::new(),
            )
            .unwrap();
            (
                provinces.remove(&1).unwrap(),
                history.colonies.into_values().next().unwrap(),
            )
        };
        let (province, colony) = at("1500.1.1");
        assert_eq!(province.owner.as_deref(), Some("AAA"));
        assert_eq!(colony.is_city, Some(false));
        assert_eq!(colony.native_size, Some(15));
        assert_eq!(colony.native_aggressiveness, Some(2));
        assert_eq!(colony.native_ferocity, Some(1));
        assert_eq!(colony.latent_trade_goods, ["coal"]);
        assert!(colony.modifiers.contains("estuary"));
        let (_, colony) = at("1501.1.1");
        assert_eq!(colony.is_city, Some(true));
        assert_eq!(colony.native_size, Some(1));
        assert!(colony.latent_trade_goods.is_empty());
        assert!(colony.modifiers.is_empty());
    }

    #[test]
    fn discovery_history_reuses_land_and_sea_tapes_at_the_bookmark() {
        let dir = province_files(&[
            (
                "1 - Land.txt",
                "discovered_by = western 1450.1.1 = { discovered_by = FRA }",
            ),
            (
                "2 - Sea.txt",
                "discovered_by = ENG 1444.11.11 = { discovered_by = FRA }",
            ),
        ]);
        let content = ContentRoot::new(dir.path());
        let files: Vec<_> = content
            .text_files("history/provinces")
            .unwrap()
            .into_iter()
            .map(|path| content.read(path).unwrap())
            .collect();
        let countries = BTreeMap::new();
        let (_, parsed) = PoliticalTimeline::read(&files, &countries, 2, Ok(())).unwrap();
        let mut provinces = BTreeMap::from([
            (1, Province::new(ProvinceKind::Land)),
            (2, Province::new(ProvinceKind::Sea)),
        ]);
        let history = apply_provinces(
            &content,
            Some(&parsed),
            Date::from_ymd(1444, 11, 11),
            &countries,
            &mut provinces,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(
            history.discoveries,
            BTreeMap::from([
                ("ENG".into(), vec![2]),
                ("FRA".into(), vec![2]),
                ("western".into(), vec![1]),
            ])
        );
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
            let sources: Vec<_> = content
                .text_files("history/provinces")
                .unwrap()
                .into_iter()
                .map(|p| content.read(p).unwrap())
                .collect();
            let (_, parsed) = PoliticalTimeline::read(&sources, &countries, 2, Ok(())).unwrap();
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
        let files = [content.read("history/provinces/1 - Province.txt").unwrap()];
        let later_error = Error::Read {
            path: "2 - Province.txt".into(),
            source: std::io::ErrorKind::NotFound.into(),
        };
        let Err(error) = PoliticalTimeline::read(&files, &BTreeMap::new(), 2, Err(later_error))
        else {
            panic!("invalid timeline succeeded")
        };
        assert!(error.to_string().ends_with("controller: expected '='"));
    }

    #[test]
    fn shared_province_file_matches_fresh_replay_and_keeps_same_day_order() {
        let dir = province_files(&[(
            "1 - Test.txt",
            "owner = AAA base_tax = 2 1450.1.1 = { owner = AAA } \
             1444.11.11 = { owner = BBB add_base_tax = 3 } \
             1444.1.1 = { base_tax = 5 } \
             1444.11.11 = { controller = --- add_base_tax = 1 add_core = AAA } \
             1445.1.1 = { controller = AAA remove_core = AAA }",
        )]);
        let root = ContentRoot::new(dir.path());
        let files = vec![root.read("history/provinces/1 - Test.txt").unwrap()];
        let countries = BTreeMap::from([("AAA".into(), [1, 2, 3]), ("BBB".into(), [4, 5, 6])]);
        let at = Date::from_ymd(1444, 11, 11);
        let (timeline, cached) = PoliticalTimeline::read(&files, &countries, 1, Ok(())).unwrap();
        for (date, controller) in [(at, None), (Date::from_ymd(1445, 1, 1), Some("AAA"))] {
            let mut fresh = BTreeMap::from([(1, Province::new(ProvinceKind::Land))]);
            let mut shared = fresh.clone();
            let buildings = BTreeMap::new();
            apply_provinces(&root, None, date, &countries, &mut fresh, &buildings).unwrap();
            apply_provinces(
                &root,
                Some(&cached),
                date,
                &countries,
                &mut shared,
                &buildings,
            )
            .unwrap();
            assert_eq!(shared, fresh);
            assert_eq!(shared[&1].owner.as_deref(), Some("BBB"));
            assert_eq!(shared[&1].controller.as_deref(), controller);
            assert_eq!(shared[&1].development.tax, Some(9));
            assert_eq!(shared[&1].cores.contains("AAA"), date == at);
        }
        assert_eq!(timeline.sample(1, at), (2, [4, 5, 6], None));
        assert_eq!(
            timeline.sample(1, Date::from_ymd(1445, 1, 1)),
            (2, [4, 5, 6], Some([1, 2, 3]))
        );
        assert_eq!(
            timeline.sample(1, Date::from_ymd(1450, 1, 1)),
            (1, [1, 2, 3], None)
        );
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
