// SPDX-License-Identifier: GPL-3.0-only

mod advisor_names;
pub(super) mod country_scope;
pub(super) mod decisions;
mod estate;
pub(super) mod leaders;

use std::path::PathBuf;

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    BuildingDefinition, Country, CourtPerson, FaithHistoryOp, FaithResourceKind, GameDate,
    GovernmentHistory, GovernmentHistoryOp, GovernmentRules, MonarchPowerKind, Money, Province,
    World, replay_government_history,
    script::{EffectStmt, ModifierDef, ScopeKind, ScriptCatalog, TimedModifier},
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

#[derive(PartialEq, Eq)]
enum GlobalChange {
    Flag(String, bool),
    ReligionTreaty(bool),
}

type GlobalChanges = Vec<(Option<GameDate>, GlobalChange)>;

pub(super) struct CountryHistory {
    pub electors: BTreeSet<String>,
    pub leaders: BTreeMap<String, Vec<leaders::Record>>,
    pub revolution_targets: BTreeSet<String>,
    pub capitals: CapitalHistory,
    pub conflicts: BTreeSet<String>,
    /// 开局日期及之前最后一次写出的科技组和兵种组。没有历史文件的国家不在这里。
    pub groups: BTreeMap<String, CountryGroups>,
    /// 开局日期及之前仍然立着的国家旗。历史没写过的旗不在这里。
    pub flags: BTreeMap<String, BTreeSet<String>>,
    /// 全局旗及本次连续生效的起始日。
    pub global_flags: BTreeMap<String, GameDate>,
    pub hre_religion_treaty: bool,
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
    /// 截至开局的阶层特权、忠诚度和土地份额变更，按每国的历史顺序保留。
    pub estate_history: BTreeMap<String, Vec<(GameDate, EffectStmt)>>,
    pub scoped_effects: country_scope::Records,
    /// 历史中截至开局已经施行的决议。
    pub decisions: BTreeMap<String, decisions::Record>,
    /// 截至开局增加的陆军传统，单位为传统点数。
    pub army_tradition: BTreeMap<String, Money>,
    pub navy_tradition: BTreeMap<String, Money>,
    /// 截至开局增加的陆军职业度，1 表示 100%。
    pub army_professionalism: BTreeMap<String, Money>,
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
    names: advisor_names::Pools,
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
    culture: Option<String>,
    religion: Option<String>,
    age: Option<u32>,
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
                let province = world.province(h.location?)?;
                let country = world.province_owner(h.location?)?;
                Some(augustus_core::HistoricalAdvisor {
                    kind: h.kind.clone(),
                    name: h.name.clone(),
                    skill: h.skill,
                    location: h.location?,
                    culture: h
                        .culture
                        .as_ref()
                        .or(province.culture.as_ref())
                        .or(country.primary_culture.as_ref())
                        .cloned()
                        .unwrap_or_default(),
                    religion: h
                        .religion
                        .as_ref()
                        .or(province.religion.as_ref())
                        .or(country.religion.as_ref())
                        .cloned()
                        .unwrap_or_default(),
                    age_at_start: h.age,
                    from: h.from?,
                    until: h.until?,
                    discounted: h.discounted,
                })
            })
            .collect();
        let age = |key, default| -> Result<u16, Error> {
            u16::try_from(defines.u32("NCountry", key)?.unwrap_or(default)).map_err(|_| {
                Error::invalid(
                    defines.source_path("NCountry", key),
                    format!("invalid {key}"),
                )
            })
        };
        let min = age("ADVISOR_MIN_DEFAULT_AGE", 30)?;
        let max = age("ADVISOR_MAX_DEFAULT_AGE", 60)?;
        if min > max {
            return Err(Error::invalid(
                defines.source_path("NCountry", "ADVISOR_MIN_DEFAULT_AGE"),
                "invalid advisor age range",
            ));
        }
        Ok(world
            .with_advisors(rules, records)
            .with_advisor_generation(
                min..=max,
                defines
                    .u32("NCountry", "ADVISOR_CUT_OFF_AGE")?
                    .unwrap_or(30),
                age("MINIMUM_ADVISOR_DURATION", 10)?,
                if women {
                    defines
                        .u32("NCountry", "FEMALE_ADVISOR_CHANCE")?
                        .unwrap_or(0)
                } else {
                    0
                },
                self.names.countries.clone(),
                self.names.cultures.clone(),
            )
            .with_advisor_promotion(
                defines.money("NCountry", "PROMOTE_COST_MONTHS_ADVISOR_SALARY")?,
            ))
    }
}

pub(super) fn country_files(content: &ContentRoot) -> Result<Vec<ContentFile>, Error> {
    match content.text_files("history/countries") {
        Ok(files) => files.into_iter().map(|path| content.read(path)).collect(),
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(Vec::new())
        }
        Err(error) => Err(error),
    }
}

pub(super) fn apply_countries(
    files: &[ContentFile],
    at: Date,
    countries: &mut BTreeMap<String, Country>,
    dlcs: &BTreeSet<String>,
    macros: &script::Macros,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> Result<CountryHistory, Error> {
    apply_country_files(files, at, countries, dlcs, Some(macros), diagnostics)
}

/// 从单份 `ContentFile` 回放至 `at` 当天，按 `dlcs` 筛选条件，返回国家和历史记录。
/// 预览跳过开局专用的阶层效果编译；文件名或历史内容无效时返回解析错误。
pub(super) fn preview_country(
    file: &ContentFile,
    at: Date,
    dlcs: &BTreeSet<String>,
) -> Result<(Country, CountryHistory), Error> {
    let tag = history_id(file)?;
    let mut countries = BTreeMap::from([(tag.clone(), Country::new(tag))]);
    let history = apply_country_files([file], at, &mut countries, dlcs, None, &mut Vec::new())?;
    let (_, country) = countries.pop_first().expect("single preview country");
    Ok((country, history))
}

fn apply_country_files<'a>(
    files: impl IntoIterator<Item = &'a ContentFile>,
    at: Date,
    countries: &mut BTreeMap<String, Country>,
    dlcs: &BTreeSet<String>,
    estate_macros: Option<&script::Macros>,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> Result<CountryHistory, Error> {
    let mut electors = BTreeSet::new();
    let mut leaders = BTreeMap::new();
    let mut revolution_targets = BTreeSet::new();
    let mut capitals = CapitalHistory::new();
    let mut loaded = BTreeSet::new();
    let mut conflicts = BTreeSet::new();
    let mut focus_conflicts = BTreeSet::new();
    let mut groups = BTreeMap::new();
    let mut flags = BTreeMap::new();
    let mut global_histories = Vec::<(String, GlobalChanges)>::new();
    let mut presentations = BTreeMap::new();
    let mut government_operations: BTreeMap<String, GovernmentOperationRecord> = BTreeMap::new();
    let mut government_operation_conflicts = BTreeSet::new();
    let mut initial_modifiers_by_country: BTreeMap<String, Vec<TimedModifier>> = BTreeMap::new();
    let mut history_requires_seat = BTreeSet::new();
    let mut faith_history: BTreeMap<String, FaithHistoryRecord> = BTreeMap::new();
    let mut faith_history_conflicts = BTreeSet::new();
    let mut estate_history = BTreeMap::new();
    let mut scoped_effects = country_scope::Records::new();
    let mut decisions = BTreeMap::<String, decisions::Record>::new();
    let mut army_tradition = BTreeMap::new();
    let mut navy_tradition = BTreeMap::new();
    let mut army_professionalism = BTreeMap::new();
    let opening_date = GameDate::new(at.year(), at.month(), at.day())
        .ok_or_else(|| Error::invalid("opening date", "invalid opening date"))?;
    for file in files {
        let tag = history_id(file)?;
        let target = countries.get_mut(&tag).ok_or_else(|| {
            Error::invalid(
                &file.path,
                format!("history references unknown country {tag}"),
            )
        })?;
        let mut country = Country::new(&tag);
        let default_mercantilism = country.mercantilism_milli;
        let mut tradition = Money::ZERO;
        let mut naval_tradition = Money::ZERO;
        let mut professionalism = Money::ZERO;
        let mut elector = false;
        let mut revolution_target = false;
        let mut presentation = CountryPresentation::default();
        let mut government_ops: Vec<GovernmentOperation> = Vec::new();
        let mut initial_modifiers: Vec<TimedModifier> = Vec::new();
        let mut faith = FaithOps::default();
        let mut estate_ops = Vec::new();
        let mut scoped_ops = Vec::new();
        let mut decision_ops = Vec::new();
        let mut global_ops = GlobalChanges::new();
        let mut requires_seat = false;
        let mut technology_group = None;
        let mut unit_type = None;
        let tape = script::parse(file)?;
        let country_flags = country_flags(file, &tape, at)?;
        let mut seats = Vec::new();
        use augustus_core::court::Role;
        let (mut ruler, mut heir, mut consort): (
            Option<HistoricalCourtPerson>,
            Option<HistoricalCourtPerson>,
            Option<HistoricalCourtPerson>,
        ) = (None, None, None);
        let dated = script::dated_blocks(file, &tape)?;
        for (day, block) in std::iter::once((None, tape.eu4_reader()))
            .chain(dated.into_iter().map(|(day, block)| (Some(day), block)))
        {
            if day.is_none_or(|date| date <= at) {
                scoped_ops.extend(
                    country_scope::read(file, &block, false)?
                        .into_iter()
                        .map(|op| (day, op)),
                );
            }
            for (key, operator, value) in block.fields() {
                let name = key.read_str();
                if day.is_some_and(|d| d > at) {
                    if name == "capital"
                        && let Ok(id) = integer(&value, file)
                        && let Ok(id) = u32::try_from(id)
                    {
                        seats.push((day, id));
                    }
                    continue;
                }
                script::equal(file, operator, &name)?;
                if name == "decision" {
                    let id = text_value(file, &value, &name)?;
                    if id.is_empty() {
                        return Err(Error::invalid(
                            &file.path,
                            "decision: expected a decision ID",
                        ));
                    }
                    decision_ops.push((day.map(history_day_to_game_date).transpose()?, id));
                    continue;
                }
                if let Some(total) = match name.as_ref() {
                    "add_army_tradition" => Some(&mut tradition),
                    "add_navy_tradition" => Some(&mut naval_tradition),
                    "add_army_professionalism" => Some(&mut professionalism),
                    _ => None,
                } {
                    *total = total
                        .checked_add(history_decimal(file, &value, &name)?)
                        .ok_or_else(|| {
                            Error::invalid(&file.path, format!("{name} total overflow"))
                        })?;
                    continue;
                }
                if is_history_subset_effect(&name) {
                    apply_history_subset_effect(
                        file,
                        &name,
                        &value,
                        day,
                        opening_date,
                        dlcs,
                        &mut initial_modifiers,
                        &mut requires_seat,
                        &mut faith,
                        &mut government_ops,
                        &mut presentation.government_reforms,
                        &mut global_ops,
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
                    && let Ok(key) = text_value(file, &value, &name)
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
                if matches!(
                    name.as_ref(),
                    "monarch" | "monarch_consort" | "heir" | "queen"
                ) {
                    match name.as_ref() {
                        // monarch_consort 是代行君权的配偶，占据在位者而非普通配偶的位置。
                        "monarch" | "monarch_consort" => {
                            let previous = ruler.as_ref().map(|r: &HistoricalCourtPerson| {
                                (r.person.name.clone(), r.person.birth_date)
                            });
                            if let Some(regent) = apply_court_person(file, &value, day, &mut ruler)?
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
                            apply_court_person(file, &value, day, &mut heir)?;
                        }
                        "queen" => {
                            apply_court_person(file, &value, day, &mut consort)?;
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
                        | "primary_culture"
                        | "add_accepted_culture"
                        | "remove_accepted_culture"
                        | "religion"
                        | "secondary_religion"
                        | "religious_school"
                        | "technology_group"
                        | "unit_type"
                        | "government"
                        | "government_rank"
                        | "national_focus"
                        | "add_prestige"
                        | "elector"
                        | "revolution_target"
                        | "mercantilism"
                        | "remove_historical_friend"
                        | "remove_historical_rival"
                        | "historical_rival"
                        | "historical_friend"
                        | "add_historical_rival"
                        | "add_historical_friend"
                ) {
                    continue;
                }
                // fixed_capital 指定免费迁都目标，只有 capital 记录实际首都。
                if name == "capital" {
                    country.capital = Some(
                        u32::try_from(integer(&value, file)?)
                            .ok()
                            .filter(|id| *id > 0)
                            .ok_or_else(|| {
                                Error::invalid(&file.path, "capital must be a positive province ID")
                            })?,
                    );
                    seats.push((day, country.capital.unwrap()));
                } else if name == "national_focus" {
                    let focus = text_value(file, &value, &name)?;
                    country.national_focus = match focus.to_ascii_uppercase().as_str() {
                        "ADM" => Some(MonarchPowerKind::Adm),
                        "DIP" => Some(MonarchPowerKind::Dip),
                        "MIL" => Some(MonarchPowerKind::Mil),
                        "NONE" | "---" | "" => None,
                        _ => {
                            return Err(Error::invalid(
                                &file.path,
                                format!("unknown national_focus {focus}"),
                            ));
                        }
                    };
                } else if name == "add_prestige" {
                    let amount = history_decimal(file, &value, &name)?
                        .clamp(Money::from(-200), Money::from(200))
                        * Money::from(1_000);
                    country.add_prestige_milli(
                        i32::try_from(amount.round()).expect("clamped prestige"),
                    );
                } else if name == "government_rank" {
                    let rank = u8::try_from(integer(&value, file)?)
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
                    let text = optional_text(&value, file)?;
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
                        "religious_school" => country.religious_school = text,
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
                        "remove_historical_friend" | "remove_historical_rival" => {
                            let label = name.trim_start_matches("remove_");
                            presentation.diplomacy.retain(|tie| {
                                tie.label != label || Some(&tie.other) != text.as_ref()
                            });
                        }
                        "elector" => elector = text.as_deref() == Some("yes"),
                        "revolution_target" => {
                            revolution_target = match text.as_deref() {
                                Some("yes") => true,
                                Some("no") => false,
                                _ => {
                                    return Err(Error::invalid(
                                        &file.path,
                                        "revolution_target: expected yes or no",
                                    ));
                                }
                            };
                        }
                        "mercantilism" => {
                            if let Some(text) = text {
                                country.mercantilism_milli =
                                    parse_percent_milli(file, "mercantilism", &text)?;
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
            if let Some(macros) = estate_macros
                && day.is_none_or(|date| date <= at)
            {
                let date = day
                    .map(history_day_to_game_date)
                    .transpose()?
                    .unwrap_or(opening_date);
                estate_ops.extend(
                    estate::read(file, block, macros, dlcs, diagnostics)?
                        .into_iter()
                        .map(|effect| (date, effect)),
                );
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
        let first_history = loaded.insert(tag.clone());
        let appointments = leaders::read(file, &tape, at)?;
        if first_history {
            if !appointments.is_empty() {
                leaders.insert(tag.clone(), appointments);
            }
        } else if let Some(prior) = leaders.get_mut(&tag) {
            prior.retain(|record| {
                appointments.iter().any(|other| {
                    let mut candidate = other.clone();
                    candidate.path.clone_from(&record.path);
                    *record == candidate
                })
            });
        }
        merge_army_history(&mut army_tradition, &tag, tradition, first_history);
        merge_army_history(&mut navy_tradition, &tag, naval_tradition, first_history);
        merge_army_history(
            &mut army_professionalism,
            &tag,
            professionalism,
            first_history,
        );
        if first_history {
            if elector {
                electors.insert(tag.clone());
            }
            if revolution_target {
                revolution_targets.insert(tag.clone());
            }
            target.mercantilism_milli = country.mercantilism_milli;
            target.capital = country.capital;
            target.prestige_milli = country.prestige_milli;
            target.national_focus = country.national_focus;
            target.primary_culture = country.primary_culture;
            target.accepted_cultures = country.accepted_cultures;
            target.religion = country.religion;
            target.secondary_religion = country.secondary_religion;
            target.religious_school = country.religious_school;
            target.opening_court = country.opening_court;
            target.monarch = country.monarch;
            target.heir = country.heir;
            target.consort = country.consort;
            presentations.insert(tag.clone(), presentation);
            groups.insert(tag.clone(), origin);
            flags.insert(tag.clone(), country_flags);
            if !global_ops.is_empty() {
                global_histories.push((tag.clone(), global_ops));
            }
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
            if !estate_ops.is_empty() {
                estate_history.insert(tag.clone(), estate_ops);
            }
            if !scoped_ops.is_empty() {
                scoped_effects.insert(tag.clone(), scoped_ops);
            }
            if !decision_ops.is_empty() {
                decisions.insert(
                    tag.clone(),
                    decisions::Record {
                        path: file.path.clone(),
                        ops: decision_ops,
                    },
                );
            }
            if !initial_modifiers.is_empty() {
                initial_modifiers_by_country.insert(tag.clone(), initial_modifiers);
            }
            if requires_seat {
                history_requires_seat.insert(tag.clone());
            }
        } else {
            let previous = groups.get(&tag).expect("重复历史仍有第一次的科技组");
            global_histories.retain(|(id, ops)| id != &tag || ops == &global_ops);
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
            if !revolution_target {
                revolution_targets.remove(&tag);
            }
            if target.mercantilism_milli != country.mercantilism_milli {
                target.mercantilism_milli = default_mercantilism;
                conflicts.insert(tag.clone());
            }
            if target.prestige_milli != country.prestige_milli {
                target.prestige_milli = 0;
            }
            if target.national_focus != country.national_focus {
                target.national_focus = None;
                focus_conflicts.insert(tag.clone());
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
            if target.religious_school != country.religious_school {
                target.religious_school = None;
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
            if estate_history
                .get(&tag)
                .is_some_and(|ops| ops != &estate_ops)
            {
                estate_history.remove(&tag);
            }
            if scoped_effects
                .get(&tag)
                .is_some_and(|ops| ops != &scoped_ops)
            {
                scoped_effects.remove(&tag);
            }
            if decisions
                .get(&tag)
                .map_or(!decision_ops.is_empty(), |record| {
                    record.ops != decision_ops
                })
            {
                decisions.remove(&tag);
                diagnostics.push(crate::ScriptDiagnostic::File {
                    path: file.path.clone(),
                    message: format!("{tag}: conflicting historical decisions"),
                });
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
    // 仅焦点冲突时，保留各份历史一致的君主。
    conflicts.append(&mut focus_conflicts);
    // 无日期声明先于所有日期块；稳定排序保留同日的文件顺序和块内顺序。
    let mut changes: GlobalChanges = global_histories
        .into_iter()
        .flat_map(|(_, ops)| ops)
        .collect();
    changes.sort_by_key(|(day, _)| *day);
    let mut global_flags = BTreeMap::new();
    let mut hre_religion_treaty = false;
    for (day, change) in changes {
        match change {
            GlobalChange::Flag(flag, true) => {
                global_flags
                    .entry(flag)
                    .or_insert(day.unwrap_or(opening_date));
            }
            GlobalChange::Flag(flag, false) => {
                global_flags.remove(&flag);
            }
            GlobalChange::ReligionTreaty(value) => hre_religion_treaty = value,
        }
    }
    Ok(CountryHistory {
        electors,
        leaders,
        revolution_targets,
        capitals,
        conflicts,
        groups,
        flags,
        global_flags,
        hre_religion_treaty,
        presentations,
        government_operations,
        government_operation_conflicts,
        initial_modifiers: initial_modifiers_by_country,
        history_requires_seat,
        faith_history,
        faith_history_conflicts,
        estate_history,
        scoped_effects,
        decisions,
        army_tradition,
        navy_tradition,
        army_professionalism,
    })
}

fn history_decimal(
    file: &ContentFile,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    key: &str,
) -> Result<Money, Error> {
    text_value(file, value, key)?
        .parse()
        .map_err(|_| Error::invalid(&file.path, format!("{key}: expected a decimal number")))
}

/// 重复的国家历史仅合并一致的数值；文件没写时增量为零。
fn merge_army_history(
    seed: &mut BTreeMap<String, Money>,
    tag: &str,
    delta: Money,
    first_history: bool,
) {
    if first_history {
        if !delta.is_zero() {
            seed.insert(tag.to_owned(), delta);
        }
    } else if seed.get(tag).is_some_and(|previous| *previous != delta) {
        seed.remove(tag);
    }
}

/// 补齐历史引用的修正定义，返回仅供查阅、不应在开局生效的静态修正名。
pub(super) fn link_initial_modifiers(
    stack: &ContentStack,
    macros: &script::Macros,
    initial: &BTreeMap<String, Vec<TimedModifier>>,
    catalog: &mut ScriptCatalog,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> BTreeSet<String> {
    link_history_modifiers(
        stack,
        macros,
        initial.values().flatten(),
        ScopeKind::Country,
        catalog,
        diagnostics,
    )
}

pub(super) fn link_history_modifiers<'a>(
    stack: &ContentStack,
    macros: &script::Macros,
    initial: impl Iterator<Item = &'a TimedModifier>,
    scope: ScopeKind,
    catalog: &mut ScriptCatalog,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> BTreeSet<String> {
    let mut catalog_only = BTreeSet::new();
    let mut missing: BTreeSet<&str> = initial
        .map(|entry| entry.id.as_str())
        .filter(|name| !catalog.modifiers.contains_key(*name))
        .collect();
    for dir in ["common/event_modifiers", "common/static_modifiers"] {
        if missing.is_empty() {
            break;
        }
        let referenced = (scope == ScopeKind::Country && dir == "common/static_modifiers")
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
    let (path, scope) = match scope {
        ScopeKind::Country => ("history/countries", "country"),
        ScopeKind::Province => ("history/provinces", "province"),
    };
    diagnostics.extend(
        missing
            .into_iter()
            .map(|name| crate::ScriptDiagnostic::File {
                path: PathBuf::from(path),
                message: format!("unknown opening {scope} modifier: {name}"),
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

fn is_history_subset_effect(name: &str) -> bool {
    matches!(
        name,
        "if" | "add_country_modifier"
            | "set_global_flag"
            | "clr_global_flag"
            | "set_hre_religion_treaty"
            | "remove_country_modifier"
            | "government_reform"
            | "add_government_reform"
            | "remove_government_reform"
            | "add_government_power"
    ) || faith_adjust_kind(name).is_some()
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
    government_ops: &mut Vec<GovernmentOperation>,
    presentation_reforms: &mut Vec<String>,
    global_ops: &mut GlobalChanges,
) -> Result<(), Error> {
    match name {
        "set_global_flag" | "clr_global_flag" => {
            if let Some(flag) = optional_text(value, file)? {
                global_ops.push((
                    day.map(history_day_to_game_date).transpose()?,
                    GlobalChange::Flag(flag, name == "set_global_flag"),
                ));
            }
            Ok(())
        }
        "set_hre_religion_treaty" => {
            let active = match text_value(file, value, name)?.as_str() {
                "yes" => true,
                "no" => false,
                _ => {
                    return Err(Error::invalid(
                        &file.path,
                        format!("{name}: expected yes or no"),
                    ));
                }
            };
            global_ops.push((
                day.map(history_day_to_game_date).transpose()?,
                GlobalChange::ReligionTreaty(active),
            ));
            Ok(())
        }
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
                    government_ops,
                    presentation_reforms,
                    global_ops,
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
        "government_reform" | "add_government_reform" | "remove_government_reform" => {
            if let Some(reform) = optional_text(value, file)? {
                let op = if name == "remove_government_reform" {
                    presentation_reforms.retain(|id| id != &reform);
                    GovernmentHistoryOp::RemoveReform(reform)
                } else {
                    presentation_reforms.push(reform.clone());
                    GovernmentHistoryOp::AddReform(reform)
                };
                government_ops.push(GovernmentOperation { date: day, op });
            }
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
    government_ops: &mut Vec<GovernmentOperation>,
    presentation_reforms: &mut Vec<String>,
    global_ops: &mut GlobalChanges,
) -> Result<(), Error> {
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        if !is_history_subset_effect(&name) {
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
            government_ops,
            presentation_reforms,
            global_ops,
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

/// 首次加载时，政治时间轴与省史回放共用解析结果。切换日期后只保留原始文件。
pub(super) struct ParsedProvince<'a> {
    pub(super) id: u32,
    file: &'a ContentFile,
    tape: jomini::TextTape<'a>,
}

/// 从 `ContentFile` 的文件名读取省份编号，返回借用原文的回放数据；编号或脚本无效时报错。
pub(super) fn parse_province(file: &ContentFile) -> Result<ParsedProvince<'_>, Error> {
    let id = history_id(file)?
        .parse::<u32>()
        .map_err(|_| Error::invalid(&file.path, "invalid province history filename"))?;
    Ok(ParsedProvince {
        id,
        file,
        tape: script::parse(file)?,
    })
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
    files: &[ContentFile],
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
    let mut initial_modifiers = BTreeMap::new();
    let mut trade_centers = BTreeMap::new();
    let mut trade_company_members = BTreeMap::new();
    let mut trade_company_investments = Vec::new();
    let mut chronicles = BTreeMap::new();
    let mut parliament = BTreeMap::new();
    let mut writes = BTreeMap::new();
    let mut diagnostics = Vec::new();
    let mut apply =
        |id: u32, file: &ContentFile, tape: &jomini::TextTape<'_>| -> Result<(), Error> {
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
            let mut province_claims = BTreeSet::new();
            let ProvinceReplay {
                writes: province_writes,
                discoveries: observations,
                colony,
                modifiers,
                center,
                seat,
                company,
            } = replay_province_history(
                file,
                tape,
                at,
                countries,
                province,
                buildings,
                &mut province_claims,
            )?;
            writes.insert(id, province_writes);
            if !modifiers.is_empty() {
                initial_modifiers.insert(id, modifiers);
            }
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
            if let Some(owner) = company.member {
                trade_company_members.insert(id, owner);
            }
            trade_company_investments.extend(
                company
                    .investments
                    .into_iter()
                    .map(|(date, investor, investment)| (date, (id, investor, investment))),
            );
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
            apply(*id, file, tape)?;
        }
    } else {
        for file in files {
            let parsed = parse_province(file)?;
            apply(parsed.id, file, &parsed.tape)?;
        }
    }
    trade_company_investments.sort_by_key(|(date, _)| *date);
    Ok(ProvinceHistory {
        parliament,
        diagnostics,
        trade_centers,
        trade_company_members,
        trade_company_investments: trade_company_investments
            .into_iter()
            .map(|(_, investment)| investment)
            .collect(),
        claims,
        loaded,
        discoveries,
        colonies,
        initial_modifiers,
        chronicles,
        writes,
    })
}

#[derive(Debug)]
pub(super) struct ProvinceHistory {
    pub parliament: BTreeMap<u32, bool>,
    pub diagnostics: Vec<crate::ScriptDiagnostic>,
    pub trade_centers: BTreeMap<u32, u8>,
    pub trade_company_members: BTreeMap<u32, String>,
    /// 按历史日期排列的（省份、投资国、投资项目）记录；同日保留来源文件顺序。
    pub trade_company_investments: Vec<(u32, String, String)>,
    pub claims: BTreeMap<u32, BTreeSet<String>>,
    pub loaded: BTreeSet<u32>,
    pub discoveries: BTreeMap<String, Vec<u32>>,
    pub colonies: BTreeMap<u32, ColonyHistory>,
    pub initial_modifiers: BTreeMap<u32, Vec<TimedModifier>>,
    pub chronicles: BTreeMap<u32, Vec<province_chronicle::Record>>,
    pub writes: BTreeMap<u32, country_scope::ProvinceWrites>,
}

#[derive(Default)]
struct SeatHistory {
    value: Option<bool>,
    issues: Vec<String>,
}

#[derive(Default)]
struct TradeCompanyHistory {
    member: Option<String>,
    investments: Vec<(Option<Date>, String, String)>,
}

struct ProvinceReplay {
    writes: country_scope::ProvinceWrites,
    discoveries: BTreeSet<String>,
    colony: ColonyHistory,
    modifiers: Vec<TimedModifier>,
    center: u8,
    seat: SeatHistory,
    company: TradeCompanyHistory,
}

fn replay_province_history(
    file: &ContentFile,
    tape: &jomini::TextTape<'_>,
    at: Date,
    countries: &BTreeMap<String, [u8; 3]>,
    province: &mut Province,
    buildings: &BTreeMap<String, BuildingDefinition>,
    claims: &mut BTreeSet<String>,
) -> Result<ProvinceReplay, Error> {
    let mut writes = country_scope::ProvinceWrites {
        initial_autonomy: province.local_autonomy_milli,
        ..Default::default()
    };
    let mut seat = SeatHistory::default();
    let mut center = 0;
    let mut discoveries = BTreeSet::new();
    let mut colony = ColonyHistory::default();
    let mut modifiers = Vec::<TimedModifier>::new();
    let mut company = TradeCompanyHistory::default();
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
                        if province.owner != tag {
                            company = TradeCompanyHistory::default();
                        }
                        writes.owners.push((date, tag.clone()));
                        province.owner = tag;
                        owner_set = true;
                    } else {
                        province.controller = tag;
                        controller_supplied = true;
                    }
                }
                "add_to_trade_company" => {
                    script::equal(file, operator, &name)?;
                    if let Some(owner) = optional_text(&value, file)?
                        && province.owner.as_ref() == Some(&owner)
                    {
                        company.member = Some(owner);
                    }
                }
                "add_trade_company_investment" => {
                    script::equal(file, operator, &name)?;
                    let (investor, investment) = trade_company_investment(file, &value)?;
                    if province.owner.as_ref() == Some(&investor) {
                        company.investments.push((date, investor, investment));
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
                "add_permanent_province_modifier" | "add_province_modifier" => {
                    script::equal(file, operator, &name)?;
                    if let Some(entry) = province_modifier(
                        file,
                        &value,
                        date.unwrap_or(at),
                        name == "add_permanent_province_modifier",
                    )? {
                        modifiers.push(entry);
                    }
                }
                "remove_province_modifier" => {
                    script::equal(file, operator, &name)?;
                    if let Some(key) = optional_text(&value, file)? {
                        modifiers.retain(|entry| entry.id != key);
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
                        writes.claims.insert(tag.clone(), date);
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
                "local_autonomy" | "add_local_autonomy" => {
                    script::equal(file, operator, &name)?;
                    let write = if name == "local_autonomy" {
                        let text = text_value(file, &value, &name)?;
                        country_scope::AutonomyWrite::Set(parse_percent_milli(file, &name, &text)?)
                    } else {
                        country_scope::AutonomyWrite::Add(history_autonomy_delta(file, &value)?)
                    };
                    province.local_autonomy_milli = write.apply(province.local_autonomy_milli);
                    writes.autonomy.push((date, write));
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
    Ok(ProvinceReplay {
        writes,
        discoveries,
        colony,
        modifiers,
        center,
        seat,
        company,
    })
}

fn province_modifier(
    file: &ContentFile,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    day: Date,
    permanent: bool,
) -> Result<Option<TimedModifier>, Error> {
    let mut id = None;
    let mut duration = -1;
    let mut hidden = false;
    if value.read_scalar().is_ok() {
        id = optional_text(value, file)?;
    } else {
        let block = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        for (key, op, value) in block.fields() {
            let field = key.read_str();
            match field.as_ref() {
                "name" => {
                    script::equal(file, op, &field)?;
                    id = optional_text(&value, file)?;
                }
                "duration" => {
                    script::equal(file, op, &field)?;
                    duration = integer(&value, file)?;
                }
                "hidden" => {
                    script::equal(file, op, &field)?;
                    hidden = optional_text(&value, file)?.as_deref() == Some("yes");
                }
                _ => {}
            }
        }
    }
    let Some(id) = id else { return Ok(None) };
    let expires_on = if permanent || duration == -1 {
        None
    } else {
        let days = u32::try_from(duration)
            .map_err(|_| Error::invalid(&file.path, "invalid province modifier duration"))?;
        let end = GameDate::new(day.year(), day.month(), day.day())
            .and_then(|start| start.checked_add_days(days))
            .ok_or_else(|| Error::invalid(&file.path, "province modifier duration overflow"))?;
        Some(end)
    };
    Ok(Some(TimedModifier {
        id,
        expires_on,
        hidden,
    }))
}

fn trade_company_investment(
    file: &ContentFile,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
) -> Result<(String, String), Error> {
    let block = value
        .read_object()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    let (mut investor, mut investment) = (None, None);
    for (key, operator, value) in block.fields() {
        let name = key.read_str();
        let target = match name.as_ref() {
            "investor" => &mut investor,
            "investment" => &mut investment,
            _ => continue,
        };
        script::equal(file, operator, &name)?;
        *target = optional_text(&value, file)?;
    }
    investor.zip(investment).ok_or_else(|| {
        Error::invalid(
            &file.path,
            "add_trade_company_investment requires an investor and investment ID",
        )
    })
}

fn history_autonomy_delta(
    file: &ContentFile,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
) -> Result<i32, Error> {
    let points = history_decimal(file, value, "add_local_autonomy")?;
    let raw = (points.clamp(Money::from(-100), Money::from(100)) * Money::from(1_000)).round();
    Ok(i32::try_from(raw).expect("clamped autonomy delta"))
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
            let (mut culture, mut religion, mut age) = (None, None, None);
            let (mut discounted, mut female) = (false, false);
            let mut name = None;
            let mut skill = None;
            let mut kind = None;
            for (key, operator, value) in object.fields() {
                let field = key.read_str();
                match field.as_ref() {
                    "date" | "death_date" | "location" | "discount" | "female" | "name"
                    | "skill" | "type" | "culture" | "religion" | "age" => {
                        script::equal(&file, operator, &field)?
                    }
                    _ => continue,
                }
                match field.as_ref() {
                    "location" => location = Some(whole(&file, &value, "location")?),
                    "culture" => culture = Some(text_value(&file, &value, "culture")?),
                    "religion" => religion = Some(text_value(&file, &value, "religion")?),
                    "age" => age = Some(whole(&file, &value, "age")?),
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
                culture,
                religion,
                age,
                from,
                until,
                discounted,
                female,
            });
        }
    }
    let names = if types.is_empty() {
        advisor_names::Pools::default()
    } else {
        advisor_names::load(content)?
    };
    Ok(AdvisorBook { types, pool, names })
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
    let mut culture = None;
    let mut religion = None;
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
            | "birth_date" | "death_date" | "female" | "regent" | "culture" | "religion" => {
                script::equal(file, operator, &field)?;
            }
            _ => continue,
        }
        match kind.as_str() {
            "dynasty" => dynasty = Some(text_value(file, &value, "dynasty")?),
            "name" => name = Some(text_value(file, &value, "name")?),
            "claim" => claim = whole(file, &value, "claim").ok(),
            "monarch_name" => monarch_name = Some(text_value(file, &value, "monarch_name")?),
            "culture" => culture = Some(text_value(file, &value, "culture")?),
            "religion" => religion = Some(text_value(file, &value, "religion")?),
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
                culture,
                religion,
            },
            monarch_name,
            death_date,
            since: day,
        });
        return Ok(Some(regent.unwrap_or_default()));
    }
    // 未给姓名的历史段只更新现有人物声明过的字段。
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
        if culture.is_some() {
            person.culture = culture;
        }
        if religion.is_some() {
            person.religion = religion;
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

pub(super) fn history_id(file: &ContentFile) -> Result<String, Error> {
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
#[path = "../../tests/unit/world/history.rs"]
mod tests;
