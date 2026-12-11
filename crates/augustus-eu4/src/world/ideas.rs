// SPDX-License-Identifier: GPL-3.0-only

//! 国家理念。带 `free = yes` 的组按开局日期分配，开局经济只使用传统。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use jomini::Windows1252Encoding;
use jomini::text::ValueReader;

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};
use augustus_core::{
    Country, Idea, IdeaEffect, IdeaGroup as PurchasableGroup, IdeaRules, ModifierKey,
    MonarchPowerKind, NationalIdeaRules,
};

use super::economy::{IncomeRates, income_rates};
use super::history::CountryHistory;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct NationalIdeas {
    pub id: String,
    pub ideas: Vec<NationalIdea>,
    pub tradition_income: IncomeRates,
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
    CultureGroup(String),
    Dynasty(String),
    Government(String),
    TechGroup(String),
    Reform(String),
    /// 1444 年还没有的身份，按字面 yes/no 判断。
    StartFalse(bool),
    Unknown,
}

struct IdeaGroup {
    ideas: NationalIdeas,
    trigger: Cond,
}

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
        for (key, _, value) in tape.windows1252_reader().fields() {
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
    countries: &BTreeMap<String, Country>,
    history: &CountryHistory,
    cultures: &BTreeMap<String, String>,
) -> Result<(BTreeMap<String, NationalIdeas>, IdeaRules), Error> {
    let files = match content.text_files("common/ideas") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok((BTreeMap::new(), IdeaRules::default()));
        }
        Err(error) => return Err(error),
    };
    let mut groups = Vec::new();
    let mut rules = IdeaRules::default();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.windows1252_reader().fields() {
            let id = key.read_str().into_owned();
            script::equal(&file, operator, &id)?;
            let Ok(object) = value.read_object() else {
                continue;
            };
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
            let tradition_income = object
                .fields()
                .find(|(key, _, _)| key.read_str() == "start")
                .map(|(_, _, value)| {
                    let start = value
                        .read_object()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    income_rates(&file, &start)
                })
                .transpose()?
                .unwrap_or_default();
            groups.push(IdeaGroup {
                ideas: NationalIdeas {
                    id: id.clone(),
                    ideas: idea_entries(content, &file, &object)?,
                    tradition_income,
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
            government: history
                .presentations
                .get(country.tag())
                .and_then(|presentation| presentation.government.as_deref()),
            reforms: history
                .presentations
                .get(country.tag())
                .map_or(&[][..], |presentation| {
                    presentation.government_reforms.as_slice()
                }),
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
        let file = content.read("common/defines.lua")?;
        rules.cost = String::from_utf8_lossy(&file.bytes)
            .lines()
            .find_map(|line| {
                let (key, value) = line.split("--").next()?.split_once('=')?;
                (key.trim() == "PS_BUY_IDEA").then_some(value)
            })
            .map(|value| value.trim().trim_end_matches(',').trim().parse())
            .transpose()
            .map_err(|_| Error::invalid(&file.path, "invalid PS_BUY_IDEA"))?
            .unwrap_or(400);
    }
    rules.national = assigned
        .iter()
        .map(|(tag, pack)| {
            (
                tag.clone(),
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
            )
        })
        .collect();
    Ok((assigned, rules))
}

fn section(
    content: &ContentRoot,
    file: &ContentFile,
    group: &jomini::text::ObjectReader<'_, '_, Windows1252Encoding>,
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
        let key = match self.key.as_str() {
            "global_tax_modifier" => ModifierKey::GlobalTaxModifier,
            "production_efficiency" => ModifierKey::ProductionEfficiency,
            "trade_efficiency" => ModifierKey::TradeEfficiency,
            "vassal_income" => ModifierKey::VassalIncome,
            "land_morale" => ModifierKey::LandMoraleModifier,
            "core_creation" => ModifierKey::CoreCreationCost,
            _ => return None,
        };
        let ModifierAmount::Number(value) = self.amount else {
            return None;
        };
        let permille = (value * 1000.0).round() as i64;
        (permille != 0).then(|| IdeaEffect {
            key,
            script_key: self.key.clone(),
            permille,
        })
    }
}

fn is_free(
    file: &ContentFile,
    object: &jomini::text::ObjectReader<'_, '_, Windows1252Encoding>,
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
    group: &jomini::text::ObjectReader<'_, '_, Windows1252Encoding>,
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
    object: &jomini::text::ObjectReader<'_, '_, Windows1252Encoding>,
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
    value: &ValueReader<'_, '_, Windows1252Encoding>,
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
    group: &jomini::text::ObjectReader<'_, '_, Windows1252Encoding>,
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
    idea: &jomini::text::ObjectReader<'_, '_, Windows1252Encoding>,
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
    idea: &jomini::text::ObjectReader<'_, '_, Windows1252Encoding>,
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
        modifiers.push(IdeaModifier { key: name, amount });
    }
    Ok(modifiers)
}

impl IdeaModifier {
    pub(super) fn benefit(&self) -> i8 {
        let ModifierAmount::Number(value) = self.amount else {
            return 0;
        };
        let key = self.key.as_str();
        if value == 0.0 || key == "monthly_piety" || key.ends_with("_influence_modifier") {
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
                if is_percent(&self.key, value) {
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
    value: &ValueReader<'_, '_, Windows1252Encoding>,
) -> Result<String, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use augustus_core::{Country, ModifierKey, MonarchPowerKind};

    use crate::content::{ContentLayer, ContentRoot, ContentStack, LayerKind};
    use crate::world::history::CountryHistory;

    use super::{IdeaModifier, ModifierAmount, load};

    #[test]
    fn effect_color_follows_benefit_not_the_sign() {
        for (key, amount, benefit) in [
            ("defensiveness", 0.05, 1),
            ("build_cost", -0.1, 1),
            ("build_cost", 0.1, -1),
            ("discipline", -0.05, -1),
            ("hostile_attrition", 1.0, 1),
            ("discipline", 0.0, 0),
        ] {
            assert_eq!(
                IdeaModifier {
                    key: key.into(),
                    amount: ModifierAmount::Number(amount)
                }
                .benefit(),
                benefit
            );
        }
    }

    #[test]
    fn tag_trigger_keeps_idea_order_and_skips_traditions() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "augustus-ideas-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("common/ideas")).unwrap();
        fs::create_dir_all(root.join("gfx/interface/ideas_EU4")).unwrap();
        fs::write(root.join("gfx/interface/ideas_EU4/core_creation.dds"), []).unwrap();
        fs::write(
            root.join("gfx/interface/ideas_EU4/manpower_recovery_speed.dds"),
            [],
        )
        .unwrap();
        fs::write(
            root.join("common/ideas/00_country_ideas.txt"),
            r#"
                TUR_ideas = {
                    start = { discipline = 0.05 }
                    bonus = { land_forcelimit_modifier = 0.25 }
                    trigger = { tag = TUR }
                    free = yes
                    millets = { core_creation = -0.25 }
                    ghazi = { manpower_recovery_speed = 0.2 }
                }
                norse_ideas = {
                    trigger = { has_country_flag = accepted_norse_ideas_flag }
                    free = yes
                    raid = { discipline = 0.05 }
                }
                LIT_ideas = {
                    trigger = {
                        tag = LIT
                        NOT = { has_country_flag = lit_new_magdeburg_laws }
                    }
                    free = yes
                    warlord_dukes = { leader_land_shock = 1 }
                }
                LIT2_ideas = {
                    trigger = {
                        tag = LIT
                        has_country_flag = lit_new_magdeburg_laws
                    }
                    free = yes
                    lit_new_magdeburg_laws = { development_cost = -0.1 }
                }
                PLC_LIT_ideas = {
                    trigger = {
                        tag = PLC
                        has_country_flag = is_LPC_flag
                    }
                    free = yes
                    warlord_dukes = { leader_land_shock = 1 }
                }
                FRA_ideas = {
                    trigger = {
                        tag = FRA
                        is_revolutionary = no
                        is_revolution_target = no
                    }
                    free = yes
                    royal_army = { discipline = 0.05 }
                }
            "#,
        )
        .unwrap();
        fs::write(
            root.join("common/ideas/zz_group_ideas.txt"),
            r#"
                later_lit_ideas = {
                    trigger = { tag = LIT }
                    free = yes
                    later = { discipline = 0.05 }
                }
            "#,
        )
        .unwrap();
        fs::write(
            root.join("common/ideas/zzz_default_idea.txt"),
            r#"
                default_ideas = {
                    free = yes
                    increase_discipline = { discipline = 0.05 }
                }
            "#,
        )
        .unwrap();
        fs::write(
            root.join("common/ideas/zzzz_compatibility.txt"),
            r#"
                compatibility_127 = {
                    free = yes
                    trigger = { always = no }
                    old_name = { discipline = 0.05 }
                }
            "#,
        )
        .unwrap();
        let mut countries = BTreeMap::new();
        for tag in ["TUR", "LIT", "PLC", "FRA", "AAA"] {
            countries.insert(tag.to_owned(), Country::new(tag));
        }
        let history = CountryHistory {
            capitals: Default::default(),
            conflicts: BTreeSet::new(),
            groups: BTreeMap::new(),
            flags: BTreeMap::new(),
            presentations: BTreeMap::new(),
        };
        let cultures = BTreeMap::new();
        let layer = root.join("mod");
        fs::create_dir_all(layer.join("common/ideas")).unwrap();
        fs::write(
            root.join("common/defines.lua"),
            "PS_BUY_IDEA = 375, -- mod price
",
        )
        .unwrap();
        let basic = "common/ideas/00_basic_ideas.txt";
        fs::write(
            root.join(basic),
            "trade = { category = DIP previous = { vassal_income = 0.1 } }",
        )
        .unwrap();
        fs::write(
            layer.join(basic),
            r#"
            trade = {
                category = DIP
                bonus = { production_efficiency = 0.1 }
                first = { vassal_income = 0.2 trade_efficiency = 0.15 }
                second = { core_creation = -0.25 discipline = 0.05 }
            }
            unavailable = {
                category = MIL
                trigger = { has_government_attribute = something }
                idea = { land_morale = 0.1 }
            }
        "#,
        )
        .unwrap();
        let mut stack = ContentStack::single_base(root.clone());
        stack.mounts.push(ContentLayer {
            id: "idea-mod".into(),
            kind: LayerKind::Mod,
            root: layer,
            replace_paths: Vec::new(),
        });
        let (ideas, rules) = load(
            &ContentRoot::from_stack(stack),
            &countries,
            &history,
            &cultures,
        )
        .unwrap();
        assert_eq!(rules.cost, 375);
        assert_eq!(
            rules.groups.keys().collect::<Vec<_>>(),
            [&"trade".to_owned()]
        );
        let group = &rules.groups["trade"];
        assert_eq!(group.branch, MonarchPowerKind::Dip);
        assert_eq!(
            group
                .ideas
                .iter()
                .map(|idea| idea.id.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert_eq!(group.ideas[0].effects.len(), 2);
        assert_eq!(group.ideas[0].effects[0].key, ModifierKey::VassalIncome);
        assert_eq!(group.ideas[0].effects[1].key, ModifierKey::TradeEfficiency);
        assert_eq!(group.ideas[0].effects[1].permille, 150);
        assert_eq!(group.ideas[1].effects.len(), 1);
        assert_eq!(group.ideas[1].effects[0].permille, -250);
        assert_eq!(
            group.bonus.effects[0].key,
            ModifierKey::ProductionEfficiency
        );
        let mut flags = BTreeMap::new();
        let mut lit_flag = BTreeSet::new();
        lit_flag.insert("lit_new_magdeburg_laws".to_owned());
        flags.insert("LIT".to_owned(), lit_flag);
        let flagged = CountryHistory {
            capitals: Default::default(),
            conflicts: BTreeSet::new(),
            groups: BTreeMap::new(),
            flags,
            presentations: BTreeMap::new(),
        };
        let (with_flag, _) =
            load(&ContentRoot::new(&root), &countries, &flagged, &cultures).unwrap();
        let _ = fs::remove_dir_all(&root);
        let group = ideas.get("TUR").unwrap();
        assert_eq!(group.id, "TUR_ideas");
        assert_eq!(
            group
                .ideas
                .iter()
                .map(|idea| idea.icon.as_str())
                .collect::<Vec<_>>(),
            vec![
                "gfx/interface/ideas_EU4/core_creation.dds",
                "gfx/interface/ideas_EU4/manpower_recovery_speed.dds",
            ]
        );
        assert_eq!(group.ideas[0].id, "millets");
        assert!(
            ideas
                .get("LIT")
                .is_some_and(|group| group.id == "LIT_ideas")
        );
        assert!(
            with_flag
                .get("LIT")
                .is_some_and(|group| group.id == "LIT2_ideas")
        );
        assert!(
            ideas
                .get("PLC")
                .is_some_and(|group| group.id == "default_ideas")
        );
        assert!(
            ideas
                .get("AAA")
                .is_some_and(|group| group.id == "default_ideas")
        );
        assert!(
            ideas
                .get("FRA")
                .is_some_and(|group| group.id == "FRA_ideas")
        );
        assert!(
            !ideas
                .values()
                .any(|group| group.id == "norse_ideas" || group.id == "compatibility_127")
        );
    }
}
