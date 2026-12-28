// SPDX-License-Identifier: GPL-3.0-only

//! 开局科技等级与建筑的科技解锁门槛。

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{Money, TechnologyLevel, TechnologyRules};

use crate::{Error, content::ContentRoot, script};

use super::economy::{ModifierValues, modifier_values, parse_money};

#[derive(Debug, Clone)]
pub(super) struct TechTables {
    pub(super) history: LevelHistory,
    /// `groups` 的书写顺序。帧号从 1 起，不按字母排序。
    group_order: Vec<String>,
    pub(super) primitive_groups: BTreeSet<String>,
    pub(super) start_cost_permille: BTreeMap<String, i32>,
    building_unlocks: BTreeMap<String, (usize, u32)>,
    levels: [Vec<TechnologyLevel>; 3],
}

/// 选国与完整开局共用的科技组初始等级和三系年份，不保留各级修正。
#[derive(Clone, Debug)]
pub(super) struct LevelHistory {
    start_levels: BTreeMap<String, u32>,
    years: [Vec<u32>; 3],
}

impl LevelHistory {
    pub(super) fn levels_at(
        &self,
        group: &str,
        year: i16,
        start_year: u32,
    ) -> Result<[u32; 3], Error> {
        let level = self.start_levels.get(group).copied().ok_or_else(|| {
            Error::invalid(
                "common/technology.txt",
                format!("{group} has no start_level"),
            )
        })?;
        if self.years.iter().any(|years| level as usize >= years.len()) {
            return Err(Error::invalid(
                "common/technologies",
                format!("start_level {level} is outside the technology tables"),
            ));
        }
        Ok(self.years.each_ref().map(|years| {
            let gained = years
                .iter()
                .filter(|&&reached| reached > start_year && reached <= year as u32)
                .count() as u32;
            level.saturating_add(gained).min(years.len() as u32 - 1)
        }))
    }
}

impl TechTables {
    pub(super) fn levels_at(
        &self,
        group: &str,
        year: i16,
        start_year: u32,
    ) -> Result<[u32; 3], Error> {
        self.history.levels_at(group, year, start_year)
    }

    pub(super) fn group_order(&self) -> &[String] {
        &self.group_order
    }

    pub(super) fn building_unlock(&self, id: &str) -> Option<(usize, u32)> {
        self.building_unlocks.get(id).copied()
    }

    pub(super) fn into_rules(
        self,
        defines: &crate::Defines,
        bounds: super::DateBounds,
    ) -> Result<TechnologyRules, Error> {
        Ok(TechnologyRules {
            start_year: bounds.start.year() as u32,
            end_year: bounds.end.year() as u32,
            base_cost: defines.required_u32("NCountry", "PS_ADVANCE_TECH")?,
            ahead_per_year: defines.required_money("NCountry", "TECH_AHEAD_OF_TIME")?,
            time_cost: defines.required_money("NCountry", "TECH_TIME_COST")?,
            levels: self.levels,
            military: BTreeMap::new(),
            unit_models: Vec::new(),
        })
    }

    pub(super) fn military_level_count(&self) -> usize {
        self.levels[2].len()
    }
}

pub(super) fn load(content: &ContentRoot) -> Result<TechTables, Error> {
    let (start_levels, group_order, primitive_groups, start_cost_permille) = start_levels(content)?;
    let mut building_unlocks = BTreeMap::new();
    let levels = [
        table(content, "adm", 0, &mut building_unlocks)?,
        table(content, "dip", 1, &mut building_unlocks)?,
        table(content, "mil", 2, &mut building_unlocks)?,
    ];
    let years = levels
        .each_ref()
        .map(|branch| branch.iter().map(|level| level.year).collect());
    Ok(TechTables {
        history: LevelHistory {
            start_levels,
            years,
        },
        group_order,
        primitive_groups,
        start_cost_permille,
        building_unlocks,
        levels,
    })
}

type OpeningGroups = (
    BTreeMap<String, u32>,
    Vec<String>,
    BTreeSet<String>,
    BTreeMap<String, i32>,
);

fn start_levels(content: &ContentRoot) -> Result<OpeningGroups, Error> {
    let file = content.read("common/technology.txt")?;
    let tape = script::parse(&file)?;
    let mut groups = None;
    for (key, operator, value) in tape.eu4_reader().fields() {
        if key.read_str() != "groups" {
            continue;
        }
        script::equal(&file, operator, "groups")?;
        if groups.is_some() {
            return Err(Error::invalid(&file.path, "duplicate technology groups"));
        }
        groups = Some(
            value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?,
        );
    }
    let Some(groups) = groups else {
        return Err(Error::invalid(&file.path, "missing technology groups"));
    };
    let mut levels = BTreeMap::new();
    let mut order = Vec::new();
    let mut primitives = BTreeSet::new();
    let mut costs = BTreeMap::new();
    for (key, operator, value) in groups.fields() {
        let name = key.read_str().into_owned();
        script::equal(&file, operator, &name)?;
        let object = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        let (mut start, mut primitive) = (None, false);
        for (key, operator, value) in object.fields() {
            if key.read_str() == "start_cost_modifier" {
                script::equal(&file, operator, "start_cost_modifier")?;
                let text = value
                    .read_str()
                    .map_err(|err| Error::invalid(&file.path, err.to_string()))?;
                let cost = parse_money(&text, &file.path, "start_cost_modifier")?
                    .checked_mul(Money::from(1000))
                    .and_then(|n| i32::try_from(n.round()).ok())
                    .ok_or_else(|| {
                        Error::invalid(&file.path, "start_cost_modifier out of range")
                    })?;
                costs.insert(name.clone(), cost);
                continue;
            }
            if key.read_str() == "is_primitive" {
                script::equal(&file, operator, "is_primitive")?;
                primitive = match value.read_str().ok().as_deref() {
                    Some("yes") => true,
                    Some("no") => false,
                    _ => return Err(Error::invalid(&file.path, "is_primitive must be yes or no")),
                };
                continue;
            }
            if key.read_str() != "start_level" {
                continue;
            }
            script::equal(&file, operator, "start_level")?;
            if start.is_some() {
                return Err(Error::invalid(
                    &file.path,
                    format!("duplicate start_level for {name}"),
                ));
            }
            start = Some(whole(&file, &value, "start_level")?);
        }
        let start = start
            .ok_or_else(|| Error::invalid(&file.path, format!("missing start_level for {name}")))?;
        levels.insert(name.clone(), start);
        if primitive {
            primitives.insert(name.clone());
        }
        order.push(name);
    }
    Ok((levels, order, primitives, costs))
}

fn table(
    content: &ContentRoot,
    field: &str,
    branch: usize,
    building_unlocks: &mut BTreeMap<String, (usize, u32)>,
) -> Result<Vec<TechnologyLevel>, Error> {
    let file = content.read(format!("common/technologies/{field}.txt"))?;
    let tape = script::parse(&file)?;
    let mut count = 0u32;
    let mut totals = ModifierValues::new();
    let mut levels = Vec::new();
    let mut idea_slots = 0;
    let mut colonial_range = 0;
    let mut trade_range = 0;
    for (key, operator, value) in tape.eu4_reader().fields() {
        if key.read_str() != "technology" {
            continue;
        }
        script::equal(&file, operator, "technology")?;
        let tech = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        for (key, rate) in modifier_values(&file, &tech)? {
            use augustus_core::{ModifierKey, ModifierValue};
            // Technology grants absolute range and morale, unlike percentage modifiers.
            if matches!(
                key,
                ModifierKey::ColonialRange
                    | ModifierKey::TradeRange
                    | ModifierKey::LandMoraleModifier
                    | ModifierKey::NavalMoraleModifier
            ) {
                continue;
            }
            totals
                .entry(key)
                .and_modify(|total| match (total, rate) {
                    (ModifierValue::Flat(a), ModifierValue::Flat(b)) => *a += b,
                    (ModifierValue::Permille(a), ModifierValue::Permille(b)) => *a += b,
                    _ => unreachable!("modifier units are fixed by key"),
                })
                .or_insert(rate);
        }
        let mut historical_year = None;
        let mut expects_institution = BTreeMap::new();
        for (key, _, value) in tech.fields() {
            let key = key.read_str();
            if key == "range" {
                colonial_range += whole(&file, &value, "range")?;
            } else if key == "trade_range" {
                trade_range += whole(&file, &value, "trade_range")?;
                totals.insert(
                    augustus_core::ModifierKey::TradeRangeFromTechnology,
                    augustus_core::ModifierValue::Flat(Money::from(trade_range)),
                );
            } else if key == "year" {
                historical_year = Some(whole(&file, &value, "year")?);
            } else if key == "allowed_idea_groups" {
                idea_slots = whole(&file, &value, "allowed_idea_groups")?;
            } else if key == "expects_institution" {
                let institutions = value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                for (institution, _, value) in institutions.fields() {
                    let name = institution.read_str();
                    let rate = value
                        .read_str()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    expects_institution
                        .insert(name.to_string(), parse_money(&rate, &file.path, &name)?);
                }
            } else if value.read_str().is_ok_and(|value| value == "yes") {
                building_unlocks
                    .entry(key.into_owned())
                    .or_insert((branch, count));
            }
        }
        levels.push(TechnologyLevel {
            year: historical_year
                .ok_or_else(|| Error::invalid(&file.path, "technology has no year"))?,
            idea_slots,
            colonial_range,
            modifiers: totals.clone(),
            expects_institution,
        });
        count = count
            .checked_add(1)
            .ok_or_else(|| Error::invalid(&file.path, "too many technology levels"))?;
    }
    if count == 0 {
        return Err(Error::invalid(&file.path, "technology table is empty"));
    }
    Ok(levels)
}

fn whole(
    file: &crate::content::ContentFile,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
    field: &str,
) -> Result<u32, Error> {
    let scalar = value
        .read_scalar()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    scalar
        .to_u64()
        .ok()
        .and_then(|level| u32::try_from(level).ok())
        .ok_or_else(|| Error::invalid(&file.path, format!("{field} must be a nonnegative integer")))
}
