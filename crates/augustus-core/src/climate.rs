// SPDX-License-Identifier: GPL-3.0-only

//! Seasonal rules are immutable scenario data. Every query uses the date of
//! the action or settlement, including previews of next month's supply.

use crate::{
    GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource,
    ModifierValue,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct SeasonWindow {
    pub start: [u8; 2],
    pub end: [u8; 2],
}

impl SeasonWindow {
    fn includes(self, date: GameDate) -> bool {
        let today = [date.month(), date.day()];
        if self.start <= self.end {
            (self.start..=self.end).contains(&today)
        } else {
            today >= self.start || today <= self.end
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ClimateRules {
    pub effects: BTreeMap<String, BTreeMap<ModifierKey, ModifierValue>>,
    pub climate: BTreeMap<u32, String>,
    pub winter: BTreeMap<u32, String>,
    pub winter_window: Option<SeasonWindow>,
    pub monsoon: BTreeMap<u32, (String, Vec<SeasonWindow>)>,
}

impl ClimateRules {
    pub(crate) fn values(
        &self,
        id: u32,
        key: ModifierKey,
        on: Option<GameDate>,
    ) -> impl Iterator<Item = (&str, ModifierValue)> {
        let winter = on
            .filter(|&date| self.winter_window.is_some_and(|w| w.includes(date)))
            .and_then(|_| self.winter.get(&id));
        let monsoon = on.and_then(|date| {
            self.monsoon
                .get(&id)
                .filter(|(_, windows)| windows.iter().any(|w| w.includes(date)))
                .map(|(name, _)| name)
        });
        [self.climate.get(&id), winter, monsoon]
            .into_iter()
            .flatten()
            .filter_map(move |name| Some((name.as_str(), *self.effects.get(name)?.get(&key)?)))
    }

    pub(crate) fn collect(
        &self,
        id: u32,
        key: ModifierKey,
        on: Option<GameDate>,
        out: &mut ModifierAccumulator,
    ) {
        use ModifierKey::*;
        if matches!(
            key,
            SupplyLimitModifier
                | LocalDevelopmentCost
                | HostileAttrition
                | LocalFriendlyMovementSpeed
                | LocalHostileMovementSpeed
        ) {
            for (name, value) in self.values(id, key, on) {
                out.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::Climate { id: name.into() },
                    value,
                });
            }
        }
    }
}
