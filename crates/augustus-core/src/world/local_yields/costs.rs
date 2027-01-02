// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Key, ModifierAccumulator, ModifierEntry, ModifierScope, ModifierSource, ModifierValue, Money,
    Source, World,
};

impl World {
    fn national_defense(&self, id: u32) -> bool {
        let p = &self.provinces[&id];
        let Some(owner) = p.owner.as_deref() else {
            return false;
        };
        let (Some(local), Some(primary)) = (
            p.culture.as_deref(),
            self.country(owner)
                .and_then(|c| c.primary_culture.as_deref()),
        ) else {
            return false;
        };
        p.cores.contains(owner)
            && (local == primary
                || self
                    .culture_group_of(local)
                    .is_some_and(|g| self.culture_group_of(primary) == Some(g)))
            && self
                .wars_of(owner)
                .any(|war| war.side_of(owner) == Some(crate::WarSide::Defender))
    }

    pub(super) fn collect_local_costs(
        &self,
        id: u32,
        key: Key,
        out: &mut ModifierAccumulator,
        unrest: Option<&dyn Fn(crate::GameDate) -> Option<Money>>,
    ) {
        let rules = &self.economy_rules.local_yields;
        let read = |source| rules.get(&source).and_then(|row| row.get(&key)).copied();
        let mut add = |source, value| {
            out.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: match source {
                    Source::DevelopmentScaled if !rules.contains_key(&source) => {
                        ModifierSource::BaseRule
                    }
                    _ => ModifierSource::LocalYield { source },
                },
                value,
            })
        };
        match key {
            Key::LocalUnrest => {
                if let Some(value) = read(Source::NationalDefense)
                    && self.national_defense(id)
                {
                    add(Source::NationalDefense, value);
                }
            }
            Key::LocalDevelopmentCost => {
                let Some(dev) = self.provinces[&id].development.total().map(|n| n as i64) else {
                    return;
                };
                let bands = dev / 10;
                if bands == 0 {
                    return;
                }
                // 旧独立世界没有该段时保留原阶梯。显式空段撤销整项。
                let rate = match read(Source::DevelopmentScaled) {
                    Some(ModifierValue::Permille(rate)) => rate,
                    None if !rules.contains_key(&Source::DevelopmentScaled) => 30,
                    _ => return,
                };
                let units = bands * (dev % 10 + 1) + 5 * bands * (bands - 1);
                add(
                    Source::DevelopmentScaled,
                    ModifierValue::Permille(rate.saturating_mul(units)),
                );
            }
            Key::ShipRecruitSpeed | Key::RegimentRecruitSpeed | Key::LocalTaxModifier => {
                if key == Key::ShipRecruitSpeed
                    && let Some(ModifierValue::Permille(rate)) =
                        read(Source::ProvincialProductionSize)
                    && let Some(production) = self.provinces[&id].development.production
                {
                    add(
                        Source::ProvincialProductionSize,
                        ModifierValue::Permille(rate.saturating_mul(production.into())),
                    );
                }
                // 只读动乱的独立明细。和封锁一样保留小数，最后由税账或合同取整。
                if let Some(ModifierValue::Permille(rate)) = read(Source::Unrest)
                    && rate != 0
                    && self.is_city(id)
                    && let Some(unrest) = self.modifier_date.and_then(|date| match unrest {
                        Some(read) => read(date),
                        None => self.province_unrest(id, date),
                    })
                    && unrest > Money::ZERO
                {
                    add(
                        Source::Unrest,
                        ModifierValue::Flat(Money::new(rate, 3) * unrest),
                    );
                }
            }
            _ => {}
        }
    }
}
