// SPDX-License-Identifier: GPL-3.0-only

//! 国家理念。带 `free = yes` 的组按开局日期分配，开局经济只使用传统。

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use jomini::text::ValueReader;

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};
use augustus_core::{
    Country, Idea, IdeaEffect, IdeaGroup as PurchasableGroup, IdeaRules, MonarchPowerKind,
    NationalIdeaRules, PolicySlotSourceRef, PolicySlotValueIssue,
};

use super::history::CountryHistory;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct NationalIdeas {
    pub id: String,
    pub ideas: Vec<NationalIdea>,

    traditions: Vec<IdeaEffect>,
    ambition: Idea,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct NationalIdea {
    pub id: String,
    pub icon: String,
    pub modifiers: Vec<IdeaModifier>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct IdeaModifier {
    pub key: String,
    pub amount: ModifierAmount,
    raw: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ModifierAmount {
    Number(f64),
    Yes,
}

/// 开局时拿来对照理念触发条件的国家。旗帜只含历史在这一天之前立下的。
pub(super) struct IdeaSubject<'a> {
    pub tag: &'a str,
    pub culture: Option<&'a str>,
    pub religion: Option<&'a str>,
    pub religion_group: Option<&'a str>,
    pub culture_group: Option<&'a str>,
    pub dynasty: Option<&'a str>,
    pub government: Option<&'a str>,
    pub reforms: &'a [String],
    pub technology_group: Option<&'a str>,
    pub flags: &'a BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Cond {
    All(Vec<Cond>),
    Any(Vec<Cond>),
    Not(Box<Cond>),
    Tag(String),
    Flag(String),
    Culture(String),
    Religion(String),
    ReligionGroup(String),
    CultureGroup(String),
    Dynasty(String),
    Government(String),
    TechGroup(String),
    Reform(String),
    /// 1444 年还没有的身份，按字面 yes/no 判断。
    StartFalse(bool),
    Unknown,
}

#[derive(Debug, Default)]
pub(super) struct Selector {
    definitions: BTreeMap<String, NationalIdeaRules>,
    conditions: Vec<(Cond, String)>,
    cultures: BTreeMap<String, String>,
    technology: BTreeMap<String, String>,
    presentation: BTreeMap<String, NationalIdeas>,
}
impl augustus_core::NationalIdeaSelector for Selector {
    fn definitions(&self) -> &BTreeMap<String, NationalIdeaRules> {
        &self.definitions
    }
    fn select(&self, world: &augustus_core::World, tag: &str) -> Option<&str> {
        let c = world.country(tag)?;
        let empty = BTreeSet::new();
        let reforms: Vec<_> = c
            .government
            .as_ref()
            .into_iter()
            .flat_map(|g| g.selected_reforms())
            .map(str::to_owned)
            .collect();
        let subject = IdeaSubject {
            tag,
            culture: c.primary_culture.as_deref(),
            culture_group: c
                .primary_culture
                .as_ref()
                .and_then(|k| self.cultures.get(k))
                .map(String::as_str),
            religion: c.religion.as_deref(),
            religion_group: None,
            dynasty: c.monarch.as_ref().and_then(|p| p.dynasty.as_deref()),
            government: c.government.as_ref().map(|g| g.kind.as_str()),
            reforms: &reforms,
            technology_group: self.technology.get(tag).map(String::as_str),
            flags: world
                .script_state()
                .country_flags
                .get(tag)
                .unwrap_or(&empty),
        };
        self.conditions
            .iter()
            .find(|(cond, id)| id != "FRA_ideas_2" && matches_trigger(cond, &subject) == Some(true))
            .map(|(_, id)| id.as_str())
    }
}

struct IdeaGroup {
    ideas: NationalIdeas,
    trigger: Cond,
}

type LoadedIdeas = (
    BTreeMap<String, NationalIdeas>,
    IdeaRules,
    Vec<PolicySlotValueIssue>,
    Selector,
);

/// 从内容栈读取文化组；理念和动态省名共用同一份对照表。
pub(super) fn culture_groups(content: &ContentRoot) -> Result<BTreeMap<String, String>, Error> {
    let mut cultures = BTreeMap::new();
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
        for (key, _, value) in tape.eu4_reader().fields() {
            if let Ok(group) = value.read_object() {
                for (name, _, entry) in group.fields() {
                    let name = name.read_str();
                    if !name.ends_with("_names") && entry.read_object().is_ok() {
                        cultures.insert(name.into_owned(), key.read_str().into_owned());
                    }
                }
            }
        }
    }
    Ok(cultures)
}

pub(super) fn load(
    content: &ContentRoot,
    defines: &crate::Defines,
    countries: &BTreeMap<String, Country>,
    history: &CountryHistory,
    cultures: &BTreeMap<String, String>,
) -> Result<LoadedIdeas, Error> {
    let files = match content.text_files("common/ideas") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok((
                BTreeMap::new(),
                IdeaRules::default(),
                Vec::new(),
                Selector::default(),
            ));
        }
        Err(error) => return Err(error),
    };
    let mut groups = Vec::new();
    let mut rules = IdeaRules::default();
    let mut raw_slot_issues: BTreeMap<String, Vec<RawSlotIssue>> = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let id = key.read_str().into_owned();
            script::equal(&file, operator, &id)?;
            let Ok(object) = value.read_object() else {
                continue;
            };
            let mut issues = Vec::new();
            scan_slot_issues(&file, &object, &mut issues)?;
            raw_slot_issues.remove(&id);
            if !issues.is_empty() {
                raw_slot_issues.insert(id.clone(), issues);
            }
            if !is_free(&file, &object)? {
                let branch = match object
                    .fields()
                    .find(|(key, _, _)| key.read_str() == "category")
                    .and_then(|(_, _, value)| value.read_string().ok())
                    .as_deref()
                {
                    Some("ADM") => MonarchPowerKind::Adm,
                    Some("DIP") => MonarchPowerKind::Dip,
                    Some("MIL") => MonarchPowerKind::Mil,
                    _ => continue,
                };
                // Conditional government/DLC groups are not offered without a real eligibility rule.
                if object
                    .fields()
                    .any(|(key, _, _)| key.read_str() == "trigger")
                {
                    continue;
                }
                let ideas: Vec<_> = idea_entries(content, &file, &object)?
                    .into_iter()
                    .map(NationalIdea::into_rule)
                    .collect();
                if !ideas.is_empty() {
                    let bonus = section(content, &file, &object, "bonus", format!("{id}_bonus"))?;
                    rules.groups.insert(
                        id,
                        PurchasableGroup {
                            branch,
                            ideas,
                            bonus,
                        },
                    );
                }
                continue;
            }
            // 没写 trigger 的 free 组视为通过。default_ideas 因此能当最后的保底。
            let trigger = trigger_of(&file, &object)?;
            groups.push(IdeaGroup {
                ideas: NationalIdeas {
                    id: id.clone(),
                    ideas: idea_entries(content, &file, &object)?,

                    traditions: section(content, &file, &object, "start", format!("{id}_start"))?
                        .effects,
                    ambition: section(content, &file, &object, "bonus", format!("{id}_bonus"))?,
                },
                trigger,
            });
        }
    }
    let mut assigned = BTreeMap::new();
    let empty_flags = BTreeSet::new();
    for country in countries.values() {
        let presentation = history.presentations.get(country.tag());
        let runtime_reforms: Vec<String> = country
            .government
            .as_ref()
            .map(|government| {
                government
                    .selected_reforms()
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let runtime_government = country
            .government
            .as_ref()
            .map(|government| government.kind.as_str());
        let subject = IdeaSubject {
            tag: country.tag(),
            culture: country.primary_culture.as_deref(),
            dynasty: history
                .presentations
                .get(country.tag())
                .and_then(|p| p.dynasty.as_deref()),
            culture_group: country
                .primary_culture
                .as_ref()
                .and_then(|c| cultures.get(c))
                .map(String::as_str),
            religion: country.religion.as_deref(),
            religion_group: None,
            government: runtime_government
                .or_else(|| presentation.and_then(|p| p.government.as_deref())),
            reforms: if runtime_government.is_some() {
                runtime_reforms.as_slice()
            } else {
                presentation.map_or(&[][..], |presentation| {
                    presentation.government_reforms.as_slice()
                })
            },
            technology_group: history
                .groups
                .get(country.tag())
                .and_then(|group| group.technology_group.as_deref()),
            flags: history.flags.get(country.tag()).unwrap_or(&empty_flags),
        };
        let mut best: Option<usize> = None;
        for (index, group) in groups.iter().enumerate() {
            if matches_trigger(&group.trigger, &subject) == Some(true) {
                best = Some(index);
                break;
            }
        }
        if let Some(index) = best {
            assigned.insert(country.tag().to_owned(), groups[index].ideas.clone());
        }
    }
    if !rules.groups.is_empty() {
        rules.refund_rate = defines.money("NCountry", "ABANDON_IDEAGROUP_REFUND")?;
        rules.cost = defines.u32("NCountry", "PS_BUY_IDEA")?.unwrap_or(400);
    }
    let mut selector = Selector {
        cultures: cultures.clone(),
        ..Default::default()
    };
    for group in groups {
        let pack = group.ideas;
        selector.conditions.push((group.trigger, pack.id.clone()));
        selector.definitions.insert(
            pack.id.clone(),
            NationalIdeaRules {
                id: pack.id.clone(),
                traditions: pack.traditions.clone(),
                ideas: pack
                    .ideas
                    .iter()
                    .cloned()
                    .map(NationalIdea::into_rule)
                    .collect(),
                ambition: pack.ambition.clone(),
            },
        );
        selector.presentation.insert(pack.id.clone(), pack);
    }
    for (tag, group) in &history.groups {
        if let Some(tech) = &group.technology_group {
            selector.technology.insert(tag.clone(), tech.clone());
        }
    }
    rules.national = assigned
        .iter()
        .map(|(tag, pack)| (tag.clone(), selector.definitions[&pack.id].clone()))
        .collect();
    let mut slot_value_issues = Vec::new();
    for (decl_id, issues) in &raw_slot_issues {
        if let Some(group) = rules.groups.get(decl_id) {
            for issue in issues {
                let source = if issue.block == "bonus" {
                    PolicySlotSourceRef::IdeaGroupBonus {
                        group: decl_id.clone(),
                    }
                } else if group.ideas.iter().any(|idea| idea.id == issue.block) {
                    PolicySlotSourceRef::Idea {
                        group: decl_id.clone(),
                        idea: issue.block.clone(),
                    }
                } else {
                    continue;
                };
                slot_value_issues.push(PolicySlotValueIssue {
                    source,
                    key: issue.key,
                    script_key: issue.script_key.clone(),
                    raw: issue.raw.clone(),
                    detail: issue.detail.clone(),
                });
            }
        }
        for (tag, national) in &rules.national {
            if national.id != *decl_id {
                continue;
            }
            for issue in issues {
                let source = match issue.block.as_str() {
                    "start" => PolicySlotSourceRef::NationalTraditions {
                        tag: tag.clone(),
                        pack: decl_id.clone(),
                    },
                    "bonus" => PolicySlotSourceRef::NationalAmbition {
                        tag: tag.clone(),
                        pack: decl_id.clone(),
                    },
                    idea if national.ideas.iter().any(|entry| entry.id == idea) => {
                        PolicySlotSourceRef::NationalIdea {
                            tag: tag.clone(),
                            pack: decl_id.clone(),
                            idea: idea.to_owned(),
                        }
                    }
                    _ => continue,
                };
                slot_value_issues.push(PolicySlotValueIssue {
                    source,
                    key: issue.key,
                    script_key: issue.script_key.clone(),
                    raw: issue.raw.clone(),
                    detail: issue.detail.clone(),
                });
            }
        }
    }
    slot_value_issues.sort();
    slot_value_issues.dedup();
    Ok((
        std::mem::take(&mut selector.presentation),
        rules,
        slot_value_issues,
        selector,
    ))
}

#[derive(Debug, Clone)]
struct RawSlotIssue {
    block: String,
    key: augustus_core::ModifierKey,
    script_key: String,
    raw: String,
    detail: String,
}

fn scan_slot_issues(
    file: &ContentFile,
    object: &jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
    out: &mut Vec<RawSlotIssue>,
) -> Result<(), Error> {
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        if matches!(
            name.as_ref(),
            "category" | "free" | "trigger" | "ai_will_do"
        ) {
            continue;
        }
        if matches!(name.as_ref(), "start" | "bonus") {
            script::equal(file, operator, &name)?;
            let block = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            scan_block_slot_issues(file, &name, &block, out)?;
            continue;
        }
        let Ok(block) = value.read_object() else {
            continue;
        };
        scan_block_slot_issues(file, &name, &block, out)?;
    }
    Ok(())
}

fn scan_block_slot_issues(
    file: &ContentFile,
    block: &str,
    object: &jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
    out: &mut Vec<RawSlotIssue>,
) -> Result<(), Error> {
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        let Some((modifier_key, _, _)) = augustus_core::policy_slot_key_info(&name) else {
            continue;
        };
        if value.read_object().is_ok() {
            out.push(RawSlotIssue {
                block: block.to_owned(),
                key: modifier_key,
                script_key: name.into_owned(),
                raw: "{object}".to_owned(),
                detail: "invalid_policy_slot_value".to_owned(),
            });
            continue;
        }
        script::equal(file, operator, &name)?;
        let scalar = value
            .read_scalar()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        let raw = scalar.to_string();
        if script::parse_modifier_value(&name, &raw).is_none() {
            let detail = if raw.parse::<augustus_core::Money>().is_ok() {
                "non_integer_policy_slot"
            } else {
                "invalid_policy_slot_value"
            };
            out.push(RawSlotIssue {
                block: block.to_owned(),
                key: modifier_key,
                script_key: name.into_owned(),
                raw,
                detail: detail.to_owned(),
            });
        }
    }
    Ok(())
}

fn section(
    content: &ContentRoot,
    file: &ContentFile,
    group: &jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
    key: &str,
    id: String,
) -> Result<Idea, Error> {
    if let Some((_, _, value)) = group.fields().find(|(name, _, _)| name.read_str() == key) {
        let object = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        return Ok(NationalIdea {
            id,
            icon: icon_for(content, file, &object)?,
            modifiers: idea_modifiers(file, &object)?,
        }
        .into_rule());
    }
    Ok(Idea {
        id,
        ..Idea::default()
    })
}

impl NationalIdea {
    fn into_rule(self) -> Idea {
        Idea {
            id: self.id,
            icon: self.icon,
            effects: self
                .modifiers
                .iter()
                .filter_map(IdeaModifier::supported)
                .collect(),
        }
    }
}

impl IdeaModifier {
    pub(super) fn supported(&self) -> Option<IdeaEffect> {
        let (key, value) = script::parse_modifier_value(&self.key, &self.raw)?;
        Some(IdeaEffect {
            key,
            script_key: self.key.clone(),
            value,
        })
    }
}

fn is_free(
    file: &ContentFile,
    object: &jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<bool, Error> {
    for (key, operator, value) in object.fields() {
        if key.read_str() != "free" {
            continue;
        }
        script::equal(file, operator, "free")?;
        let text = value
            .read_string()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        return Ok(text == "yes");
    }
    Ok(false)
}

pub(super) fn trigger_of(
    file: &ContentFile,
    group: &jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<Cond, Error> {
    for (key, operator, value) in group.fields() {
        if key.read_str() != "trigger" {
            continue;
        }
        script::equal(file, operator, "trigger")?;
        let trigger = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        return parse_all(file, &trigger);
    }
    Ok(Cond::All(Vec::new()))
}

fn parse_all(
    file: &ContentFile,
    object: &jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<Cond, Error> {
    let mut parts = Vec::new();
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        script::equal(file, operator, &name)?;
        parts.push(parse_one(file, &name, &value)?);
    }
    Ok(Cond::All(parts))
}

fn parse_one(
    file: &ContentFile,
    name: &str,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
) -> Result<Cond, Error> {
    match name {
        "AND" => {
            let nested = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            parse_all(file, &nested)
        }
        "OR" => {
            let nested = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            let mut parts = Vec::new();
            for (key, operator, value) in nested.fields() {
                let name = key.read_str();
                script::equal(file, operator, &name)?;
                parts.push(parse_one(file, &name, &value)?);
            }
            Ok(Cond::Any(parts))
        }
        "NOT" => {
            let nested = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            Ok(Cond::Not(Box::new(parse_all(file, &nested)?)))
        }
        "tag" => Ok(Cond::Tag(text(file, value)?)),
        "has_country_flag" => Ok(Cond::Flag(text(file, value)?)),
        "primary_culture" => Ok(Cond::Culture(text(file, value)?)),
        "culture_group" => Ok(Cond::CultureGroup(text(file, value)?)),
        "dynasty" => Ok(Cond::Dynasty(text(file, value)?)),
        "religion" => Ok(Cond::Religion(text(file, value)?)),
        "religion_group" => Ok(Cond::ReligionGroup(text(file, value)?)),
        "government" => Ok(Cond::Government(text(file, value)?)),
        "technology_group" => Ok(Cond::TechGroup(text(file, value)?)),
        "has_reform" => Ok(Cond::Reform(text(file, value)?)),
        "always" => {
            // yes 直接通过，no 直接不通过。compatibility 用 always = no 挡住保底。
            let pass = text(file, value)? == "yes";
            Ok(Cond::StartFalse(!pass))
        }
        "is_revolutionary" | "is_revolution_target" | "is_colonial_nation" | "is_client_nation" => {
            match text(file, value)?.as_str() {
                "yes" => Ok(Cond::StartFalse(true)),
                "no" => Ok(Cond::StartFalse(false)),
                _ => Ok(Cond::Unknown),
            }
        }
        _ => Ok(Cond::Unknown),
    }
}

pub(super) fn matches_trigger(cond: &Cond, country: &IdeaSubject<'_>) -> Option<bool> {
    Some(match cond {
        Cond::All(parts) | Cond::Any(parts) => {
            let all = matches!(cond, Cond::All(_));
            let mut result = Some(all);
            for part in parts {
                match matches_trigger(part, country) {
                    Some(value) if value != all => return Some(value),
                    None => result = None,
                    _ => {}
                }
            }
            return result;
        }
        Cond::Not(inner) => !matches_trigger(inner, country)?,
        Cond::CultureGroup(group) => country.culture_group == Some(group.as_str()),
        Cond::Dynasty(name) => country.dynasty == Some(name.as_str()),
        Cond::Tag(tag) => country.tag == tag,
        Cond::Flag(flag) => country.flags.contains(flag),
        Cond::Culture(culture) => country.culture == Some(culture.as_str()),
        Cond::Religion(religion) => country.religion == Some(religion.as_str()),
        Cond::ReligionGroup(group) => country.religion_group? == group.as_str(),
        Cond::Government(government) => country.government == Some(government.as_str()),
        Cond::TechGroup(group) => country.technology_group == Some(group.as_str()),
        Cond::Reform(reform) => country.reforms.iter().any(|owned| owned == reform),
        // 开局还没有革命、殖民或附庸国这类身份。
        Cond::StartFalse(expect_yes) => !expect_yes,
        Cond::Unknown => return None,
    })
}

fn idea_entries(
    content: &ContentRoot,
    file: &ContentFile,
    group: &jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<Vec<NationalIdea>, Error> {
    let mut ideas = Vec::new();
    for (key, operator, value) in group.fields() {
        let name = key.read_str();
        if matches!(
            name.as_ref(),
            "start" | "bonus" | "trigger" | "ai_will_do" | "free" | "category"
        ) {
            continue;
        }
        script::equal(file, operator, &name)?;
        let Ok(idea) = value.read_object() else {
            continue;
        };
        ideas.push(NationalIdea {
            id: name.into_owned(),
            icon: icon_for(content, file, &idea)?,
            modifiers: idea_modifiers(file, &idea)?,
        });
    }
    Ok(ideas)
}

fn icon_for(
    content: &ContentRoot,
    file: &ContentFile,
    idea: &jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<String, Error> {
    for (key, operator, value) in idea.fields() {
        if value.read_object().is_ok() {
            continue;
        }
        let modifier = key.read_str();
        script::equal(file, operator, &modifier)?;
        let relative = format!("gfx/interface/ideas_EU4/{modifier}.dds");
        if content.path().join(Path::new(&relative)).is_file() {
            return Ok(relative);
        }
    }
    Ok("gfx/interface/ideas_EU4/unknown.dds".to_owned())
}

fn idea_modifiers(
    file: &ContentFile,
    idea: &jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<Vec<IdeaModifier>, Error> {
    let mut modifiers = Vec::new();
    for (key, operator, value) in idea.fields() {
        if value.read_object().is_ok() {
            continue;
        }
        let name = key.read_str().into_owned();
        script::equal(file, operator, &name)?;
        let scalar = value
            .read_scalar()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        let amount = if let Ok(number) = scalar.to_f64() {
            ModifierAmount::Number(number)
        } else {
            let text = scalar.to_string();
            if text == "yes" {
                ModifierAmount::Yes
            } else {
                continue;
            }
        };
        modifiers.push(IdeaModifier {
            key: name,
            amount,
            raw: scalar.to_string(),
        });
    }
    Ok(modifiers)
}

impl IdeaModifier {
    pub(super) fn benefit(&self) -> i8 {
        let ModifierAmount::Number(value) = self.amount else {
            return 0;
        };
        let key = self.key.as_str();
        if value == 0.0 || key.ends_with("_influence_modifier") {
            return 0;
        }
        let lower_is_better = key.ends_with("_cost")
            || key.ends_with("_cost_modifier")
            || key.ends_with("_damage_received")
            || key.ends_with("_maintenance_modifier")
            || matches!(
                key,
                "prestige_decay"
                    | "army_tradition_decay"
                    | "navy_tradition_decay"
                    | "land_attrition"
                    | "naval_attrition"
                    | "core_creation"
                    | "ae_impact"
                    | "global_unrest"
                    | "global_autonomy"
                    | "yearly_corruption"
                    | "war_exhaustion"
                    | "interest"
                    | "unjustified_demands"
                    | "build_time"
                    | "envoy_travel_time"
                    | "great_project_upgrade_time"
                    | "years_of_nationalism"
                    | "years_to_integrate_personal_union"
                    | "autonomy_change_time"
                    | "min_autonomy_in_territories"
                    | "stability_cost_to_declare_war"
                    | "warscore_cost_vs_other_religion"
                    | "development_cost_in_primary_culture"
                    | "global_ship_recruit_speed"
                    | "global_regiment_recruit_speed"
                    | "liberty_desire"
                    | "liberty_desire_from_subject_development"
                    | "overextension_impact_modifier"
                    | "gold_depletion_chance_modifier"
                    | "monthly_gold_inflation_modifier"
                    | "native_uprising_chance"
                    | "regiment_manpower_usage"
                    | "estate_interaction_cooldown_modifier"
                    | "landing_penalty"
                    | "sunk_ship_morale_hit_recieved"
                    | "sailor_maintenance_modifer"
                    | "rival_border_fort_maintenance"
            );
        if (value > 0.0) != lower_is_better {
            1
        } else {
            -1
        }
    }

    pub(super) fn value_text(&self) -> String {
        match self.amount {
            ModifierAmount::Yes => "Yes".to_owned(),
            ModifierAmount::Number(value) => {
                let percent = self.supported().map_or_else(
                    || is_percent(&self.key, value),
                    |effect| matches!(effect.value, augustus_core::ModifierValue::Permille(_)),
                );
                if percent && self.key != "interest" {
                    format_percent(value)
                } else {
                    format_number(value)
                }
            }
        }
    }
}

fn is_percent(key: &str, value: f64) -> bool {
    // 这些小数是每年点数，不是百分比。其余小于 1 的修正按百分比显示。
    const FLAT: &[&str] = &[
        "army_tradition",
        "navy_tradition",
        "prestige",
        "legitimacy",
        "devotion",
        "republican_tradition",
        "horde_unity",
        "meritocracy",
        "inflation_reduction",
        "war_exhaustion",
        "global_autonomy",
        "papal_influence",
        "yearly_corruption",
        "monthly_piety",
        "monthly_karma",
        "yearly_harmony",
        "monthly_fervor_increase",
        "diplomatic_reputation",
        "interest",
        "global_unrest",
    ];
    if FLAT.contains(&key) {
        return false;
    }
    value.abs() < 1.0
        || key.ends_with("_modifier")
        || key.ends_with("_power")
        || key.ends_with("_cost")
        || key.ends_with("_efficiency")
        || key.ends_with("_speed")
        || key.ends_with("_ability")
}

fn format_percent(value: f64) -> String {
    let percent = value * 100.0;
    if (percent - percent.round()).abs() < 0.05 {
        format!("{:+.0}%", percent.round())
    } else {
        format!("{:+.1}%", percent)
    }
}

fn format_number(value: f64) -> String {
    if (value - value.round()).abs() < 0.001 {
        format!("{:+.0}", value.round())
    } else {
        let text = format!("{value:+.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

fn text(
    file: &ContentFile,
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
) -> Result<String, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{ContentLayer, ContentStack, LayerKind, MountSource};
    use crate::world::OpeningWorld;
    use std::fs;

    #[test]
    fn identity_switch_uses_live_culture_and_definition_for_ui() {
        let overlay = tempfile::tempdir().unwrap();
        let write = |path: &str, content: &str| {
            let file = overlay.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        };
        write(
            "common/country_tags/identity.txt",
            r#"ITA = "countries/Ember.txt""#,
        );
        write(
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt primary_culture = coast",
        );
        write(
            "common/ideas/identity.txt",
            r#"
            original = { free = yes trigger = { tag = ENG } start = { } bonus = { } old_entry = { } }
            special = { free = yes trigger = { tag = ITA primary_culture = coast } start = { } bonus = { } new_entry = { } }
            fallback = { free = yes start = { } bonus = { } fallback_entry = { } }
        "#,
        );
        let base = ContentStack::single_base(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ));
        let mut layers = base.layers().to_vec();
        layers.push(ContentLayer {
            id: "mod:identity".into(),
            kind: LayerKind::Mod,
            source: MountSource::Directory(overlay.path().into()),
            replace_paths: vec![],
        });
        let mut opening = OpeningWorld::load_requested(
            &ContentStack::from_layers(layers),
            Some("1444.11.11"),
            None,
            None,
        )
        .unwrap()
        .0;
        let date = opening.start_date();
        opening
            .state_mut()
            .change_tag_atomic("ENG", "ITA", date)
            .unwrap();
        assert_eq!(opening.national_idea_group("ITA"), Some("original"));
        assert_eq!(opening.national_idea_ids("ITA"), ["old_entry"]);
        opening.state_mut().swap_free_idea_group("ITA");
        assert_eq!(opening.national_idea_group("ITA"), Some("special"));
        assert_eq!(opening.national_idea_ids("ITA"), ["new_entry"]);
    }

    #[test]
    fn bad_slot_source_values_keep_source_diagnostics_for_bound_declarations() {
        let overlay = tempfile::tempdir().unwrap();
        let file = overlay.path().join("common/ideas/00_bad_slots.txt");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(
            &file,
            r#"bad_group = {
    category = ADM
    bonus = { }
    bad_group_idea = {
        possible_adm_policy = 0.5
    }
}
ENG_bad_ideas = {
    start = {
        free_policy = 0.5
    }
    bonus = {
        possible_policy = yes
    }
    bad_note = {
        free_mil_policy = -1.5
    }
    trigger = {
        tag = ENG
    }
    free = yes
}
"#,
        )
        .unwrap();
        let base = ContentStack::single_base(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ));
        let mut layers = base.layers().to_vec();
        layers.push(ContentLayer {
            id: "mod:bad-policy-slots".into(),
            kind: LayerKind::Mod,
            source: MountSource::Directory(overlay.path().into()),
            replace_paths: vec![],
        });
        let opening = OpeningWorld::load_requested(
            &ContentStack::from_layers(layers),
            Some("1444.11.11"),
            None,
            None,
        )
        .unwrap()
        .0;
        let world = opening.state();
        let issues = &world.script_catalog().policy_rules.slot_value_issues;
        assert_eq!(issues.len(), 4, "{issues:?}");
        assert!(issues.iter().any(|issue| {
            issue.source
                == PolicySlotSourceRef::NationalTraditions {
                    tag: "ENG".into(),
                    pack: "ENG_bad_ideas".into(),
                }
                && issue.key == augustus_core::ModifierKey::FreePolicy
                && issue.script_key == "free_policy"
                && issue.raw == "0.5"
                && issue.detail == "non_integer_policy_slot"
        }));
        assert!(issues.iter().any(|issue| {
            issue.source
                == PolicySlotSourceRef::NationalAmbition {
                    tag: "ENG".into(),
                    pack: "ENG_bad_ideas".into(),
                }
                && issue.key == augustus_core::ModifierKey::PossiblePolicy
                && issue.raw == "yes"
        }));
        assert!(issues.iter().any(|issue| {
            issue.source
                == PolicySlotSourceRef::NationalIdea {
                    tag: "ENG".into(),
                    pack: "ENG_bad_ideas".into(),
                    idea: "bad_note".into(),
                }
                && issue.key == augustus_core::ModifierKey::FreeMilPolicy
                && issue.raw == "-1.5"
        }));
        assert!(issues.iter().any(|issue| {
            issue.source
                == PolicySlotSourceRef::Idea {
                    group: "bad_group".into(),
                    idea: "bad_group_idea".into(),
                }
                && issue.key == augustus_core::ModifierKey::PossibleAdmPolicy
                && issue.raw == "0.5"
        }));
        assert!(
            world
                .idea_rules()
                .national
                .get("ENG")
                .is_some_and(|national| national.id == "ENG_bad_ideas")
        );
        assert!(opening.script_diagnostics().iter().any(|diagnostic| {
            matches!(
                diagnostic,
                crate::ScriptDiagnostic::InvalidValue { key, value, .. }
                    if key == "free_policy" && value == "0.5"
            )
        }));
    }
}
