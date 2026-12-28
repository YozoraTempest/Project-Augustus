// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, sync::Arc};

use serde::Serialize;

use crate::{
    Country, CountryMilitary, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey,
    ModifierScope, ModifierSource, ModifierValue, MonarchPowerKind, Money, World,
};

pub const TECHNOLOGY_BRANCHES: [MonarchPowerKind; 3] = [
    MonarchPowerKind::Adm,
    MonarchPowerKind::Dip,
    MonarchPowerKind::Mil,
];

#[derive(Debug, Clone, Serialize)]
pub struct TechnologyLevel {
    pub year: u32,
    pub idea_slots: u32,
    pub colonial_range: u32,
    /// Cumulative values at this level, in native modifier units.
    pub modifiers: BTreeMap<ModifierKey, ModifierValue>,
    /// Maximum cost increases for active, unembraced institutions.
    pub expects_institution: BTreeMap<String, Money>,
}

impl Default for TechnologyRules {
    fn default() -> Self {
        Self {
            start_year: 1444,
            end_year: 1821,
            base_cost: 0,
            ahead_per_year: Money::ZERO,
            time_cost: Money::ZERO,
            levels: Default::default(),
            unit_models: Vec::new(),
            military: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TechnologyRules {
    pub start_year: u32,
    pub end_year: u32,
    pub base_cost: u32,
    pub ahead_per_year: Money,
    pub time_cost: Money,
    pub levels: [Vec<TechnologyLevel>; 3],
    /// Pre-resolved by the content loader using each country's unit history.
    pub unit_models: Vec<crate::UnitModel>,
    pub military: BTreeMap<String, Arc<[Option<CountryMilitary>]>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct TechnologyQuote {
    pub current_level: u32,
    pub next_level: u32,
    pub historical_year: u32,
    pub available: u32,
    pub base_cost: u32,
    pub ahead_years: u32,
    pub ahead_cost: u32,
    pub institution_penalty_permille: i64,
    pub time_cost: u32,
    pub cost: u32,
}

impl TechnologyQuote {
    pub fn shortfall(self) -> u32 {
        self.cost.saturating_sub(self.available)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TechnologyError {
    #[error("unknown country")]
    UnknownCountry,
    #[error("technology is unavailable")]
    Unavailable,
    #[error("maximum technology level reached")]
    MaximumLevel,
    #[error("the requested technology is not the next level")]
    NotNextLevel,
    #[error("technology cost changed from {quoted} to {actual}")]
    PriceChanged { quoted: u32, actual: u32 },
    #[error("technology requires {required} points, but only {available} are available")]
    InsufficientPower { required: u32, available: u32 },
}

impl TechnologyError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::UnknownCountry => "unknown_country",
            Self::Unavailable => "technology_unavailable",
            Self::MaximumLevel => "maximum_technology_level",
            Self::NotNextLevel => "not_next_technology_level",
            Self::PriceChanged { .. } => "technology_price_changed",
            Self::InsufficientPower { .. } => "insufficient_monarch_power",
        }
    }
}

impl Country {
    pub fn technology_level(&self, branch: MonarchPowerKind) -> Option<u32> {
        match branch {
            MonarchPowerKind::Adm => self.adm_tech,
            MonarchPowerKind::Dip => self.dip_tech,
            MonarchPowerKind::Mil => self.mil_tech,
        }
    }
}

fn branch_index(branch: MonarchPowerKind) -> usize {
    match branch {
        MonarchPowerKind::Adm => 0,
        MonarchPowerKind::Dip => 1,
        MonarchPowerKind::Mil => 2,
    }
}

impl World {
    pub fn with_technology_rules(mut self, rules: TechnologyRules) -> Self {
        self.technology_rules = rules.into();
        self.modifier_keys.sources.take();
        self
    }

    pub fn idea_group_slots(&self, tag: &str) -> Option<u32> {
        let level = self.country(tag)?.adm_tech?;
        Some(
            self.technology_rules.levels[0]
                .get(level as usize)?
                .idea_slots,
        )
    }

    fn military_at_technology(&self, tag: &str, level: u32) -> Option<&CountryMilitary> {
        let base = self
            .technology_rules
            .military
            .get(tag)?
            .get(level as usize)?
            .as_ref()?;
        if let Some(active) = self.country_military(tag)
            && active.unit_group != base.unit_group
        {
            return self.group_at_level(&active.unit_group, level);
        }
        Some(base)
    }

    fn group_at_level(&self, group: &str, level: u32) -> Option<&CountryMilitary> {
        self.technology_rules
            .military
            .values()
            .filter_map(|levels| levels.get(level as usize)?.as_ref())
            .find(|m| m.unit_group == group)
    }

    pub(crate) fn active_technology_group(&self, tag: &str) -> Option<&str> {
        self.country_military(tag)
            .map(|m| m.technology_group.as_str())
            .or_else(|| {
                self.institution_rules()
                    .technology_groups
                    .get(tag)
                    .map(String::as_str)
            })
    }

    pub(super) fn script_military_group(
        &mut self,
        tag: &str,
        group: &str,
        units: bool,
    ) -> Option<()> {
        let previous = self.country_military(tag)?;
        let next = if units {
            let mut m = self.group_at_level(group, previous.level)?.clone();
            m.technology_group.clone_from(&previous.technology_group);
            m
        } else {
            if !self
                .institution_rules()
                .technology_groups
                .values()
                .any(|g| g == group)
            {
                return None;
            }
            let mut m = previous.clone();
            m.technology_group = group.into();
            m
        };
        self.country_mut(tag)?.military = Some(next);
        self.change_log.country(
            crate::DirtyDomains::MILITARY
                | crate::DirtyDomains::INSTITUTIONS
                | crate::DirtyDomains::SCRIPT,
            tag,
        );
        Some(())
    }

    pub fn technology_cost_keys(branch: MonarchPowerKind) -> [ModifierKey; 2] {
        [
            ModifierKey::TechnologyCost,
            match branch {
                MonarchPowerKind::Adm => ModifierKey::AdmTechCostModifier,
                MonarchPowerKind::Dip => ModifierKey::DipTechCostModifier,
                MonarchPowerKind::Mil => ModifierKey::MilTechCostModifier,
            },
        ]
    }
    pub fn institution_tech_penalty(
        &self,
        tag: &str,
        branch: MonarchPowerKind,
        next_level: u32,
        date: GameDate,
    ) -> crate::ModifierBreakdown {
        let mut out = ModifierAccumulator::new(ModifierKey::TechnologyCost);
        if let Some(next) =
            self.technology_rules.levels[branch_index(branch)].get(next_level as usize)
        {
            for (id, rate) in &next.expects_institution {
                let Some(origin) = self.institutions.origins.get(id) else {
                    continue;
                };
                if self.institutions.embraced(tag, id) {
                    continue;
                }
                let years = i64::from(date.year()) - i64::from(origin.date.year());
                let cap = i64::try_from((*rate * Money::from(1000)).round()).unwrap_or_default();
                let penalty = cap.min(years * 10);
                if penalty > 0 {
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::InstitutionPenalty { id: id.clone() },
                        value: ModifierValue::Permille(penalty),
                    });
                }
            }
        }
        out.finish()
    }
    pub fn quote_technology(
        &self,
        tag: &str,
        branch: MonarchPowerKind,
        date: GameDate,
    ) -> Result<TechnologyQuote, TechnologyError> {
        let country = self.country(tag).ok_or(TechnologyError::UnknownCountry)?;
        let rules = &self.technology_rules;
        let levels = &rules.levels[branch_index(branch)];
        let current_level = country
            .technology_level(branch)
            .ok_or(TechnologyError::Unavailable)?;
        let current = levels
            .get(current_level as usize)
            .ok_or(TechnologyError::Unavailable)?;
        let next_level = current_level + 1;
        let next = levels
            .get(next_level as usize)
            .ok_or(TechnologyError::MaximumLevel)?;
        if branch == MonarchPowerKind::Mil && self.military_at_technology(tag, next_level).is_none()
        {
            return Err(TechnologyError::Unavailable);
        }
        let ahead_years = next
            .year
            .saturating_sub(u32::try_from(date.year()).unwrap_or(0));
        let base = Money::from(rules.base_cost);
        let ahead = base * rules.ahead_per_year * Money::from(ahead_years);
        // EU4 scales by the historical year of the current level.
        let span = rules.end_year.saturating_sub(rules.start_year).max(1);
        let elapsed = current.year.saturating_sub(rules.start_year).min(span);
        let time = base * rules.time_cost * Money::from(elapsed) / Money::from(span);
        let points = |amount: Money| u32::try_from(amount.trunc()).unwrap_or(u32::MAX);
        let ahead_cost = points(ahead);
        let institution_penalty_permille = self
            .institution_tech_penalty(tag, branch, next_level, date)
            .permille_total;
        let study = self
            .study_technology(tag, branch)
            .map_or(0, |(_, discount)| discount);
        let adjustment = Money::new(
            institution_penalty_permille - study
                + self.country_rate(tag, ModifierKey::AllPowerCost)
                + Self::technology_cost_keys(branch)
                    .into_iter()
                    .map(|key| self.country_rate(tag, key))
                    .sum::<i64>(),
            3,
        );
        let cost = points(
            (base * (Money::ONE + adjustment) + ahead + time)
                .max(base * Money::new(1, 1))
                .max(Money::ONE),
        );
        let available = match branch {
            MonarchPowerKind::Adm => country.monarch_power.adm,
            MonarchPowerKind::Dip => country.monarch_power.dip,
            MonarchPowerKind::Mil => country.monarch_power.mil,
        };
        Ok(TechnologyQuote {
            current_level,
            next_level,
            historical_year: next.year,
            available,
            base_cost: rules.base_cost,
            ahead_years,
            ahead_cost,
            institution_penalty_permille,
            cost,
            time_cost: points(time),
        })
    }

    pub(crate) fn advance_technology(
        &mut self,
        tag: &str,
        branch: MonarchPowerKind,
        level: u32,
        quoted_cost: u32,
        date: GameDate,
    ) -> Result<(), TechnologyError> {
        let quote = self.quote_technology(tag, branch, date)?;
        if level != quote.next_level {
            return Err(TechnologyError::NotNextLevel);
        }
        if quoted_cost != quote.cost {
            return Err(TechnologyError::PriceChanged {
                quoted: quoted_cost,
                actual: quote.cost,
            });
        }
        let country = self.country_mut(tag).expect("quoted country");
        country
            .monarch_power
            .spend(branch, quote.cost)
            .map_err(|_| TechnologyError::InsufficientPower {
                required: quote.cost,
                available: quote.available,
            })?;
        self.apply_technology_level(tag, branch, level);
        self.rescore_great_power(tag, date);
        self.court_hook(crate::script::OnAction::TechTaken, tag, date);
        Ok(())
    }

    pub(super) fn grant_technology(
        &mut self,
        tag: &str,
        branch: MonarchPowerKind,
        count: u32,
        date: GameDate,
    ) {
        // Each successful quote advances a level in the finite content table.
        for _ in 0..count {
            let Ok(quote) = self.quote_technology(tag, branch, date) else {
                break;
            };
            self.apply_technology_level(tag, branch, quote.next_level);
            self.rescore_great_power(tag, date);
        }
    }

    fn apply_technology_level(&mut self, tag: &str, branch: MonarchPowerKind, level: u32) {
        let military = (branch == MonarchPowerKind::Mil)
            .then(|| self.military_at_technology(tag, level).cloned())
            .flatten();
        let military = military.map(|mut next| {
            if let Some(previous) = self.country_military(tag) {
                next.technology_group.clone_from(&previous.technology_group);
                for kind in crate::UnitKind::ALL {
                    let name = previous.unit_name(kind);
                    if let Some(model) = self
                        .technology_rules
                        .unit_models
                        .iter()
                        .find(|model| model.name == name && model.available(&next, kind))
                    {
                        next.select_unit(kind, name, model.combat_at(&next));
                    }
                }
            }
            next
        });
        let country = self.country_mut(tag).expect("quoted country");
        match branch {
            MonarchPowerKind::Adm => country.adm_tech = Some(level),
            MonarchPowerKind::Dip => country.dip_tech = Some(level),
            MonarchPowerKind::Mil => {
                country.mil_tech = Some(level);
                country.military = military;
            }
        }
        // Only actors studying this host need a new price, even during an unpaid grant.
        for key in self.espionage.networks.keys().filter(|key| key.host == tag) {
            if self.covert_unlocked(&key.actor, "may_study_technology") {
                self.change_log
                    .country(crate::DirtyDomains::MONARCH_PWR, &key.actor);
            }
        }
    }

    pub(super) fn collect_technology_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        let Some(country) = self.country(tag) else {
            return;
        };
        for (branch, kind) in TECHNOLOGY_BRANCHES.into_iter().enumerate() {
            if let Some(level) = country.technology_level(kind)
                && let Some(rule) = self.technology_rules.levels[branch].get(level as usize)
                && let Some(&rate) = rule.modifiers.get(&key)
            {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Technology { branch, level },
                    value: rate,
                });
            }
        }
    }
}
