// SPDX-License-Identifier: GPL-3.0-only

use std::path::PathBuf;

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    BuildingDefinition, Country, CourtPerson, GameDate, GovernmentHistory, GovernmentHistoryOp,
    GovernmentRules, Money, Province, replay_government_history,
};

use super::province_chronicle;
use super::{ColonyHistory, CountryPresentation, DiplomaticTie};
use jomini::{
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
    pub electors: BTreeSet<String>,
    pub capitals: CapitalHistory,
    pub conflicts: BTreeSet<String>,
    /// 开局日期及之前最后一次写出的科技组和兵种组。没有历史文件的国家不在这里。
    pub groups: BTreeMap<String, CountryGroups>,
    /// 开局日期及之前仍然立着的国家旗。历史没写过的旗不在这里。
    pub flags: BTreeMap<String, BTreeSet<String>>,
    pub presentations: BTreeMap<String, CountryPresentation>,
    pub government_operations: BTreeMap<String, GovernmentOperationRecord>,
    pub government_operation_conflicts: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GovernmentOperation {
    pub date: Option<Date>,
    pub op: GovernmentHistoryOp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GovernmentOperationRecord {
    pub path: PathBuf,
    pub operations: Vec<GovernmentOperation>,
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
                electors: Default::default(),
                capitals: Default::default(),
                conflicts: BTreeSet::new(),
                groups: BTreeMap::new(),
                flags: BTreeMap::new(),
                presentations: BTreeMap::new(),
                government_operations: BTreeMap::new(),
                government_operation_conflicts: BTreeSet::new(),
            });
        }
        Err(error) => return Err(error),
    };
    let mut electors = BTreeSet::new();
    let mut capitals = CapitalHistory::new();
    let mut loaded = BTreeSet::new();
    let mut conflicts = BTreeSet::new();
    let mut groups = BTreeMap::new();
    let mut flags = BTreeMap::new();
    let mut presentations = BTreeMap::new();
    let mut government_operations: BTreeMap<String, GovernmentOperationRecord> = BTreeMap::new();
    let mut government_operation_conflicts = BTreeSet::new();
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
        let default_mercantilism = country.mercantilism_milli;
        let mut elector = false;
        let mut presentation = CountryPresentation::default();
        let mut government_ops: Vec<GovernmentOperation> = Vec::new();
        let mut technology_group = None;
        let mut unit_type = None;
        let tape = script::parse(&file)?;
        let country_flags = country_flags(&file, &tape, at)?;
        let mut seats = Vec::new();
        let (mut ruler, mut heir, mut consort) = (None, None, None);
        let dated = script::dated_blocks(&file, &tape)?;
        for (day, block) in std::iter::once((None, tape.eu4_reader()))
            .chain(dated.into_iter().map(|(day, block)| (Some(day), block)))
        {
            for (key, operator, value) in block.fields() {
                let name = key.read_str();
                if day.is_some_and(|d| d > at) {
                    if matches!(name.as_ref(), "capital" | "fixed_capital")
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
                            if let Some(regent) =
                                apply_court_person(&file, &value, day, &mut ruler)?
                            {
                                presentation.ruler_regent = regent;
                            }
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
                        "heir" => {
                            apply_court_person(&file, &value, day, &mut heir)?;
                        }
                        "queen" => {
                            apply_court_person(&file, &value, day, &mut consort)?;
                        }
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
                        | "fixed_capital"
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
                        | "elector"
                        | "mercantilism"
                        | "government_reform"
                        | "add_government_reform"
                        | "remove_government_reform"
                        | "remove_historical_friend"
                        | "remove_historical_rival"
                        | "historical_rival"
                        | "historical_friend"
                        | "add_historical_rival"
                        | "add_historical_friend"
                ) {
                    continue;
                }
                if matches!(name.as_ref(), "capital" | "fixed_capital") {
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
                    country
                        .add_prestige_milli(integer(&value, &file)?.clamp(-200, 200) as i32 * 1000);
                } else if name == "government_rank" {
                    let rank = u8::try_from(integer(&value, &file)?)
                        .ok()
                        .filter(|rank| *rank > 0);
                    if let Some(rank) = rank {
                        government_ops.push(GovernmentOperation {
                            date: day,
                            op: GovernmentHistoryOp::SetRank(rank),
                        });
                    }
                    presentation.government_rank = rank;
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
                        "government" => {
                            if let Some(kind) = text.as_deref() {
                                government_ops.push(GovernmentOperation {
                                    date: day,
                                    op: GovernmentHistoryOp::SetGovernment(kind.to_owned()),
                                });
                            }
                            presentation.government = text;
                        }
                        "remove_government_reform" => {
                            if let Some(reform) = text.as_deref() {
                                government_ops.push(GovernmentOperation {
                                    date: day,
                                    op: GovernmentHistoryOp::RemoveReform(reform.to_owned()),
                                });
                            }
                            presentation
                                .government_reforms
                                .retain(|r| Some(r) != text.as_ref());
                        }
                        "remove_historical_friend" | "remove_historical_rival" => {
                            let label = name.trim_start_matches("remove_");
                            presentation.diplomacy.retain(|tie| {
                                tie.label != label || Some(&tie.other) != text.as_ref()
                            });
                        }
                        "elector" => elector = text.as_deref() == Some("yes"),
                        "mercantilism" => {
                            if let Some(text) = text {
                                country.mercantilism_milli =
                                    parse_percent_milli(&file, "mercantilism", &text)?;
                            }
                        }
                        "government_reform" | "add_government_reform" => {
                            if let Some(reform) = text {
                                government_ops.push(GovernmentOperation {
                                    date: day,
                                    op: GovernmentHistoryOp::AddReform(reform.clone()),
                                });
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
            if elector {
                electors.insert(tag.clone());
            }
            target.mercantilism_milli = country.mercantilism_milli;
            target.capital = country.capital;
            target.prestige_milli = country.prestige_milli;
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
            government_operations.insert(
                tag.clone(),
                GovernmentOperationRecord {
                    path: file.path.clone(),
                    operations: government_ops,
                },
            );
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
            if electors.contains(&tag) != elector {
                electors.remove(&tag);
                conflicts.insert(tag.clone());
            }
            if target.mercantilism_milli != country.mercantilism_milli {
                target.mercantilism_milli = default_mercantilism;
                conflicts.insert(tag.clone());
            }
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
                conflicts.insert(tag.clone());
            }
            let same_operations = government_operations
                .get(&tag)
                .is_some_and(|record| record.operations == government_ops);
            if !same_operations {
                government_operations.remove(&tag);
                government_operation_conflicts.insert(tag);
            }
        }
    }
    // 对历史冲突的国家使用核心层的君主能力回退规则。
    for tag in &conflicts {
        countries.get_mut(tag).expect("loaded country").monarch = None;
    }
    Ok(CountryHistory {
        electors,
        capitals,
        conflicts,
        groups,
        flags,
        presentations,
        government_operations,
        government_operation_conflicts,
    })
}

/// 用正式政体与改革声明重放历史顺序操作，生成国家运行态种子与私有履历行。
pub(super) fn apply_governments(
    countries: &mut BTreeMap<String, Country>,
    history: &mut CountryHistory,
    rules: &GovernmentRules,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> BTreeMap<String, GovernmentHistory> {
    let mut world_history = BTreeMap::new();
    if rules.governments.is_empty() {
        return world_history;
    }
    let CountryHistory {
        government_operations,
        government_operation_conflicts,
        presentations,
        ..
    } = history;
    for tag in government_operation_conflicts.iter() {
        if let Some(country) = countries.get_mut(tag) {
            country.government = None;
            country.reform_progress_milli = 0;
        }
        if let Some(presentation) = presentations.get_mut(tag) {
            presentation.government = None;
            presentation.government_reforms.clear();
        }
        diagnostics.push(crate::ScriptDiagnostic::File {
            path: PathBuf::from("history/countries"),
            message: format!(
                "country {tag} has conflicting government history across duplicate files; no government seeded"
            ),
        });
    }
    for (tag, record) in government_operations.iter() {
        let ops: Vec<GovernmentHistoryOp> = record
            .operations
            .iter()
            .map(|entry| entry.op.clone())
            .collect();
        let replay = replay_government_history(rules, &ops);
        for issue in &replay.issues {
            let date = record
                .operations
                .get(issue.index)
                .and_then(|entry| entry.date)
                .map_or_else(
                    || "opening".to_owned(),
                    |day| format!("{}.{}.{}", day.year(), day.month(), day.day()),
                );
            diagnostics.push(crate::ScriptDiagnostic::File {
                path: record.path.clone(),
                message: format!(
                    "country {tag} government history at {date}: {} ({:?})",
                    issue.kind.message(),
                    issue.op
                ),
            });
        }
        let Some(country) = countries.get_mut(tag) else {
            continue;
        };
        match replay.government {
            Some(government) => {
                country.government = Some(government.clone());
                country.reform_progress_milli = 0;
                if let Some(history_row) = replay.history {
                    world_history.insert(tag.clone(), history_row);
                }
                if let Some(presentation) = presentations.get_mut(tag) {
                    presentation.government = Some(government.kind.clone());
                    presentation.government_reforms = government
                        .selected_reforms()
                        .into_iter()
                        .map(str::to_owned)
                        .collect();
                }
            }
            None => {
                country.government = None;
                country.reform_progress_milli = 0;
                if let Some(presentation) = presentations.get_mut(tag) {
                    presentation.government = None;
                    presentation.government_reforms.clear();
                }
            }
        }
    }
    world_history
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
        end_date: GameDate,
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
            for (date, block) in std::iter::once((Date::from_ymd(1, 1, 1), tape.eu4_reader()))
                .chain(script::dated_blocks(file, &tape)?)
            {
                if date > Date::from_ymd(end_date.year(), end_date.month(), end_date.day()) {
                    break;
                }
                let old = (owner, controller);
                let mut owner_set = false;
                let mut controller_set = false;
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
                        owner_set = true;
                    } else {
                        controller = Some(n);
                        controller_set = true;
                    }
                }
                if owner_set && !controller_set {
                    controller = None;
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
    let mut claims = BTreeMap::new();
    let mut colonies = BTreeMap::new();
    let mut trade_centers = BTreeMap::new();
    let mut chronicles = BTreeMap::new();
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
            let mut province_claims = BTreeSet::new();
            let (observations, colony, center) = replay_province_history(
                file,
                tape,
                at,
                countries,
                province,
                buildings,
                &mut province_claims,
            )?;
            if center > 0 {
                trade_centers.insert(id, center);
            }
            if !province_claims.is_empty() {
                claims.insert(id, province_claims);
            }
            for observer in observations {
                discoveries.entry(observer).or_default().push(id);
            }
            if colony != ColonyHistory::default() {
                colonies.insert(id, colony);
            }
            let chronicle = province_chronicle::read(file, tape, at, buildings)?;
            if !chronicle.is_empty() {
                chronicles.insert(id, chronicle);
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
        trade_centers,
        claims,
        loaded,
        discoveries,
        colonies,
        chronicles,
    })
}

#[derive(Debug)]
pub(super) struct ProvinceHistory {
    pub trade_centers: BTreeMap<u32, u8>,
    pub claims: BTreeMap<u32, BTreeSet<String>>,
    pub loaded: BTreeSet<u32>,
    pub discoveries: BTreeMap<String, Vec<u32>>,
    pub colonies: BTreeMap<u32, ColonyHistory>,
    pub chronicles: BTreeMap<u32, Vec<province_chronicle::Record>>,
}

fn replay_province_history(
    file: &ContentFile,
    tape: &jomini::TextTape<'_>,
    at: Date,
    countries: &BTreeMap<String, [u8; 3]>,
    province: &mut Province,
    buildings: &BTreeMap<String, BuildingDefinition>,
    claims: &mut BTreeSet<String>,
) -> Result<(BTreeSet<String>, ColonyHistory, u8), Error> {
    let mut center = 0;
    let mut discoveries = BTreeSet::new();
    let mut colony = ColonyHistory::default();
    for block in script::history_blocks(file, tape, at)? {
        let mut controller_supplied = false;
        let mut owner_set = false;
        for (key, operator, value) in block.fields() {
            let name = key.read_str();
            match name.as_ref() {
                "hre" => {
                    script::equal(file, operator, &name)?;
                    province.hre = optional_text(&value, file)?.as_deref() == Some("yes");
                }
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
                        owner_set = true;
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
                "add_core" | "remove_core" | "add_claim" | "remove_claim" => {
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
                    let tags = if name.ends_with("_claim") {
                        &mut *claims
                    } else {
                        &mut province.cores
                    };
                    if name.starts_with("add_") {
                        tags.insert(tag);
                    } else {
                        tags.remove(&tag);
                    }
                }
                "local_autonomy" => {
                    script::equal(file, operator, &name)?;
                    let text = value
                        .read_string()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    province.local_autonomy_milli =
                        parse_percent_milli(file, "local_autonomy", &text)?;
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
                "center_of_trade" => {
                    center = u8::try_from(integer(&value, file)?)
                        .map_err(|_| Error::invalid(&file.path, "invalid trade center"))?;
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
        if owner_set && !controller_supplied {
            province.controller.clone_from(&province.owner);
        }
    }
    Ok((discoveries, colony, center))
}

fn parse_percent_milli(file: &ContentFile, key: &str, text: &str) -> Result<u32, Error> {
    let milli = text
        .parse::<Money>()
        .ok()
        .filter(|value| (Money::ZERO..=Money::from(100)).contains(value))
        .map(|percent| percent * Money::from(1_000))
        .filter(|milli| milli.fract().is_zero())
        .and_then(|milli| u32::try_from(milli).ok());
    milli.ok_or_else(|| {
        Error::invalid(
            &file.path,
            format!("{key} must be in 0..=100 with at most three decimal places"),
        )
    })
}

pub(super) fn load_advisors(content: &ContentRoot) -> Result<AdvisorBook, Error> {
    let types = advisor_types(content)?;
    let mut pool = Vec::new();
    for path in content.text_files("history/advisors")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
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
        for (key, operator, value) in tape.eu4_reader().fields() {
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

/// 更新宫廷人员；替换人员或声明 `regent` 时返回摄政状态。
fn apply_court_person(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
    day: Option<Date>,
    slot: &mut Option<HistoricalCourtPerson>,
) -> Result<Option<bool>, Error> {
    if value.read_scalar().is_ok_and(|s| s.as_bytes() == b"no") {
        *slot = None;
        return Ok(Some(false));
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
    let mut regent = None;
    let mut adm = None;
    let mut dip = None;
    let mut mil = None;
    for (key, operator, value) in object.fields() {
        let field = key.read_str();
        let kind = field.to_ascii_lowercase();
        match kind.as_str() {
            "name" | "dynasty" | "adm" | "dip" | "mil" | "monarch_name" | "birth_date"
            | "death_date" | "female" | "regent" => {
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
            "female" | "regent" => {
                let flag = value
                    .read_scalar()
                    .ok()
                    .and_then(|s| s.to_bool().ok())
                    .ok_or_else(|| {
                        Error::invalid(&file.path, format!("{field}: expected yes or no"))
                    })?;
                if kind == "female" {
                    female = Some(flag);
                } else {
                    regent = Some(flag);
                }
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
        return Ok(Some(regent.unwrap_or_default()));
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
    Ok(regent)
}

fn text_value(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
    field: &str,
) -> Result<String, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, format!("{field}: {error}")))
}

fn whole(
    file: &ContentFile,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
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
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
) -> Result<Option<String>, Error> {
    let text = value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    Ok((text != "---" && !text.is_empty()).then_some(text))
}

fn integer(
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
) -> Result<i64, Error> {
    value
        .read_scalar()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
        .to_i64()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))
}
