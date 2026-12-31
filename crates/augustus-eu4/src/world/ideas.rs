// SPDX-License-Identifier: GPL-3.0-only

//! 国家理念。带 `free = yes` 的组按开局日期分配，开局经济只使用传统。

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::BTreeMap;
use std::path::Path;

use augustus_core::{
    GameDate, World,
    script::{CountryHistoryFacts, Evaluator, ScopeContext, TriBool, TriggerExpr},
};
use script::{Compiler, Field};
use std::path::PathBuf;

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

#[derive(Debug, Default)]
pub(super) struct Selector {
    definitions: BTreeMap<String, NationalIdeaRules>,
    conditions: Vec<(TriggerExpr, String)>,
}

impl Selector {
    fn first(
        &self,
        evaluator: Evaluator<'_>,
        tag: &str,
        eligible: impl Fn(&str) -> bool,
    ) -> Option<&str> {
        let scope = ScopeContext::country(tag);
        self.conditions
            .iter()
            .find(|(condition, id)| {
                eligible(id) && evaluator.eval_tri(&scope, condition) == TriBool::True
            })
            .map(|(_, id)| id.as_str())
    }

    pub(super) fn historical(
        &self,
        world: &World,
        date: GameDate,
        facts: CountryHistoryFacts<'_>,
    ) -> Option<&str> {
        self.first(
            Evaluator::for_country_history(world, date, facts),
            facts.country.tag(),
            |_| true,
        )
    }

    pub(super) fn assign(
        &self,
        world: &World,
        date: GameDate,
        history: &CountryHistory,
        rules: &mut IdeaRules,
    ) {
        for (tag, country) in world.countries() {
            if let Some(id) =
                self.historical(world, date, facts(country, history, world.diplomacy()))
            {
                rules
                    .national
                    .insert(tag.clone(), self.definitions[id].clone());
            }
        }
    }
}

pub(super) fn facts<'a>(
    country: &'a Country,
    history: &'a CountryHistory,
    diplomacy: &'a augustus_core::DiplomacyState,
) -> CountryHistoryFacts<'a> {
    let tag = country.tag();
    let info = history.presentations.get(tag);
    CountryHistoryFacts {
        country,
        diplomacy,
        technology_group: history
            .groups
            .get(tag)
            .and_then(|g| g.technology_group.as_deref()),
        flags: history.flags.get(tag),
        government: info.and_then(|p| p.government.as_deref()),
        reforms: info.map(|p| p.government_reforms.as_slice()),
        declared_revolution_target: history.revolution_targets.contains(tag),
    }
}

impl augustus_core::NationalIdeaSelector for Selector {
    fn definitions(&self) -> &BTreeMap<String, NationalIdeaRules> {
        &self.definitions
    }
    fn select(&self, world: &World, tag: &str, date: GameDate) -> Option<&str> {
        world.country(tag)?;
        // Only an in-game switch must go through the dedicated revolution event.
        self.first(Evaluator::new(world, date, None), tag, |id| {
            id != "FRA_ideas_2"
        })
    }
}

#[derive(Debug)]
struct IdeaGroup {
    ideas: NationalIdeas,
    path: PathBuf,
    triggers: Vec<Field>,
}

/// 同一内容栈的理念声明。选国和正式开局共用触发条件，国家归属随日期重算。
#[derive(Debug, Default)]
pub(super) struct Catalog {
    groups: Vec<IdeaGroup>,
    rules: IdeaRules,
    raw_slot_issues: BTreeMap<String, Vec<RawSlotIssue>>,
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

pub(super) fn catalog(content: &ContentRoot, defines: &crate::Defines) -> Result<Catalog, Error> {
    let files = content.ordered_text_files("common/ideas");
    let mut groups = Vec::new();
    let mut positions = BTreeMap::new();
    let mut rules = IdeaRules::default();
    let mut raw_slot_issues: BTreeMap<String, Vec<RawSlotIssue>> = BTreeMap::new();
    for file in files {
        let file = match file {
            Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                continue;
            }
            other => other?,
        };
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let id = key.read_str().into_owned();
            script::equal(&file, operator, &id)?;
            let Ok(object) = value.read_object() else {
                continue;
            };
            // 同名声明整组替换，保留首次出现的匹配顺序，避免落到保底组之后。
            let index = *positions.entry(id.clone()).or_insert_with(|| {
                groups.push(None);
                groups.len() - 1
            });
            groups[index] = None;
            rules.groups.remove(&id);
            let mut issues = Vec::new();
            scan_slot_issues(&file, &object, &mut issues)?;
            raw_slot_issues.remove(&id);
            if !issues.is_empty() {
                raw_slot_issues.insert(id.clone(), issues);
            }
            let triggers: Vec<_> = Field::read(object.clone(), 0)
                .map_err(|message| Error::invalid(&file.path, message))?
                .into_iter()
                .filter(|f| f.key == "trigger")
                .collect();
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
                // 只支持单一正向政体属性。复合、空、未知或重复门不能退化为无条件。
                let required_government_attribute = match triggers.as_slice() {
                    [] => None,
                    [gate] if gate.op == jomini::text::Operator::Equal && !gate.non_object => {
                        let [condition] = gate.fields.as_slice() else {
                            continue;
                        };
                        if condition.key != "has_government_attribute"
                            || condition.op != jomini::text::Operator::Equal
                        {
                            continue;
                        }
                        let Some(attribute) = condition.value.as_deref().filter(|id| {
                            !matches!(*id, "" | "yes" | "no")
                                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        }) else {
                            continue;
                        };
                        Some(attribute.to_owned())
                    }
                    _ => continue,
                };
                let ideas: Vec<_> = idea_entries(content, &file, &object)?
                    .into_iter()
                    .map(NationalIdea::into_rule)
                    .collect();
                if !ideas.is_empty() {
                    let bonus = section(content, &file, &object, "bonus", format!("{id}_bonus"))?;
                    rules.groups.insert(
                        id,
                        PurchasableGroup {
                            required_government_attribute,
                            branch,
                            ideas,
                            bonus,
                        },
                    );
                }
                continue;
            }
            // 没写 trigger 的 free 组视为通过。default_ideas 因此能当最后的保底。
            groups[index] = Some(IdeaGroup {
                ideas: NationalIdeas {
                    id: id.clone(),
                    ideas: idea_entries(content, &file, &object)?,

                    traditions: section(content, &file, &object, "start", format!("{id}_start"))?
                        .effects,
                    ambition: section(content, &file, &object, "bonus", format!("{id}_bonus"))?,
                },
                triggers,
                path: file.virtual_path.clone(),
            });
        }
    }
    if !rules.groups.is_empty() {
        rules.refund_rate = defines.money("NCountry", "ABANDON_IDEAGROUP_REFUND")?;
        rules.cost = defines.u32("NCountry", "PS_BUY_IDEA")?.unwrap_or(400);
    }
    let mut groups: Vec<_> = groups.into_iter().flatten().collect();
    // Explicit conditions keep declaration order, unconditional packs are fallbacks.
    groups.sort_by_key(|group| group.triggers.is_empty());
    Ok(Catalog {
        groups,
        rules,
        raw_slot_issues,
    })
}

impl Catalog {
    pub(super) fn compile(
        &self,
        macros: &script::Macros,
        diagnostics: &mut Vec<crate::ScriptDiagnostic>,
    ) -> LoadedIdeas {
        let mut presentation = BTreeMap::new();
        let rules = self.rules.clone();
        let mut selector = Selector::default();
        for group in &self.groups {
            let pack = group.ideas.clone();
            let mut compiler = Compiler {
                path: group.path.clone(),
                macros,
                diagnostics,
                calls: vec![],
                depth: 0,
                macro_budget: None,
            };
            let conditions = group
                .triggers
                .iter()
                .map(|f| {
                    if f.op != jomini::text::Operator::Equal {
                        compiler.invalid(f);
                        TriggerExpr::Unsupported
                    } else {
                        compiler.conditions(f, &[], false)
                    }
                })
                .collect();
            selector
                .conditions
                .push((TriggerExpr::And(conditions), pack.id.clone()));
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
            presentation.insert(pack.id.clone(), pack);
        }
        let issues = slot_value_issues(&rules, &selector.definitions, &self.raw_slot_issues);
        (presentation, rules, issues, selector)
    }
}

fn slot_value_issues(
    rules: &IdeaRules,
    national_definitions: &BTreeMap<String, NationalIdeaRules>,
    raw_slot_issues: &BTreeMap<String, Vec<RawSlotIssue>>,
) -> Vec<PolicySlotValueIssue> {
    let mut slot_value_issues = Vec::new();
    for (decl_id, issues) in raw_slot_issues {
        // 开局未选中的国家理念也可能在建国后生效。
        let group = rules.groups.get(decl_id);
        let national = national_definitions.get(decl_id);
        for issue in issues {
            let source = match (group, national, issue.block.as_str()) {
                (Some(_), _, "bonus") => PolicySlotSourceRef::IdeaGroupBonus {
                    group: decl_id.clone(),
                },
                (Some(group), _, idea) if group.ideas.iter().any(|entry| entry.id == idea) => {
                    PolicySlotSourceRef::Idea {
                        group: decl_id.clone(),
                        idea: idea.into(),
                    }
                }
                (_, Some(_), "start") => PolicySlotSourceRef::NationalTraditions {
                    pack: decl_id.clone(),
                },
                (_, Some(_), "bonus") => PolicySlotSourceRef::NationalAmbition {
                    pack: decl_id.clone(),
                },
                (_, Some(national), idea)
                    if national.ideas.iter().any(|entry| entry.id == idea) =>
                {
                    PolicySlotSourceRef::NationalIdea {
                        pack: decl_id.clone(),
                        idea: idea.into(),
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
    slot_value_issues.sort();
    slot_value_issues.dedup();
    slot_value_issues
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
        let (key, value) = if self.key == "monthly_persian_influence" {
            (
                augustus_core::ModifierKey::MonthlyPersianInfluence,
                augustus_core::ModifierValue::Flat(self.raw.parse().ok()?),
            )
        } else {
            script::parse_modifier_value(&self.key, &self.raw)?
        };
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
#[cfg(test)]
#[path = "../../tests/unit/world/ideas.rs"]
mod tests;
