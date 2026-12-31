// SPDX-License-Identifier: GPL-3.0-only

mod costs;

use super::World;
use crate::{
    LocalYieldSource as Source, ModifierAccumulator, ModifierEntry, ModifierKey as Key,
    ModifierScope, ModifierSource, ModifierValue, Money, politics::CoreGrade, script::LandStatus,
};

impl Source {
    pub(super) fn administration(status: LandStatus, grade: Option<CoreGrade>) -> Self {
        match (status, grade) {
            (LandStatus::Territory, None) => Self::TerritoryNonCore,
            (LandStatus::Territory, Some(_)) => Self::TerritoryCore,
            (LandStatus::State, Some(CoreGrade::Territorial)) => Self::PartialCore,
            (_, None) => Self::NonCore,
            _ => Self::FullCore,
        }
    }
}

impl World {
    // Seats receive explicit levels only for their own classified cores.
    // The public core membership still applies on maps without areas.
    pub(super) fn yield_grade(&self, owner: &str, id: u32) -> Option<CoreGrade> {
        self.core_grade(owner, id).or_else(|| {
            self.provinces[&id]
                .cores
                .contains(owner)
                .then_some(CoreGrade::LegacyUnclassified)
        })
    }

    pub(super) fn declared_floor(&self, source: Source) -> Option<Money> {
        match self
            .economy_rules
            .local_yields
            .get(&source)?
            .get(&Key::MinLocalAutonomy)?
        {
            ModifierValue::Flat(value) => Some(*value),
            _ => None,
        }
    }

    fn collect_site_rates(&self, id: u32, key: Key, out: &mut ModifierAccumulator) {
        let rules = &self.economy_rules.local_yields;
        if rules.is_empty() || !self.is_city(id) {
            return;
        }
        let p = &self.provinces[&id];
        let mut add = |source, units: i64| {
            if let Some(ModifierValue::Permille(rate)) =
                rules.get(&source).and_then(|row| row.get(&key))
            {
                out.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::LocalYield { source },
                    value: ModifierValue::Permille(rate.saturating_mul(units)),
                });
            }
        };
        add(
            Source::ProvincialTaxIncome,
            i64::from(p.development.tax.unwrap_or_default()),
        );
        if key == Key::BuildTime {
            return;
        }
        if self.port_sea(id).is_some() {
            add(Source::Port, 1);
        }
        let owner = p.owner.as_deref().unwrap();
        if self.land_status(owner, id) == LandStatus::State {
            add(Source::InState, 1);
            if self
                .country(owner)
                .and_then(|c| c.capital)
                .and_then(|capital| self.area_of(capital))
                == self.area_of(id)
            {
                add(Source::InCapitalState, 1);
            }
        }
    }

    // The normal rate accumulator already starts at 100%. Replace only the
    // declared shares of that unit, leaving unrelated bonuses additive.
    pub(super) fn collect_local_yields(&self, id: u32, key: Key, out: &mut ModifierAccumulator) {
        self.collect_local_costs(id, key, out);
        if matches!(key, Key::LocalInstitutionSpread | Key::LocalUnrest)
            && self.provinces[&id].conversion.is_some()
            && let Some(&value) = self
                .economy_rules
                .local_yields
                .get(&Source::ActiveMissionary)
                .and_then(|row| row.get(&key))
        {
            out.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: ModifierSource::LocalYield {
                    source: Source::ActiveMissionary,
                },
                value,
            });
        }
        if matches!(key, Key::LocalInstitutionSpread | Key::BuildTime) {
            self.collect_site_rates(id, key, out);
            return;
        }
        let base = match key {
            Key::LocalManpowerModifier => Some(Source::Land),
            Key::LocalTaxModifier | Key::LocalSailorsModifier => Some(Source::City),
            Key::GlobalMissionaryStrength | Key::MinLocalAutonomy => None,
            _ => return,
        };
        let rules = &self.economy_rules.local_yields;
        if rules.is_empty() || !self.is_city(id) {
            return;
        }
        let owner = self.provinces[&id].owner.as_deref().unwrap();
        let grade = self.yield_grade(owner, id);
        let admin = Source::administration(self.land_status(owner, id), grade);
        let mut replaced = 0;
        for source in base.into_iter().chain([admin]) {
            if let Some(&value) = rules.get(&source).and_then(|row| row.get(&key)) {
                out.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::LocalYield { source },
                    value,
                });
                if base.is_some() && (Some(source) == base || grade.is_some()) {
                    replaced += if Some(source) == base { 250 } else { 750 };
                }
            }
        }
        // With no declaration for this output at all, keep the standalone
        // world's original formula, including in a province without a core.
        if grade.is_none()
            && base.is_some()
            && (replaced != 0
                || rules
                    .iter()
                    .any(|(source, row)| *source != Source::Unrest && row.contains_key(&key)))
        {
            replaced += 750;
        }
        if replaced != 0 {
            out.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: ModifierSource::ImplicitYieldBase,
                value: ModifierValue::Permille(-replaced),
            });
        }
    }
}
