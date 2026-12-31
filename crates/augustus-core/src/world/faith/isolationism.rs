// SPDX-License-Identifier: GPL-3.0-only

use super::{
    FaithBlock, FaithResourceState, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, World,
};
use serde::{Deserialize, Serialize};

/// 只有权威世界或本国私有行能提供确定等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolationism {
    Ineligible,
    Unknown,
    Known(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum IsolationRecord {
    /// 曾经有资格。改出后不保留旧级，也不再套用首次改入初值。
    Previous,
    Level(u32),
}

impl FaithResourceState {
    pub fn isolation_level(&self) -> Option<u32> {
        match self.isolation {
            Some(IsolationRecord::Level(level)) => Some(level),
            _ => None,
        }
    }
    pub fn new_isolation(revision: u64, level: u32) -> Option<Self> {
        (revision != 0).then(|| Self {
            revision,
            isolation: Some(IsolationRecord::Level(level)),
            ..Self::default()
        })
    }
    pub(crate) fn has_isolation_record(&self) -> bool {
        self.isolation.is_some()
    }
    pub(crate) fn omit_isolation_history(&mut self) {
        if self.isolation == Some(IsolationRecord::Previous) {
            self.isolation = None;
        }
    }
}

impl World {
    pub(in crate::world) fn retire_isolationism(&mut self, tag: &str) {
        let Some(state) = self.country_mut(tag).map(|c| &mut c.faith_resources) else {
            return;
        };
        if state.isolation.take().is_some() {
            state.revision = state.revision.saturating_add(1);
            use crate::DirtyDomains as D;
            self.change_log
                .country(D::FAITH | D::SCRIPT | D::MODIFIERS | D::DIPLOMACY, tag);
            self.invalidate_daimyo_overlord(tag);
        }
    }
    pub(super) fn uses_isolationism(&self, religion: &str) -> bool {
        let catalog = &self.script_catalog;
        catalog.enabled_dlcs.contains("Mandate of Heaven")
            && catalog
                .faith_rules
                .feature(religion)
                .is_some_and(|feature| {
                    feature.special_switches.get("uses_isolationism") == Some(&true)
                        && feature.special_switches.get("doom") != Some(&true)
                        && !feature.invalid_keys.iter().any(|k| {
                            matches!(
                                k.as_str(),
                                "uses_isolationism" | "duplicate:uses_isolationism"
                            )
                        })
                        && !feature.has_switch_conflict()
                        && feature.active_resource().is_none()
                })
    }
    pub fn isolationism(&self, tag: &str) -> Isolationism {
        let Some(country) = self.country(tag) else {
            return Isolationism::Ineligible;
        };
        if !country
            .religion
            .as_deref()
            .is_some_and(|id| self.uses_isolationism(id) && self.enabled_religions.contains(id))
            || !self.is_playable_country(tag)
        {
            return Isolationism::Ineligible;
        }
        country
            .faith_resources
            .isolation_level()
            .filter(|&level| (level as usize) < self.script_catalog.faith_rules.isolationism.len())
            .map_or(Isolationism::Unknown, Isolationism::Known)
    }
    pub(crate) fn adjust_isolationism(
        &mut self,
        tag: &str,
        delta: i32,
    ) -> Result<bool, FaithBlock> {
        let level = match self.isolationism(tag) {
            Isolationism::Known(level) => level,
            Isolationism::Unknown => return Err(FaithBlock::UnknownCondition),
            Isolationism::Ineligible => return Err(FaithBlock::Inactive),
        };
        let next = level
            .saturating_add_signed(delta)
            .min((self.script_catalog.faith_rules.isolationism.len() - 1) as u32);
        if next == level {
            return Ok(false);
        }
        let revision = self.countries[tag]
            .faith_resources
            .revision
            .checked_add(1)
            .ok_or(FaithBlock::Overflow)?;
        Ok(self.write_faith_state(
            tag,
            FaithResourceState::new_isolation(revision, next).ok_or(FaithBlock::InvalidState)?,
        ))
    }

    pub(super) fn collect_isolation_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let Isolationism::Known(level) = self.isolationism(tag) else {
            return;
        };
        let segment = &self.script_catalog.faith_rules.isolationism[level as usize];
        for &(declared, value) in &segment.modifiers {
            if key == declared {
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::GovernmentBasis {
                        id: segment.id.clone(),
                    },
                    value,
                });
            }
        }
    }
}
