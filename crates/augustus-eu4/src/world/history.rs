// SPDX-License-Identifier: GPL-3.0-only

use std::path::PathBuf;

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    BuildingDefinition, Country, CourtPerson, FaithHistoryOp, FaithResourceKind, GameDate,
    GovernmentHistory, GovernmentHistoryOp, GovernmentRules, Money, Province, World,
    replay_government_history,
    script::{ModifierDef, ScriptCatalog, TimedModifier},
};

use super::province_chronicle;
use super::{ColonyHistory, CountryPresentation, DiplomaticTie};
use jomini::{
    common::{Date, PdsDate},
    text::{ObjectReader, ValueReader},
};

use crate::{
    Error,
    content::{ContentFile, ContentRoot, ContentStack},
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
    /// 开局日期有效的国家历史修正。
    pub initial_modifiers: BTreeMap<String, Vec<TimedModifier>>,
    /// 历史修正或资源写入需要玩家席位（例如 `ai = no`）而无法在装配期判定的国家。
    pub history_requires_seat: BTreeSet<String>,
    /// 历史中可证明的开局信仰事实（改教、实际在位者变化与资源增减）。
    pub faith_history: BTreeMap<String, FaithHistoryRecord>,
    /// 重复国家历史文件给出不同信仰事实的国家；不择一硬加。
    pub faith_history_conflicts: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FaithHistoryRecord {
    pub path: PathBuf,
    pub ops: Vec<FaithHistoryOp>,
    pub issues: Vec<String>,
}

#[derive(Default)]
struct FaithOps {
    ops: Vec<FaithHistoryOp>,
    issues: Vec<String>,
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
    types: BTreeMap<String, augustus_core::AdvisorType>,
    pool: Vec<PooledAdvisor>,
}

impl AdvisorBook {
    pub(super) fn stored(&self) -> usize {
        self.types.len() + self.pool.len()
    }
}

#[derive(Debug, Clone)]
struct PooledAdvisor {
    name: String,
    skill: u32,
    kind: String,
    location: Option<u32>,
    from: Option<GameDate>,
    until: Option<GameDate>,
    discounted: bool,
    female: bool,
}

impl AdvisorBook {
    pub(super) fn install(
        &self,
        world: World,
        defines: &crate::Defines,
        opening: GameDate,
        start_year: i16,
        women: bool,
    ) -> Result<World, Error> {
        if self.types.is_empty() {
            return Ok(world);
        }
        let rules = augustus_core::AdvisorRules {
            types: self.types.clone(),
            opening,
            start_year,
            base: defines
                .money("NEconomy", "ADVISOR_COST")?
                .unwrap_or(Money::ONE),
            yearly: defines
                .money("NCountry", "ADVISOR_COST_INCREASE_PER_YEAR")?
                .unwrap_or(Money::ZERO),
            discount: defines
                .money("NCountry", "SCRIPTED_ADVISOR_DISCOUNT")?
                .unwrap_or(Money::ONE),
            max_skill: defines
                .u32("NCountry", "MAXIMUM_ADVISOR_SKILL")?
                .unwrap_or(3),
        };
        let records = self
            .pool
            .iter()
            .filter(|h| !h.female || women)
            .filter_map(|h| {
                Some(augustus_core::HistoricalAdvisor {
                    kind: h.kind.clone(),
                    name: h.name.clone(),
                    skill: h.skill,
                    location: h.location?,
                    from: h.from?,
                    until: h.until?,
                    discounted: h.discounted,
                })
            })
            .collect();
        Ok(world.with_advisors(rules, records))
    }
}

pub(super) fn apply_countries(
    content: &ContentRoot,
    at: Date,
    countries: &mut BTreeMap<String, Country>,
    dlcs: &BTreeSet<String>,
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
                initial_modifiers: BTreeMap::new(),
                history_requires_seat: BTreeSet::new(),
                faith_history: BTreeMap::new(),
                faith_history_conflicts: BTreeSet::new(),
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
    let mut initial_modifiers_by_country: BTreeMap<String, Vec<TimedModifier>> = BTreeMap::new();
    let mut history_requires_seat = BTreeSet::new();
    let mut faith_history: BTreeMap<String, FaithHistoryRecord> = BTreeMap::new();
    let mut faith_history_conflicts = BTreeSet::new();
    let opening_date = GameDate::new(at.year(), at.month(), at.day())
        .ok_or_else(|| Error::invalid("opening date", "invalid opening date"))?;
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
        let mut initial_modifiers: Vec<TimedModifier> = Vec::new();
        let mut faith = FaithOps::default();
        let mut requires_seat = false;
        let mut technology_group = None;
        let mut unit_type = None;
        let tape = script::parse(&file)?;
        let country_flags = country_flags(&file, &tape, at)?;
        let mut seats = Vec::new();
        use augustus_core::court::Role;
        let (mut ruler, mut heir, mut consort): (
            Option<HistoricalCourtPerson>,
            Option<HistoricalCourtPerson>,
            Option<HistoricalCourtPerson>,
        ) = (None, None, None);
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
                if let Some(kind) = faith_adjust_kind(&name) {
                    record_faith_adjust(&value, &file, &name, kind, &mut faith);
                    continue;
                }
                if matches!(
                    name.as_ref(),
                    "if" | "add_country_modifier"
                        | "remove_country_modifier"
                        | "add_government_power"
                ) {
                    apply_history_subset_effect(
                        &file,
                        &name,
                        &value,
                        day,
                        opening_date,
                        dlcs,
                        &mut initial_modifiers,
                        &mut requires_seat,
                        &mut faith,
                    )?;
                    continue;
                }
                let slot = match name.as_ref() {
                    "add_ruler_personality"
                    | "set_ruler_flag"
                    | "clr_ruler_flag"
                    | "remove_ruler_personality" => ruler.as_mut(),
                    "add_heir_personality" | "remove_heir_personality" => heir.as_mut(),
                    "add_consort_personality" | "remove_consort_personality" => consort.as_mut(),
                    _ => None,
                };
                if let Some(entry) = slot
                    && let Ok(key) = text_value(&file, &value, &name)
                {
                    match name.as_ref() {
                        "set_ruler_flag" => {
                            entry.office.flags.insert(key);
                        }
                        "clr_ruler_flag" => {
                            entry.office.flags.remove(&key);
                        }
                        k if k.starts_with("remove_") => {
                            entry.office.traits.remove(&key);
                        }
                        _ => {
                            entry
                                .office
                                .traits
                                .entry(key)
                                .or_insert(day.and_then(game_day).unwrap_or(opening_date));
                        }
                    }
                    continue;
                }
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
                            if ruler.as_ref().is_some_and(|r| {
                                previous.as_ref().is_some_and(|(name, birth)| {
                                    name != &r.person.name || *birth != r.person.birth_date
                                })
                            }) {
                                faith.ops.push(FaithHistoryOp::RulerChanged);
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
                        "religion" => {
                            if let Some(religion) = &text {
                                faith
                                    .ops
                                    .push(FaithHistoryOp::SetReligion(religion.clone()));
                            }
                            country.religion = text;
                        }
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
        for (role, entry) in [
            (Role::Ruler, &ruler),
            (Role::Heir, &heir),
            (Role::Consort, &consort),
        ] {
            if let Some(entry) = entry {
                let mut office = entry.office.clone();
                office.regent = role == Role::Ruler
                    && (presentation.ruler_regent
                        || entry
                            .person
                            .age_at(opening_date)
                            .is_some_and(|age| age < 15));
                country.opening_court.insert(role, office);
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
            target.opening_court = country.opening_court;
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
            faith_history.insert(
                tag.clone(),
                FaithHistoryRecord {
                    path: file.path.clone(),
                    ops: faith.ops,
                    issues: faith.issues,
                },
            );
            if !initial_modifiers.is_empty() {
                initial_modifiers_by_country.insert(tag.clone(), initial_modifiers);
            }
            if requires_seat {
                history_requires_seat.insert(tag.clone());
            }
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
                government_operation_conflicts.insert(tag.clone());
            }
            let same_faith = faith_history
                .get(&tag)
                .is_some_and(|record| record.ops == faith.ops && record.issues == faith.issues);
            if !same_faith {
                faith_history.remove(&tag);
                faith_history_conflicts.insert(tag.clone());
            }
            let existing = initial_modifiers_by_country.entry(tag.clone()).or_default();
            existing.retain(|entry| initial_modifiers.contains(entry));
            if requires_seat {
                history_requires_seat.insert(tag.clone());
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
        initial_modifiers: initial_modifiers_by_country,
        history_requires_seat,
        faith_history,
        faith_history_conflicts,
    })
}

/// 补齐历史引用的修正定义，返回仅供查阅、不应在开局生效的静态修正名。
pub(super) fn link_initial_modifiers(
    stack: &ContentStack,
    macros: &script::Macros,
    initial: &BTreeMap<String, Vec<TimedModifier>>,
    catalog: &mut ScriptCatalog,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> BTreeSet<String> {
    let mut catalog_only = BTreeSet::new();
    let mut missing: BTreeSet<&str> = initial
        .values()
        .flatten()
        .map(|entry| entry.id.as_str())
        .filter(|name| !catalog.modifiers.contains_key(*name))
        .collect();
    for dir in ["common/event_modifiers", "common/static_modifiers"] {
        if missing.is_empty() {
            break;
        }
        let referenced = (dir == "common/static_modifiers")
            .then(|| script::referenced_static_modifiers(&catalog.government_rules));
        script::declarations(stack, dir, macros, diagnostics, |compiler, field| {
            if !missing.contains(field.key.as_str()) {
                return;
            }
            if let Some(names) = &referenced
                && !names.contains(&field.key)
            {
                catalog_only.insert(field.key.clone());
            }
            let (values, power_values, unsupported_keys, invalid_keys) =
                compiler.modifiers_with_power_values(field, &catalog.government_rules);
            catalog.modifiers.insert(
                field.key.clone(),
                ModifierDef {
                    id: field.key.clone(),
                    values: values.into_iter().collect(),
                    power_values,
                    unsupported_keys,
                    invalid_keys,
                },
            );
        });
        missing.retain(|name| !catalog.modifiers.contains_key(*name));
    }
    diagnostics.extend(
        missing
            .into_iter()
            .map(|name| crate::ScriptDiagnostic::File {
                path: PathBuf::from("history/countries"),
                message: format!("unknown opening country modifier: {name}"),
            }),
    );
    catalog_only
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryGate {
    True,
    False,
    Unknown,
    Seat,
}

impl HistoryGate {
    fn from_bool(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }

    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::False, _) | (_, Self::False) => Self::False,
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::Seat, _) | (_, Self::Seat) => Self::Seat,
            (Self::True, Self::True) => Self::True,
        }
    }

    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::True, _) | (_, Self::True) => Self::True,
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::Seat, _) | (_, Self::Seat) => Self::Seat,
            (Self::False, Self::False) => Self::False,
        }
    }

    fn negate(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            Self::Unknown | Self::Seat => Self::Unknown,
        }
    }
}

fn history_object_gate(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
    dlcs: &BTreeSet<String>,
) -> Result<HistoryGate, Error> {
    let mut gate = HistoryGate::True;
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        script::equal(file, operator, &name)?;
        let condition = match name.as_ref() {
            "AND" | "and" => {
                let child = value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                history_object_gate(file, &child, dlcs)?
            }
            "OR" | "or" => {
                let child = value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                history_object_any_gate(file, &child, dlcs)?
            }
            "NOT" | "not" => {
                let child = value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                history_object_gate(file, &child, dlcs)?.negate()
            }
            "has_dlc" => {
                let dlc = value
                    .read_string()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                HistoryGate::from_bool(dlcs.contains(&dlc))
            }
            "ai" => HistoryGate::Seat,
            _ => HistoryGate::Unknown,
        };
        gate = gate.and(condition);
        if gate == HistoryGate::False {
            break;
        }
    }
    Ok(gate)
}

fn history_object_any_gate(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
    dlcs: &BTreeSet<String>,
) -> Result<HistoryGate, Error> {
    let mut gate = HistoryGate::False;
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        script::equal(file, operator, &name)?;
        let condition = match name.as_ref() {
            "AND" | "and" => {
                let child = value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                history_object_gate(file, &child, dlcs)?
            }
            "OR" | "or" => {
                let child = value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                history_object_any_gate(file, &child, dlcs)?
            }
            "NOT" | "not" => {
                let child = value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                history_object_gate(file, &child, dlcs)?.negate()
            }
            "has_dlc" => {
                let dlc = value
                    .read_string()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                HistoryGate::from_bool(dlcs.contains(&dlc))
            }
            "ai" => HistoryGate::Seat,
            _ => HistoryGate::Unknown,
        };
        gate = gate.or(condition);
        if gate == HistoryGate::True {
            break;
        }
    }
    Ok(gate)
}

fn history_object_contains_key(
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
    target: &str,
) -> bool {
    for (key, _operator, value) in object.fields() {
        if key.read_str() == target {
            return true;
        }
        if let Ok(child) = value.read_object()
            && history_object_contains_key(&child, target)
        {
            return true;
        }
    }
    false
}

fn history_day_to_game_date(day: Date) -> Result<GameDate, Error> {
    GameDate::new(day.year(), day.month(), day.day())
        .ok_or_else(|| Error::invalid("history/countries", "invalid history date"))
}

#[allow(clippy::too_many_arguments)]
fn apply_history_subset_effect(
    file: &ContentFile,
    name: &str,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    day: Option<Date>,
    opening_date: GameDate,
    dlcs: &BTreeSet<String>,
    initial_modifiers: &mut Vec<TimedModifier>,
    requires_seat: &mut bool,
    faith: &mut FaithOps,
) -> Result<(), Error> {
    match name {
        "if" => {
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            let mut has_limit = false;
            let mut gate = HistoryGate::True;
            for (key, operator, value) in object.fields() {
                let field = key.read_str();
                if field != "limit" {
                    continue;
                }
                script::equal(file, operator, &field)?;
                let limit = value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                gate = history_object_gate(file, &limit, dlcs)?;
                has_limit = true;
                break;
            }
            if !has_limit {
                return Ok(());
            }
            match gate {
                HistoryGate::True => apply_history_object_effects(
                    file,
                    &object,
                    day,
                    opening_date,
                    dlcs,
                    initial_modifiers,
                    requires_seat,
                    faith,
                ),
                HistoryGate::Seat => {
                    if history_object_contains_key(&object, "add_government_power") {
                        *requires_seat = true;
                    }
                    if FAITH_ADJUST_KEYS
                        .iter()
                        .any(|key| history_object_contains_key(&object, key))
                    {
                        *requires_seat = true;
                        faith.issues.push(
                            "seat-dependent faith history adjustment is deferred to the authority seat"
                                .into(),
                        );
                    }
                    Ok(())
                }
                HistoryGate::False => Ok(()),
                HistoryGate::Unknown => {
                    if FAITH_ADJUST_KEYS
                        .iter()
                        .any(|key| history_object_contains_key(&object, key))
                    {
                        faith.issues.push(
                            "faith history adjustment under an unknown history condition was skipped"
                                .into(),
                        );
                    }
                    Ok(())
                }
            }
        }
        "add_country_modifier" => {
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            let mut modifier = None;
            let mut duration: Option<i64> = None;
            let mut hidden = false;
            for (key, operator, value) in object.fields() {
                let field = key.read_str();
                match field.as_ref() {
                    "name" => {
                        script::equal(file, operator, &field)?;
                        modifier = Some(
                            value
                                .read_string()
                                .map_err(|error| Error::invalid(&file.path, error.to_string()))?,
                        );
                    }
                    "hidden" => {
                        script::equal(file, operator, &field)?;
                        hidden = optional_text(&value, file)?.as_deref() == Some("yes");
                    }
                    "duration" => {
                        script::equal(file, operator, &field)?;
                        let scalar = value
                            .read_scalar()
                            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                        duration = Some(
                            scalar
                                .to_i64()
                                .map_err(|error| Error::invalid(&file.path, error.to_string()))?,
                        );
                    }
                    _ => {}
                }
            }
            let Some(modifier) = modifier else {
                return Ok(());
            };
            let effective = match day {
                Some(day) => history_day_to_game_date(day)?,
                None => opening_date,
            };
            let expires_on = match duration {
                None | Some(-1) => None,
                Some(days) if days >= 0 => {
                    let days = u32::try_from(days)
                        .map_err(|_| Error::invalid(&file.path, "duration overflow"))?;
                    let expires = effective
                        .checked_add_days(days)
                        .ok_or_else(|| Error::invalid(&file.path, "duration overflow"))?;
                    if expires <= opening_date {
                        return Ok(());
                    }
                    Some(expires)
                }
                Some(_) => return Ok(()),
            };
            if let Some(position) = initial_modifiers
                .iter()
                .position(|entry| entry.id == modifier)
            {
                initial_modifiers.remove(position);
            }
            initial_modifiers.push(TimedModifier {
                id: modifier,
                expires_on,
                hidden,
            });
            Ok(())
        }
        "remove_country_modifier" => {
            let modifier = value
                .read_string()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            initial_modifiers.retain(|entry| entry.id != modifier);
            Ok(())
        }
        "add_government_power" => {
            *requires_seat = true;
            Ok(())
        }
        "add_piety" | "add_karma" | "add_harmony" | "add_fervor" => {
            let kind = faith_adjust_kind(name).expect("matched faith adjustment key");
            record_faith_adjust(value, file, name, kind, faith);
            Ok(())
        }
        _ => Ok(()),
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_history_object_effects(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
    day: Option<Date>,
    opening_date: GameDate,
    dlcs: &BTreeSet<String>,
    initial_modifiers: &mut Vec<TimedModifier>,
    requires_seat: &mut bool,
    faith: &mut FaithOps,
) -> Result<(), Error> {
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        if name == "limit" {
            continue;
        }
        if !matches!(
            name.as_ref(),
            "if" | "add_country_modifier"
                | "remove_country_modifier"
                | "add_government_power"
                | "add_piety"
                | "add_karma"
                | "add_harmony"
                | "add_fervor"
        ) {
            continue;
        }
        script::equal(file, operator, &name)?;
        apply_history_subset_effect(
            file,
            &name,
            &value,
            day,
            opening_date,
            dlcs,
            initial_modifiers,
            requires_seat,
            faith,
        )?;
    }
    Ok(())
}

const FAITH_ADJUST_KEYS: [&str; 4] = ["add_piety", "add_karma", "add_harmony", "add_fervor"];

fn faith_adjust_kind(name: &str) -> Option<FaithResourceKind> {
    match name {
        "add_piety" => Some(FaithResourceKind::Piety),
        "add_karma" => Some(FaithResourceKind::Karma),
        "add_harmony" => Some(FaithResourceKind::Harmony),
        "add_fervor" => Some(FaithResourceKind::Fervor),
        _ => None,
    }
}

fn parse_faith_micro(text: &str) -> Option<i64> {
    let value = text.trim().parse::<Money>().ok()?;
    let mantissa = value.mantissa();
    let scale = value.scale();
    let micro = if scale <= 6 {
        mantissa.checked_mul(10i128.pow(6 - scale))?
    } else {
        let divisor = 10i128.pow(scale - 6);
        if mantissa % divisor != 0 {
            return None;
        }
        mantissa / divisor
    };
    i64::try_from(micro).ok()
}

fn record_faith_adjust(
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
    key: &str,
    kind: FaithResourceKind,
    faith: &mut FaithOps,
) {
    match optional_text(value, file)
        .ok()
        .flatten()
        .as_deref()
        .and_then(parse_faith_micro)
    {
        Some(delta_micro) => faith.ops.push(FaithHistoryOp::Adjust { kind, delta_micro }),
        None => faith
            .issues
            .push(format!("{key} has an invalid or unrepresentable value")),
    }
}

/// 在最终国教、启用集合与领土索引就绪后安装开局信仰状态与诊断。
pub(super) fn install_faith_states(
    world: &mut World,
    records: &BTreeMap<String, FaithHistoryRecord>,
    conflicts: &BTreeSet<String>,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) {
    for tag in conflicts {
        diagnostics.push(crate::ScriptDiagnostic::File {
            path: PathBuf::from("history/countries"),
            message: format!(
                "country {tag} has conflicting faith history across duplicate files; no faith state seeded"
            ),
        });
    }
    for (tag, record) in records {
        for issue in &record.issues {
            diagnostics.push(crate::ScriptDiagnostic::File {
                path: record.path.clone(),
                message: format!("country {tag} faith history: {issue}"),
            });
        }
        if conflicts.contains(tag) {
            continue;
        }
        match world.install_opening_faith_history(tag, &record.ops) {
            Ok(issues) => {
                for issue in issues {
                    diagnostics.push(crate::ScriptDiagnostic::File {
                        path: record.path.clone(),
                        message: format!("country {tag} faith history: {issue}"),
                    });
                }
            }
            Err(error) => diagnostics.push(crate::ScriptDiagnostic::File {
                path: record.path.clone(),
                message: format!("country {tag} faith history could not be installed: {error}"),
            }),
        }
    }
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
    let mut parliament = BTreeMap::new();
    let mut diagnostics = Vec::new();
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
            let (observations, colony, center, seat) = replay_province_history(
                file,
                tape,
                at,
                countries,
                province,
                buildings,
                &mut province_claims,
            )?;
            if let Some(value) = seat.value {
                parliament.insert(id, value);
            }
            for message in seat.issues {
                diagnostics.push(crate::ScriptDiagnostic::File {
                    path: file.path.clone(),
                    message,
                });
            }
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
        parliament,
        diagnostics,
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
    pub parliament: BTreeMap<u32, bool>,
    pub diagnostics: Vec<crate::ScriptDiagnostic>,
    pub trade_centers: BTreeMap<u32, u8>,
    pub claims: BTreeMap<u32, BTreeSet<String>>,
    pub loaded: BTreeSet<u32>,
    pub discoveries: BTreeMap<String, Vec<u32>>,
    pub colonies: BTreeMap<u32, ColonyHistory>,
    pub chronicles: BTreeMap<u32, Vec<province_chronicle::Record>>,
}

#[derive(Default)]
struct SeatHistory {
    value: Option<bool>,
    issues: Vec<String>,
}

fn replay_province_history(
    file: &ContentFile,
    tape: &jomini::TextTape<'_>,
    at: Date,
    countries: &BTreeMap<String, [u8; 3]>,
    province: &mut Province,
    buildings: &BTreeMap<String, BuildingDefinition>,
    claims: &mut BTreeSet<String>,
) -> Result<(BTreeSet<String>, ColonyHistory, u8, SeatHistory), Error> {
    let mut seat = SeatHistory::default();
    let mut center = 0;
    let mut discoveries = BTreeSet::new();
    let mut colony = ColonyHistory::default();
    let root = std::iter::once((None, tape.eu4_reader()));
    let dated = script::dated_blocks(file, tape)?
        .into_iter()
        .take_while(|(date, _)| *date <= at)
        .map(|(date, block)| (Some(date), block));
    let mut last = None;
    for (date, block) in root.chain(dated) {
        let mut controller_supplied = false;
        let mut owner_set = false;
        for (key, operator, value) in block.fields() {
            let name = key.read_str();
            match name.as_ref() {
                "seat_in_parliament" => {
                    script::equal(file, operator, &name)?;
                    let Some(next) = value.read_scalar().ok().and_then(|v| v.to_bool().ok()) else {
                        seat.issues
                            .push(format!("invalid seat_in_parliament at {date:?}"));
                        continue;
                    };
                    if last == Some(date) && seat.value != Some(next) {
                        seat.issues.push(format!(
                            "conflicting seat_in_parliament at {date:?}, last declaration wins"
                        ));
                    }
                    last = Some(date);
                    seat.value = Some(next);
                }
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
    Ok((discoveries, colony, center, seat))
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
            let (mut from, mut until, mut location) = (None, None, None);
            let (mut discounted, mut female) = (false, false);
            let mut name = None;
            let mut skill = None;
            let mut kind = None;
            for (key, operator, value) in object.fields() {
                let field = key.read_str();
                match field.as_ref() {
                    "date" | "death_date" | "location" | "discount" | "female" | "name"
                    | "skill" | "type" => script::equal(&file, operator, &field)?,
                    _ => continue,
                }
                match field.as_ref() {
                    "location" => location = Some(whole(&file, &value, "location")?),
                    "date" | "death_date" => {
                        let day = Date::parse(text_value(&file, &value, &field)?)
                            .ok()
                            .and_then(|d| GameDate::new(d.year(), d.month(), d.day()));
                        if field == "date" {
                            from = day;
                        } else {
                            until = day;
                        }
                    }
                    "discount" => discounted = text_value(&file, &value, "discount")? == "yes",
                    "female" => female = text_value(&file, &value, "female")? == "yes",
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
            types.get(&kind).ok_or_else(|| {
                Error::invalid(
                    &file.path,
                    format!("{name} has unknown advisor type {kind}"),
                )
            })?;
            pool.push(PooledAdvisor {
                name,
                skill,
                kind,
                location,
                from,
                until,
                discounted,
                female,
            });
        }
    }
    Ok(AdvisorBook { types, pool })
}

fn advisor_types(
    content: &ContentRoot,
) -> Result<BTreeMap<String, augustus_core::AdvisorType>, Error> {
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
                    "ADM" => augustus_core::MonarchPowerKind::Adm,
                    "DIP" => augustus_core::MonarchPowerKind::Dip,
                    "MIL" => augustus_core::MonarchPowerKind::Mil,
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
            // 条件权重尚未求值时仅生成无条件可选的类型。
            let generate = object
                .fields()
                .all(|(key, _, value)| match key.read_str().as_ref() {
                    "chance" => value.read_object().is_ok_and(|chance| {
                        chance.fields().all(|(k, _, v)| {
                            k.read_str() == "factor"
                                && v.read_str()
                                    .ok()
                                    .and_then(|x| x.parse::<Money>().ok())
                                    .is_some_and(|x| x > Money::ZERO)
                        })
                    }),
                    "allow" | "potential" | "trigger" => false,
                    _ => true,
                });
            let modifiers = super::economy::modifier_values(&file, &object)?;
            if types
                .insert(
                    name.clone(),
                    augustus_core::AdvisorType {
                        power,
                        generate,
                        modifiers,
                    },
                )
                .is_some()
            {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate advisor type {name}"),
                ));
            }
        }
    }
    Ok(types)
}

fn game_day(d: Date) -> Option<GameDate> {
    GameDate::new(d.year(), d.month(), d.day())
}
struct HistoricalCourtPerson {
    office: augustus_core::court::Appointment,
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
    let mut claim = None;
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
            "claim" | "name" | "dynasty" | "adm" | "dip" | "mil" | "monarch_name"
            | "birth_date" | "death_date" | "female" | "regent" => {
                script::equal(file, operator, &field)?;
            }
            _ => continue,
        }
        match kind.as_str() {
            "dynasty" => dynasty = Some(text_value(file, &value, "dynasty")?),
            "name" => name = Some(text_value(file, &value, "name")?),
            "claim" => claim = whole(file, &value, "claim").ok(),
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
            office: augustus_core::court::Appointment {
                since: day.and_then(game_day),
                claim,
                ..Default::default()
            },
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{ContentLayer, ContentStack, LayerKind, MountSource};
    use std::fs;

    fn opening_fixture(files: &[(&str, &str)]) -> (ContentStack, tempfile::TempDir) {
        let overlay = tempfile::tempdir().unwrap();
        for (relative, text) in files {
            let file = overlay.path().join(relative);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let base = ContentStack::single_base(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ));
        let mut layers = base.layers().to_vec();
        layers.push(ContentLayer {
            id: "mod:history-contract".into(),
            kind: LayerKind::Mod,
            source: MountSource::Directory(overlay.path().into()),
            replace_paths: vec![],
        });
        (ContentStack::from_layers(layers), overlay)
    }

    #[test]
    fn country_history_links_applied_modifiers_and_preserves_dates_and_visibility() {
        let (stack, _overlay) = opening_fixture(&[
            ("common/countries/Fen.txt", "color = { 20 50 100 }"),
            ("common/countries/Ember.txt", "color = { 140 30 10 }"),
            (
                "common/country_tags/mini.txt",
                "FRA = \"countries/Fen.txt\"\nENG = \"countries/Ember.txt\"\n",
            ),
            (
                "common/static_modifiers/01_history.txt",
                "history_static = { max_absolutism = 5 }\nhistory_temp = { max_absolutism = 6 }\nunreferenced_static = { max_absolutism = 7 }\n",
            ),
            (
                "common/event_modifiers/01_history.txt",
                "no_perfectionism_focus = { yearly_corruption = 0.5 }\n",
            ),
            (
                "common/government_mechanics/01_history.txt",
                r#"
history_mech = {
    available = { always = yes }
    interactions = {
        strip = {
            cooldown_years = 0
            trigger = { }
            effect = {
                hidden_effect = {
                    remove_country_modifier = history_static
                    remove_country_modifier = history_temp
                    remove_country_modifier = no_perfectionism_focus
                }
            }
            ai_chance = { }
        }
    }
}
"#,
            ),
            (
                "history/countries/FRA - Fen.txt",
                r#"
capital = 2
technology_group = belt
add_country_modifier = { name = history_static duration = -1 }
add_country_modifier = { name = unreferenced_static duration = -1 hidden = yes }
if = { limit = { has_dlc = "Domination" } add_country_modifier = { name = no_perfectionism_focus duration = -1 } }
if = { limit = { NOT = { has_dlc = "Missing" } } add_country_modifier = { name = history_temp duration = 5 } }
if = { limit = { has_dlc = "Missing" } add_country_modifier = { name = history_temp duration = -1 } }
if = { limit = { ai = no } add_country_modifier = { name = history_temp duration = -1 } }
if = { limit = { has_dlc = "Domination" ai = no } add_government_power = { mechanic_type = history_mech power_type = p value = 90 } }
1444.11.1 = {
    add_country_modifier = { name = history_static duration = 20 }
    add_country_modifier = { name = history_static duration = 5 }
}
"#,
            ),
            (
                "history/countries/ENG - Ember.txt",
                r#"
capital = 5
technology_group = belt
add_country_modifier = { name = history_static duration = -1 }
1444.11.2 = { remove_country_modifier = history_static }
if = { limit = { has_dlc = "Missing" } add_country_modifier = { name = history_static duration = -1 } }
"#,
            ),
        ]);
        let content = ContentRoot::from_stack(&stack);
        let (definitions, _) = super::super::countries::load(&content).unwrap();
        let mut countries = definitions.states.clone();
        let (mut catalog, mut diagnostics) = crate::compile_script_catalog(&stack);
        assert!(catalog.modifiers.contains_key("history_static"));
        assert!(catalog.modifiers.contains_key("history_temp"));
        assert!(catalog.modifiers.contains_key("no_perfectionism_focus"));
        assert!(!catalog.modifiers.contains_key("unreferenced_static"));
        let dlcs = BTreeSet::from(["Domination".to_owned()]);
        let histories = apply_countries(
            &content,
            Date::parse("1444.11.11").unwrap(),
            &mut countries,
            &dlcs,
        )
        .unwrap();
        link_initial_modifiers(
            &stack,
            &script::Macros::default(),
            &histories.initial_modifiers,
            &mut catalog,
            &mut diagnostics,
        );
        assert!(catalog.modifiers.contains_key("unreferenced_static"));
        let resolved: Vec<_> = histories.initial_modifiers["FRA"]
            .iter()
            .map(|entry| (entry.id.as_str(), entry.expires_on, entry.hidden))
            .collect();
        assert_eq!(
            resolved,
            [
                ("unreferenced_static", None, true),
                ("no_perfectionism_focus", None, false),
                ("history_temp", GameDate::new(1444, 11, 16), false),
                ("history_static", GameDate::new(1444, 11, 21), false),
            ]
        );
        assert!(
            !histories
                .initial_modifiers
                .get("ENG")
                .is_some_and(|entries| !entries.is_empty())
        );
        assert_eq!(
            histories.history_requires_seat,
            BTreeSet::from(["FRA".to_owned()])
        );
        let without = BTreeSet::new();
        let mut countries_without = definitions.states.clone();
        let no_dlc = apply_countries(
            &content,
            Date::parse("1444.11.11").unwrap(),
            &mut countries_without,
            &without,
        )
        .unwrap();
        assert!(!no_dlc.initial_modifiers.get("FRA").is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.id == "no_perfectionism_focus")
        }));
        assert!(no_dlc.history_requires_seat.is_empty());
    }

    #[test]
    #[ignore = "requires local EU4 1.37.5 runtime"]
    fn real_eu4_korean_focus_modifier_and_venetian_seat_power_stay_conditional() {
        let root = std::env::var_os("EU4_GAME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
        assert!(
            root.join("common/government_mechanics").is_dir(),
            "missing EU4 runtime at {}",
            root.display()
        );
        let stack = ContentStack::single_base(&root);
        let content = ContentRoot::from_stack(&stack);
        let (definitions, _) = super::super::countries::load(&content).unwrap();
        let (catalog, _) = crate::compile_script_catalog(&stack);
        let modifier = &catalog.modifiers["no_perfectionism_focus"];
        assert_eq!(
            modifier
                .values
                .get(&augustus_core::ModifierKey::YearlyCorruption),
            Some(&augustus_core::ModifierValue::Flat(
                augustus_core::Money::new(5, 1)
            ))
        );
        assert!(modifier.unsupported_keys.is_empty());
        let with_dlcs = BTreeSet::from([
            "Domination".to_owned(),
            "Winds of Change".to_owned(),
            "Third Rome".to_owned(),
            "Cradle of Civilization".to_owned(),
            "King of Kings".to_owned(),
        ]);
        let mut countries = definitions.states.clone();
        let histories = apply_countries(
            &content,
            Date::parse("1444.11.11").unwrap(),
            &mut countries,
            &with_dlcs,
        )
        .unwrap();
        assert_eq!(
            histories.initial_modifiers.get("KOR"),
            Some(&vec![TimedModifier {
                id: "no_perfectionism_focus".to_owned(),
                expires_on: None,
                hidden: false
            }])
        );
        assert!(histories.history_requires_seat.contains("VEN"));
        assert!(!histories.history_requires_seat.contains("KOR"));
        assert!(
            !histories
                .initial_modifiers
                .get("VEN")
                .is_some_and(|entries| !entries.is_empty())
        );
        let without = BTreeSet::new();
        let mut countries_without = definitions.states;
        let no_dlc = apply_countries(
            &content,
            Date::parse("1444.11.11").unwrap(),
            &mut countries_without,
            &without,
        )
        .unwrap();
        assert!(
            !no_dlc
                .initial_modifiers
                .get("KOR")
                .is_some_and(|entries| !entries.is_empty())
        );
        assert!(!no_dlc.history_requires_seat.contains("VEN"));
    }

    #[test]
    fn opening_seat_declarations_follow_date_and_same_day_order_without_granting() {
        let (stack, _overlay) = opening_fixture(&[(
            "history/provinces/2 - Lark.txt",
            r#"
owner = FRA
controller = FRA
add_core = FRA
base_tax = 8
base_production = 6
base_manpower = 5
trade_goods = reed
seat_in_parliament = no
1444.11.11 = { seat_in_parliament = no }
1400.1.1 = { seat_in_parliament = invalid }
1444.11.11 = { seat_in_parliament = yes }
1444.11.12 = { seat_in_parliament = no }
"#,
        )]);
        let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
        assert_eq!(opening.parliament_history().get(&2), Some(&true));
        assert!(
            opening
                .state()
                .country("FRA")
                .unwrap()
                .parliament()
                .seats
                .is_empty()
        );
        for key in [
            "invalid seat_in_parliament",
            "conflicting seat_in_parliament",
        ] {
            assert!(opening.script_diagnostics().iter().any(
                |d| matches!(d,crate::ScriptDiagnostic::File{message,..} if message.contains(key))
            ));
        }
    }

    #[test]
    fn opening_faith_history_replays_ordered_religion_ruler_and_adjustments() {
        use augustus_core::FaithResourceKind;
        let (stack, _overlay) = opening_fixture(&[
            (
                "common/defines/01_faith_history.lua",
                "NDefines.NCountry.MAX_FERVOR = 100.0\nNDefines.NCountry.PIETY_PERCENTAGE_AT_NEW_RULER = 0.5\nNDefines.NReligion.KARMA_RESTORE_ON_RULER_DEATH = 25\nNDefines.NReligion.STARTING_HARMONY = 50.0\n",
            ),
            (
                "common/religions/01_history.txt",
                "history_group = {\n    sunni = { icon = 1 uses_piety = yes }\n    buddhist = { icon = 2 uses_karma = yes }\n    confucian = { icon = 3 uses_harmony = yes }\n}\n",
            ),
            (
                "history/countries/FRA - Fen.txt",
                r#"
capital = 2
technology_group = belt
religion = sunni
add_piety = 0.25
1400.1.1 = {
    monarch = { name = "Old" adm = 1 dip = 1 mil = 1 }
    add_piety = 0.25
}
1420.1.1 = {
    monarch = { name = "New" adm = 2 dip = 2 mil = 2 }
    add_piety = 0.2
}
1444.1.1 = {
    religion = buddhist
    add_karma = 40
    monarch = { name = "Later" adm = 3 dip = 3 mil = 3 }
}
"#,
            ),
        ]);
        let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
        let world = opening.state();
        let state = world.faith_resources("FRA").unwrap();
        assert_eq!(state.revision(), 0);
        assert_eq!(
            state.balance(),
            Some(augustus_core::FaithBalance::new(
                FaithResourceKind::Karma,
                15_000_000
            ))
        );
        let view = world
            .faith_resource("FRA", FaithResourceKind::Karma)
            .unwrap();
        assert_eq!(view.religion, "buddhist");
        assert_eq!(view.value_micro, 15_000_000);
        assert!(
            !opening
                .script_diagnostics()
                .iter()
                .any(|diagnostic| format!("{diagnostic:?}").contains("faith history")),
            "{:?}",
            opening.script_diagnostics()
        );
    }

    #[test]
    fn opening_faith_history_defers_seat_gate_and_reports_unknown_gate() {
        use augustus_core::FaithResourceKind;
        let (stack, _overlay) = opening_fixture(&[
            (
                "common/defines/01_faith_history.lua",
                "NDefines.NCountry.MAX_FERVOR = 100.0\nNDefines.NReligion.STARTING_HARMONY = 50.0\n",
            ),
            (
                "common/religions/01_history.txt",
                "history_group = {\n    sunni = { icon = 1 uses_piety = yes }\n}\n",
            ),
            (
                "history/countries/ENG - Ember.txt",
                r#"
capital = 5
technology_group = belt
religion = sunni
add_piety = 0.25
if = { limit = { ai = no } add_piety = 0.25 }
if = { limit = { has_country_flag = mystery } add_piety = 0.25 }
"#,
            ),
        ]);
        let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
        let world = opening.state();
        assert!(world.history_requires_seat().contains("ENG"));
        assert_eq!(
            world
                .faith_resource("ENG", FaithResourceKind::Piety)
                .unwrap()
                .value_micro,
            250_000
        );
        let diagnostics: Vec<_> = opening
            .script_diagnostics()
            .iter()
            .filter(|diagnostic| format!("{diagnostic:?}").contains("faith history"))
            .collect();
        assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    }

    #[test]
    fn opening_faith_history_conflicting_duplicate_files_seed_nothing() {
        use augustus_core::FaithResourceKind;
        let (stack, _overlay) = opening_fixture(&[
            (
                "common/defines/01_faith_history.lua",
                "NDefines.NCountry.MAX_FERVOR = 100.0\nNDefines.NReligion.STARTING_HARMONY = 50.0\n",
            ),
            (
                "common/religions/01_history.txt",
                "history_group = {\n    sunni = { icon = 1 uses_piety = yes }\n}\n",
            ),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2\ntechnology_group = belt\nreligion = sunni\nadd_piety = 0.25\n",
            ),
            (
                "history/countries/FRA - Second.txt",
                "capital = 2\ntechnology_group = belt\nreligion = sunni\nadd_piety = 0.5\n",
            ),
        ]);
        let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
        let world = opening.state();
        assert!(world.faith_resources("FRA").unwrap().is_empty());
        assert_eq!(
            world
                .faith_resource("FRA", FaithResourceKind::Piety)
                .unwrap()
                .value_micro,
            0
        );
        assert!(opening.script_diagnostics().iter().any(|diagnostic| {
            let text = format!("{diagnostic:?}");
            text.contains("conflicting faith history")
        }));
    }

    #[test]
    #[ignore = "requires local EU4 1.37.5 runtime"]
    fn real_eu4_opening_faith_history_seeds_declared_history_facts() {
        use augustus_core::FaithResourceKind;
        let root = std::env::var_os("EU4_GAME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
        assert!(
            root.join("common/religions").is_dir(),
            "missing EU4 runtime at {}",
            root.display()
        );
        let opening = crate::world::OpeningWorld::load(&root).unwrap();
        let world = opening.state();
        assert_eq!(
            world
                .faith_resource("ALH", FaithResourceKind::Piety)
                .unwrap()
                .value_micro,
            250_000
        );
        assert_eq!(
            world
                .faith_resource("AKK", FaithResourceKind::Piety)
                .unwrap()
                .value_micro,
            -600_000
        );
        assert_eq!(
            world
                .faith_resource("ARL", FaithResourceKind::Piety)
                .unwrap()
                .value_micro,
            -1_000_000
        );
        assert_eq!(
            world
                .faith_resource("ZAN", FaithResourceKind::Piety)
                .unwrap()
                .value_micro,
            -250_000
        );
        // 佛教国家的历史 add_piety 与业力机制不匹配，保守忽略并留诊断。
        assert!(world.faith_resources("ARK").unwrap().is_empty());
        assert!(opening.script_diagnostics().iter().any(|diagnostic| {
            let text = format!("{diagnostic:?}");
            text.contains("country ARK faith history")
        }));
    }

    #[test]
    #[ignore = "requires local EU4 1.37.5 runtime"]
    fn real_eu4_v13_save_migrates_restores_and_continues_without_history_replay() {
        use augustus_core::{
            FaithResourceKind, SAVE_SCHEMA_VERSION, SaveCodec, SaveCodecError, SaveEnvelope,
            SavedGame, Simulation, lockstep::Host,
        };
        let root = std::env::var_os("EU4_GAME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
        assert!(
            root.join("common/religions").is_dir(),
            "missing EU4 runtime at {}",
            root.display()
        );
        let opening = crate::world::OpeningWorld::load(&root).unwrap();
        let world = opening.state();
        let opening_date = opening.start_date();
        let simulation = Simulation::new(opening_date);
        assert!(
            world
                .faith_resource("AKK", FaithResourceKind::Piety)
                .unwrap()
                .value_micro
                != 0
        );
        let current = SavedGame::capture(world, &simulation, "FRA");
        let bytes = SaveCodec::encode_json(&SaveEnvelope {
            rules_selection: Default::default(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            content_root: "eu4".into(),
            debug_tainted: false,
            opening_date,
            game: current,
        })
        .unwrap();
        let mut v13: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        v13["schema_version"] = serde_json::json!(13);
        mod v18 {
            include!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/support/v18.rs"
            ));
        }
        v18::remove_release_fields(&mut v13);
        // 此版本早于天朝与直属朝贡存档，不能携带新字段。
        let game = v13["game"].as_object_mut().unwrap();
        game.remove("land_conditions");
        game.remove("corruption");
        game.remove("advisors");
        game.remove("celestial");
        if let Some(diplomacy) = game
            .get_mut("diplomacy")
            .and_then(serde_json::Value::as_object_mut)
        {
            for key in [
                "tributary_overlords",
                "tributary_offers",
                "last_tributary_offer",
                "tributary_trust",
            ] {
                diplomacy.remove(key);
            }
        }
        for country in v13["game"]["countries"].as_array_mut().unwrap() {
            if let Some(bill) = country
                .get_mut("finances")
                .and_then(|f| f.get_mut("last_settlement"))
                .and_then(serde_json::Value::as_object_mut)
            {
                bill.remove("advisor_salaries");
            }
            country.as_object_mut().unwrap().remove("faith_resources");
            country.as_object_mut().unwrap().remove("policies");
            country.as_object_mut().unwrap().remove("parliament");
        }

        let migrated = SaveCodec::decode_json(&serde_json::to_vec(&v13).unwrap()).unwrap();
        assert_eq!(migrated.schema_version, SAVE_SCHEMA_VERSION);
        assert!(matches!(
            SaveCodec::encode_json(&migrated),
            Err(SaveCodecError::Encode(_))
        ));
        let restored = migrated.game.restore(world).unwrap();
        // 旧档不重放历史：AKK 等国家保持空状态，按资格读取默认零值。
        for (tag, _) in restored.world.country_entries() {
            assert!(
                restored
                    .world
                    .country(tag)
                    .unwrap()
                    .faith_resources()
                    .is_empty(),
                "{tag}"
            );
        }
        assert_eq!(
            restored
                .world
                .faith_resource("AKK", FaithResourceKind::Piety)
                .unwrap()
                .value_micro,
            0
        );
        // A/B 公开状态与政府履历保持，相比当前版本恢复仅 countries 域不同。
        let current_restored = SaveCodec::decode_json(&bytes)
            .unwrap()
            .game
            .restore(world)
            .unwrap();
        for tag in ["FRA", "ENG", "TUR", "AKK"] {
            assert_eq!(
                restored.world.government(tag),
                current_restored.world.government(tag),
                "{tag}"
            );
            assert_eq!(
                restored.world.government_history(tag),
                current_restored.world.government_history(tag),
                "{tag}"
            );
        }
        assert_eq!(
            restored.world.enabled_religions(),
            current_restored.world.enabled_religions()
        );
        let mut host_world = restored.world.clone();
        let host = Host::local(&mut host_world, 1, Some("FRA")).unwrap();
        let fp_v13 = host
            .fingerprint(&restored.world, &restored.simulation)
            .unwrap();
        let fp_current = host
            .fingerprint(&current_restored.world, &current_restored.simulation)
            .unwrap();
        assert_eq!(
            fp_v13.diff_domains(&fp_current),
            ["countries"],
            "migration must only drop legacy-unavailable private faith state"
        );
        assert_eq!(
            augustus_core::lockstep::content_fingerprint(&restored.world).unwrap(),
            augustus_core::lockstep::content_fingerprint(&current_restored.world).unwrap()
        );

        // 重存为当前格式后再次恢复一致；跨月续跑与旧档迁移世界只差私有信仰行。
        let resaved_bytes = SaveCodec::encode_json(&SaveEnvelope {
            rules_selection: Default::default(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            content_root: "eu4".into(),
            debug_tainted: false,
            opening_date,
            game: SavedGame::capture(&restored.world, &restored.simulation, "FRA"),
        })
        .unwrap();
        let resaved = SaveCodec::decode_json(&resaved_bytes)
            .unwrap()
            .game
            .restore(world)
            .unwrap();
        assert_eq!(
            host.fingerprint(&resaved.world, &resaved.simulation)
                .unwrap(),
            fp_v13
        );
        let mut continued_legacy = restored;
        let mut continued_current = current_restored;
        let mut legacy_sim = continued_legacy.simulation;
        let mut current_sim = continued_current.simulation;
        legacy_sim.advance_days(&mut continued_legacy.world, 31, None);
        current_sim.advance_days(&mut continued_current.world, 31, None);
        let legacy_after = host
            .fingerprint(&continued_legacy.world, &legacy_sim)
            .unwrap();
        let current_after = host
            .fingerprint(&continued_current.world, &current_sim)
            .unwrap();
        assert_eq!(
            legacy_after.diff_domains(&current_after),
            ["countries", "military"]
        );
        assert!(
            continued_legacy
                .world
                .faith_resource("AKK", FaithResourceKind::Piety)
                .unwrap()
                .value_micro
                == 0
        );
    }
}
