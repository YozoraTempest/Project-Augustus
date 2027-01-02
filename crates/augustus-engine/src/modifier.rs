// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierValue<F> {
    /// Add directly to the base quantity.
    Flat(F),
    /// Add to the multiplier in thousandths: 400 denotes +40%.
    Permille(i64),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ModifierEntry<Scope, Source, F> {
    pub scope: Scope,
    pub source: Source,
    pub value: ModifierValue<F>,
}

/// Collects the contributions that apply to a single key and query target.
#[derive(Debug, Clone)]
pub struct ModifierAccumulator<K, Scope, Source, F> {
    key: K,
    entries: Vec<ModifierEntry<Scope, Source, F>>,
}

impl<K, Scope, Source, F> ModifierAccumulator<K, Scope, Source, F> {
    pub fn new(key: K) -> Self {
        Self {
            key,
            entries: Vec::new(),
        }
    }

    /// Contributions in insertion order, before sorting and folding.
    pub fn entries(&self) -> &[ModifierEntry<Scope, Source, F>] {
        &self.entries
    }

    pub fn push(&mut self, entry: ModifierEntry<Scope, Source, F>) {
        self.entries.push(entry);
    }

    pub fn key(&self) -> &K {
        &self.key
    }
}

impl<K, Scope: Ord, Source: Ord, F: Ord + Copy + Default + std::ops::AddAssign>
    ModifierAccumulator<K, Scope, Source, F>
{
    /// F::default() must represent the additive identity.
    pub fn finish(self) -> ModifierBreakdown<K, Scope, Source, F> {
        self.finish_with_permille_clamp(None)
    }

    /// Apply bounds after each sorted contribution, before adding the next one.
    pub fn finish_with_permille_clamp(
        self,
        bounds: Option<(i128, i128)>,
    ) -> ModifierBreakdown<K, Scope, Source, F> {
        let Self { key, mut entries } = self;
        // Sort by layer, then source and value, independently of collection order.
        entries.sort();
        let mut flat_total = F::default();
        let mut permille_total = 0_i128;
        for entry in &entries {
            match entry.value {
                ModifierValue::Flat(value) => flat_total += value,
                ModifierValue::Permille(value) => {
                    permille_total += i128::from(value);
                    if let Some((min, max)) = bounds {
                        permille_total = permille_total.clamp(min, max);
                    }
                }
            }
        }
        ModifierBreakdown {
            key: Some(key),
            flat_total,
            permille_total: permille_total.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64,
            entries,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModifierBreakdown<K, Scope, Source, F> {
    pub key: Option<K>,
    pub flat_total: F,
    pub permille_total: i64,
    pub entries: Vec<ModifierEntry<Scope, Source, F>>,
}
