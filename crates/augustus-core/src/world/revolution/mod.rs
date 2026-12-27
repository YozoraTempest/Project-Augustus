// SPDX-License-Identifier: GPL-3.0-only

//! 革命领域的纯状态转移。调用方提供同一结算批次的有效事实。

mod ai;
mod claim;
mod daily;
mod disaster;
mod hooks;
mod land;
mod modifiers;
mod transition;
mod weights;

pub mod center;
pub mod coverage;
pub mod france;
pub mod guard;
pub mod legacy;
pub mod quotes;
pub mod spread;
pub mod target;
pub mod treaty;
pub mod war;
pub mod zeal;

use crate::{
    GameDate, World,
    revolution_types::{CountryInstance, RevolutionRules},
    script::WeightSpec,
};
use augustus_engine::rng::RandomStream;
use center::{CenterChain, CenterTiming};
use france::people::Court;
use std::collections::{BTreeMap, BTreeSet};

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct RevolutionHistory {
    pub center: CenterChain,
    pub spread: spread::Spread,
    pub target: target::RevolutionTarget,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub authorities: BTreeMap<CountryInstance, zeal::Authority>,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub dormant_absolutism: BTreeMap<CountryInstance, u32>,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub courts: BTreeMap<CountryInstance, Court>,
    pub ideas: BTreeSet<CountryInstance>,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub pulses: BTreeMap<(CountryInstance, String), (i16, u8)>,
    pub action_sequences: BTreeMap<String, u64>,
    pub last_day: Option<GameDate>,
    pub recipients: BTreeMap<u64, CountryInstance>,
    pub delayed: BTreeMap<u64, CountryInstance>,
}
impl Default for RevolutionHistory {
    fn default() -> Self {
        Self::new(0)
    }
}
impl RevolutionHistory {
    fn new(seed: u64) -> Self {
        Self {
            center: CenterChain::new(CenterTiming {
                successor_days: 9125,
                target_successor_days: 18250,
                idle_days: 7300,
                after_dismantle_days: 7300,
                without_dismantle_days: 10950,
            }),
            spread: spread::Spread::new(RandomStream::seeded(seed)),
            target: Default::default(),
            authorities: Default::default(),
            dormant_absolutism: Default::default(),
            courts: Default::default(),
            ideas: Default::default(),
            pulses: Default::default(),
            action_sequences: Default::default(),
            last_day: None,
            recipients: Default::default(),
            delayed: Default::default(),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct RevolutionState {
    pub(crate) rules: Option<RevolutionRules>,
    weights: WeightSpec,
    #[serde(skip)]
    weight_facts: BTreeMap<usize, weights::ProvinceCondition>,
    #[serde(skip)]
    pub(crate) history: RevolutionHistory,
    #[serde(skip)]
    in_transition: bool,
    pub(crate) biennial: Vec<Vec<(u64, String)>>,
    pub(crate) four_year: Vec<Vec<(u64, String)>>,
    timings: BTreeMap<String, (u32, u32)>,
    pub(in crate::world) target_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub(in crate::world) zeal_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    peace_zeal: crate::revolution_types::MilliPoints,
    guard_at_full: i32,
}
impl Default for RevolutionState {
    fn default() -> Self {
        use crate::{ModifierKey, ModifierValue, revolution_types::MilliPoints};
        Self {
            rules: None,
            weights: WeightSpec::default(),
            weight_facts: Default::default(),
            history: RevolutionHistory::new(0),
            in_transition: false,
            biennial: vec![],
            four_year: vec![],
            timings: Default::default(),
            target_modifiers: vec![],
            zeal_modifiers: vec![
                (
                    ModifierKey::AdministrativeEfficiency,
                    ModifierValue::Permille(300),
                ),
                (ModifierKey::Discipline, ModifierValue::Permille(50)),
            ],
            peace_zeal: MilliPoints(0),
            guard_at_full: 500,
        }
    }
}
impl World {
    pub fn with_revolution(
        mut self,
        rules: RevolutionRules,
        weights: WeightSpec,
        seed: u64,
    ) -> Self {
        self.revolution = RevolutionState {
            rules: Some(rules),
            weights,
            history: RevolutionHistory::new(seed),
            ..Default::default()
        }
        .into();
        let tags: Vec<_> = self
            .landed_country_tags()
            .filter(|tag| self.uses_revolutionary_zeal(tag))
            .cloned()
            .collect();
        for tag in tags {
            self.refresh_revolution_authority(&tag);
        }
        self
    }
    pub fn with_revolution_pulses(
        mut self,
        biennial: Vec<Vec<(u64, String)>>,
        timings: BTreeMap<String, (u32, u32)>,
    ) -> Self {
        self.revolution.biennial = biennial;
        self.revolution.timings = timings;
        self
    }
    pub fn with_four_year_tables(mut self, tables: Vec<Vec<(u64, String)>>) -> Self {
        self.revolution.four_year = tables;
        self
    }
    pub fn with_revolution_modifiers(
        mut self,
        target: Vec<(crate::ModifierKey, crate::ModifierValue)>,
        zeal: Vec<(crate::ModifierKey, crate::ModifierValue)>,
        annual: crate::revolution_types::MilliPoints,
        guard_at_full: i32,
    ) -> Self {
        self.revolution.target_modifiers = target;
        self.revolution.zeal_modifiers = zeal;
        self.revolution.peace_zeal = annual;
        self.revolution.guard_at_full = guard_at_full;
        self
    }
    pub fn capture_revolution(&self) -> RevolutionHistory {
        self.revolution.history.clone()
    }
    pub(crate) fn validate_revolution_history(
        &self,
        h: &RevolutionHistory,
        date: GameDate,
    ) -> Result<(), crate::SaveError> {
        let valid = |c: &CountryInstance| {
            self.country(&c.tag).is_some() && self.revolution_instance(&c.tag) == *c
        };
        let future = |day: Option<GameDate>| day.is_some_and(|d| d > date);
        if future(h.last_day)
            || future(h.center.first_revolution_date())
            || future(h.target.last_change())
            || future(h.target.weak_since())
            || future(h.target.last_dismantled())
            || h.center.current().is_some_and(|c| {
                c.spawned_on > date
                    || future(c.last_spread)
                    || self.province_owner(c.province).is_none()
            })
            || h.target.holder().is_some_and(|t| !valid(t))
            || h.authorities
                .keys()
                .chain(h.courts.keys())
                .chain(h.dormant_absolutism.keys())
                .any(|id| !valid(id))
            || h.spread.slots().any(|slot| {
                slot.started > date
                    || slot.source == slot.destination
                    || self.province_owner(slot.destination).is_none()
                    || h.center.current().is_none_or(|c| c.province != slot.source)
            })
            || h.spread
                .occupied()
                .any(|(id, _)| self.province(id).is_none())
            || (!self.revolution_enabled()
                && (h.center.current().is_some()
                    || h.spread.occupied().next().is_some()
                    || !h.authorities.is_empty()))
        {
            return Err(crate::SaveError::InvalidDomain("game.revolution".into()));
        }
        Ok(())
    }
    pub fn restore_revolution(&mut self, history: RevolutionHistory) {
        self.revolution.history = history;
        self.modifier_keys.sources.take();
    }
    pub fn revolution_enabled(&self) -> bool {
        self.revolution.rules.is_some()
            && self.script_catalog.enabled_dlcs.contains("Emperor")
            && self.shadow_target.is_none()
    }
    pub(crate) fn revolution_instance(&self, tag: &str) -> CountryInstance {
        self.great_powers.standings.score(tag).map_or_else(
            || CountryInstance {
                tag: tag.into(),
                generation: 1,
            },
            |s| s.country.clone(),
        )
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/revolution/integration.rs"]
mod integration;
#[cfg(test)]
#[path = "../../../tests/unit/world/revolution_examples.rs"]
mod examples;
