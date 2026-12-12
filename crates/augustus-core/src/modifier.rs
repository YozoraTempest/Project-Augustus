// SPDX-License-Identifier: GPL-3.0-only

use crate::Money;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierKey {
    LocalTaxModifier,
    GlobalTaxModifier,
    LocalProductionEfficiency,
    ProductionEfficiency,
    TradeEfficiency,
    GlobalTariffs,
    VassalIncome,
    LocalManpowerModifier,
    GlobalManpowerModifier,
    LocalUnrest,
    GlobalUnrest,
    CoreCreationCost,
    InterestRate,
    LandMoraleModifier,
    FortMaintenanceModifier,
    GarrisonSizeModifier,
    MonthlyAutonomyChange,
    LocalAutonomyEffect,
    LandForcelimitFlat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierScope {
    Global,
    Country,
    Province,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierSource {
    TimedModifier { id: String },
    BaseRule,
    Building { id: String },
    Stability { level: i8 },
    Technology { branch: usize, level: u32 },
    NationalTraditions { id: String },
    Idea { group: String, idea: String },
    IdeaGroupBonus { id: String },
    NationalIdea { group: String, idea: String },
    NationalAmbition { id: String },
    GovernmentReform { id: String },
    Religion { id: String },
    LocalAutonomy { permille: u32 },
    Overextension { permille: u32 },
    NonCorePenalty,
    ReligiousIntolerance,
    CulturalDifference,
    AutonomyChange,
    ArmyMaintenance { permille: u32 },
    Bankruptcy,
    Monument { province: u32 },
    PeaceStatus,
    WarStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierValue {
    /// Add directly to the base quantity.
    Flat(Money),
    /// Add to the multiplier in thousandths: 400 denotes +40%.
    Permille(i64),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ModifierEntry {
    pub scope: ModifierScope,
    pub source: ModifierSource,
    pub value: ModifierValue,
}

/// Collects the contributions that apply to a single key and query target.
#[derive(Debug, Clone)]
pub struct ModifierAccumulator {
    key: ModifierKey,
    entries: Vec<ModifierEntry>,
}

impl ModifierAccumulator {
    pub fn new(key: ModifierKey) -> Self {
        Self {
            key,
            entries: Vec::new(),
        }
    }

    pub fn push(&mut self, entry: ModifierEntry) {
        self.entries.push(entry);
    }

    pub fn finish(self) -> ModifierBreakdown {
        let Self { key, mut entries } = self;
        // Sort by layer, then source and value, independently of collection order.
        entries.sort();
        let mut flat_total = Money::ZERO;
        let mut permille_total = 0_i128;
        for entry in &entries {
            match entry.value {
                ModifierValue::Flat(value) => flat_total += value,
                ModifierValue::Permille(value) => {
                    permille_total += i128::from(value);
                    // Legacy monument data uses source-ordered i32 saturation.
                    if key == ModifierKey::GarrisonSizeModifier {
                        permille_total =
                            permille_total.clamp(i128::from(i32::MIN), i128::from(i32::MAX));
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ModifierBreakdown {
    pub key: Option<ModifierKey>,
    pub flat_total: Money,
    pub permille_total: i64,
    pub entries: Vec<ModifierEntry>,
}

impl ModifierBreakdown {
    /// Build a rate modifier without allocating diagnostic source entries.
    pub(crate) fn rate(flat_total: Money, permille_total: i64) -> Self {
        Self {
            flat_total,
            permille_total,
            ..Self::default()
        }
    }

    pub fn factor_with_floor(&self, min_factor: Money) -> Money {
        (Money::ONE + Money::new(self.permille_total, 3)).max(min_factor)
    }

    pub fn apply(&self, base: Money, min_factor: Money) -> Money {
        (base + self.flat_total) * self.factor_with_floor(min_factor)
    }
}
