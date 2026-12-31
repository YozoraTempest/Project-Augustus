// SPDX-License-Identifier: GPL-3.0-only

use super::{
    FaithResourceState, FaithSupportStatus, GameDate, ModifierAccumulator, ModifierEntry,
    ModifierKey, ModifierScope, ModifierSource, World, modifier_value_is_zero,
    money_to_micro_exact, scale_faith_modifier,
};

// 以微点的十二分之一存储，整年累加无逐月舍入漂移。零点使用缺省空行。
const MAX: i64 = 100 * crate::FAITH_MICRO_PER_UNIT * 12;

impl FaithResourceState {
    pub fn new_doom(revision: u64, value: i64) -> Option<Self> {
        (revision != 0 && (1..=MAX).contains(&value)).then(|| Self {
            revision,
            doom_twelfths: Some(value),
            ..Self::default()
        })
    }

    pub fn doom_twelfths(&self) -> Option<i64> {
        self.doom_twelfths
    }
}

impl World {
    /// 只有启用末日与宗教改革、且未使用另一信仰余额的教派可持有末日。
    pub fn doom_micro(&self, tag: &str) -> Option<i64> {
        let catalog = &self.script_catalog;
        if !catalog.enabled_dlcs.contains("El Dorado") {
            return None;
        }
        let country = self.country(tag)?;
        let religion = country.religion.as_deref()?;
        let feature = catalog.faith_rules.feature(religion)?;
        (feature.special_switches.get("doom") == Some(&true)
            && feature.special_switches.get("religious_reforms") == Some(&true)
            && !feature.invalid_keys.iter().any(|key| {
                matches!(
                    key.as_str(),
                    "doom" | "religious_reforms" | "duplicate:doom" | "duplicate:religious_reforms"
                )
            })
            && !feature.has_switch_conflict()
            && feature.active_resource().is_none()
            && self.enabled_religions.contains(religion)
            && self.is_playable_country(tag))
        .then(|| country.faith_resources.doom_twelfths.unwrap_or_default() / 12)
    }

    // 所有变化先换算成同一单位，触顶时清掉越界余量。
    pub(crate) fn adjust_doom(
        &mut self,
        tag: &str,
        delta_twelfths: i128,
    ) -> Result<bool, super::FaithBlock> {
        self.doom_micro(tag).ok_or(super::FaithBlock::Inactive)?;
        let state = self
            .faith_resources(tag)
            .ok_or(super::FaithBlock::UnknownCountry)?;
        let current = state.doom_twelfths.unwrap_or_default();
        let next = (i128::from(current) + delta_twelfths).clamp(0, i128::from(MAX)) as i64;
        if current == next {
            return Ok(false);
        }
        let revision = state
            .revision
            .checked_add(1)
            .ok_or(super::FaithBlock::Overflow)?;
        let state = FaithResourceState {
            revision,
            doom_twelfths: (next != 0).then_some(next),
            ..Default::default()
        };
        Ok(self.write_faith_state(tag, state))
    }

    pub(super) fn settle_doom(&mut self, date: GameDate) {
        let Some(increase) = self.script_catalog.faith_rules.params.yearly_doom_micro else {
            return;
        };
        let mut changes = Vec::new();
        for (tag, _) in self.country_entries() {
            if self.doom_micro(tag).is_none() {
                continue;
            }
            let reduction =
                money_to_micro_exact(self.country_flat(tag, ModifierKey::YearlyDoomReduction));
            let annual = i128::from(increase) * self.owned_land_provinces(tag).count() as i128;
            changes.push((tag.clone(), reduction.map(|r| annual - i128::from(r))));
        }
        for (tag, delta) in changes {
            if let Err(error) = delta
                .ok_or(super::FaithBlock::Overflow)
                .and_then(|d| self.adjust_doom(&tag, d))
            {
                self.push_faith_diagnostic(&tag, date, error.error_code(), error.to_string());
            }
        }
    }

    pub(super) fn collect_doom_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let Some(segment) = self.script_catalog.faith_rules.passive.get("doom") else {
            return;
        };
        if !matches!(
            segment.support.status,
            FaithSupportStatus::Supported | FaithSupportStatus::Partial
        ) {
            return;
        }
        let Some(amount) = self.doom_micro(tag) else {
            return;
        };
        for (declared, value) in &segment.modifiers {
            if *declared == key
                && let Some(value) = scale_faith_modifier(*value, i128::from(amount), 100_000_000)
                && !modifier_value_is_zero(value)
            {
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::GovernmentBasis { id: "doom".into() },
                    value,
                });
            }
        }
    }
}
