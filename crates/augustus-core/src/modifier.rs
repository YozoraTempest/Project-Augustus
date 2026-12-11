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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::{
        BuildingDefinition, CombatRules, Country, Development, ManpowerRules, MilitaryRules,
        Province, ProvinceKind, World,
    };

    use super::*;

    fn breakdown(entries: impl IntoIterator<Item = ModifierEntry>) -> ModifierBreakdown {
        let mut modifiers = ModifierAccumulator::new(ModifierKey::LocalTaxModifier);
        for entry in entries {
            modifiers.push(entry);
        }
        modifiers.finish()
    }

    fn entry(scope: ModifierScope, source: ModifierSource, value: ModifierValue) -> ModifierEntry {
        ModifierEntry {
            scope,
            source,
            value,
        }
    }

    #[test]
    fn empty_breakdown_keeps_its_key_and_leaves_the_base_unchanged() {
        let result = breakdown([]);
        assert_eq!(result.key, Some(ModifierKey::LocalTaxModifier));
        assert!(result.entries.is_empty());
        assert_eq!(result.apply(Money::from(27), Money::ZERO), Money::from(27));
    }

    #[test]
    fn entries_are_ordered_global_then_country_then_province() {
        use ModifierScope::{Country, Global, Province};
        let global = entry(
            Global,
            ModifierSource::BaseRule,
            ModifierValue::Permille(100),
        );
        let country = entry(
            Country,
            ModifierSource::Stability { level: 3 },
            ModifierValue::Permille(300),
        );
        let province = entry(
            Province,
            ModifierSource::NonCorePenalty,
            ModifierValue::Permille(-200),
        );
        let result = breakdown([province.clone(), country.clone(), global.clone()]);
        assert_eq!(result.entries, [global, country, province]);
        assert_eq!(result.permille_total, 200);
        assert_eq!(result.factor_with_floor(Money::ZERO), Money::new(12, 1));
    }

    #[test]
    fn multiple_entries_from_one_source_are_retained_in_canonical_order() {
        let source = ModifierSource::Building {
            id: "tax_building".to_owned(),
        };
        let flat = entry(
            ModifierScope::Province,
            source.clone(),
            ModifierValue::Flat(Money::ONE),
        );
        let positive = entry(
            ModifierScope::Province,
            source.clone(),
            ModifierValue::Permille(200),
        );
        let negative = entry(
            ModifierScope::Province,
            source,
            ModifierValue::Permille(-75),
        );
        let input = [
            flat.clone(),
            positive.clone(),
            negative.clone(),
            flat.clone(),
        ];
        let result = breakdown(input.clone());
        assert_eq!(result, breakdown(input.into_iter().rev()));
        assert_eq!(result.entries, [flat.clone(), flat, negative, positive]);
        assert_eq!(result.flat_total, Money::TWO);
        assert_eq!(result.permille_total, 125);
    }

    #[test]
    fn apply_adds_the_flat_delta_before_the_multiplier() {
        let result = breakdown([
            entry(
                ModifierScope::Global,
                ModifierSource::BaseRule,
                ModifierValue::Flat(Money::new(225, 2)),
            ),
            entry(
                ModifierScope::Country,
                ModifierSource::PeaceStatus,
                ModifierValue::Permille(250),
            ),
        ]);
        assert_eq!(
            result.apply(Money::new(775, 2), Money::ZERO),
            Money::new(125, 1)
        );
    }

    #[test]
    fn factor_clamps_to_the_caller_supplied_floor() {
        let result = breakdown([entry(
            ModifierScope::Country,
            ModifierSource::Bankruptcy,
            ModifierValue::Permille(-1_250),
        )]);
        assert_eq!(result.factor_with_floor(Money::ZERO), Money::ZERO);
        assert_eq!(result.apply(Money::from(10), Money::new(1, 1)), Money::ONE);
        assert_eq!(result.factor_with_floor(Money::MIN), Money::new(-25, 2));
    }

    #[test]
    fn permille_contributions_cancel_before_converting_to_the_total() {
        let from_base = |permille| {
            entry(
                ModifierScope::Global,
                ModifierSource::BaseRule,
                ModifierValue::Permille(permille),
            )
        };
        let result = breakdown([from_base(i64::MIN), from_base(-200), from_base(i64::MAX)]);
        assert_eq!(result.permille_total, -201);
    }

    fn world() -> World {
        let mut first = Country::new("AAA");
        first.capital = Some(1);
        let mut second = Country::new("BBB");
        second.capital = Some(4);
        let land = |owner: Option<&str>| {
            let mut province = Province::new(ProvinceKind::Land);
            province.owner = owner.map(str::to_owned);
            province.controller = province.owner.clone();
            province.development = Development {
                tax: Some(10),
                production: Some(1),
                manpower: Some(1),
            };
            province
        };
        let mut capital = land(Some("AAA"));
        capital
            .buildings
            .extend(["precise".to_owned(), "penalty".to_owned()]);
        let building = |id: &str, tax_modifier| BuildingDefinition {
            id: id.to_owned(),
            cost: Money::ZERO,
            months: 1,
            tax_modifier,
            local_production_efficiency: Money::ZERO,
            land_forcelimit: Money::ZERO,
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level: 0,
            replaces: None,
            constructible: true,
        };
        World::with_garrison_monuments(
            [first, second],
            BTreeMap::from([
                (1, capital),
                (2, land(Some("AAA"))),
                (3, land(None)),
                (4, land(Some("BBB"))),
            ]),
            [1, 2, 3, 4],
            [
                building("precise", Money::new(4567, 4)),
                building("penalty", Money::new(-2, 1)),
                building("additional_penalty", Money::new(-2, 0)),
            ],
            MilitaryRules {
                infantry_cost: Money::ONE,
                cavalry_cost: Money::ONE,
                infantry_days: 1,
                cavalry_days: 1,
                infantry_speed: Money::ONE,
                cavalry_speed: Money::ONE,
                artillery_cost: Money::from(30),
                artillery_days: 120,
                artillery_speed: Money::ONE,
                recruitment_full_refund_progress: Money::ONE,
                land_maintenance_factor: Money::ZERO,
                monthly_reinforce: Money::ZERO,
                extra_land_reinforce_cost: Money::ZERO,
                supply_base: 6,
                base_land_forcelimit: Money::ZERO,
                development_land_forcelimit: Money::ONE,
                land_forcelimit_extra_cost_factor: Money::TWO,
                goods_land_forcelimit: BTreeMap::new(),
                tax_recruitment_time: Money::ZERO,
                starting_army_size: Money::ZERO,
                starting_army_size_at_war: Money::ZERO,
                manpower: ManpowerRules {
                    base_capacity: 1_000,
                    per_development: 1_000,
                    recovery_months: 10,
                    minimum_monthly: 1,
                    infantry_cost: 1_000,
                    cavalry_cost: 1_000,
                },
                combat: CombatRules::baseline(),
            },
            [],
            BTreeMap::from([(1, 150), (2, 200), (3, 999), (4, -100), (99, 500)]),
        )
        .unwrap()
    }

    #[test]
    fn province_breakdown_reproduces_precise_building_tax() {
        let world = world();
        let result = world
            .province_modifier_breakdown(1, ModifierKey::LocalTaxModifier)
            .unwrap();
        assert_eq!(
            result.entries,
            [
                entry(
                    ModifierScope::Province,
                    ModifierSource::Building {
                        id: "penalty".to_owned()
                    },
                    ModifierValue::Flat(Money::new(-2, 1))
                ),
                entry(
                    ModifierScope::Province,
                    ModifierSource::Building {
                        id: "precise".to_owned()
                    },
                    ModifierValue::Flat(Money::new(4567, 4))
                ),
            ]
        );
        assert_eq!(result.flat_total, Money::new(2567, 4));
        assert_eq!(
            world.province_building_tax_modifier(1),
            Some(result.flat_total)
        );
        assert_eq!(world.province_annual_tax(1), Some(Money::new(12567, 3)));
    }

    #[test]
    fn construction_preview_keeps_negative_tax_rates() {
        let world = world();
        assert_eq!(
            world.province_monthly_tax_after_building(1, "additional_penalty"),
            Some(Money::new(-7433, 3) / Money::from(12))
        );
    }

    #[test]
    fn owned_province_inherits_the_countrys_monument_garrison_contributions() {
        let world = world();
        let key = ModifierKey::GarrisonSizeModifier;
        let result = world.country_modifier_breakdown("AAA", key).unwrap();
        assert_eq!(world.province_modifier_breakdown(1, key).unwrap(), result);
        assert_eq!(
            result.entries,
            [
                entry(
                    ModifierScope::Country,
                    ModifierSource::Monument { province: 1 },
                    ModifierValue::Permille(150)
                ),
                entry(
                    ModifierScope::Country,
                    ModifierSource::Monument { province: 2 },
                    ModifierValue::Permille(200)
                ),
            ]
        );
        assert_eq!(
            result.apply(Money::from(1_000), Money::ZERO),
            Money::from(1_350)
        );
        assert_eq!(world.province_garrison_cap(1), 1_350);
        assert_eq!(world.province_garrison_cap(4), 900);
    }

    #[test]
    fn world_distinguishes_missing_targets_from_targets_without_modifiers() {
        let world = world();
        let key = ModifierKey::GarrisonSizeModifier;
        assert_eq!(world.country_modifier_breakdown("missing", key), None);
        assert_eq!(world.province_modifier_breakdown(99, key), None);
        let ownerless = world.province_modifier_breakdown(3, key).unwrap();
        assert!(ownerless.entries.is_empty());
        assert_eq!(ownerless.key, Some(key));
        assert!(
            world
                .country_modifier_breakdown("AAA", ModifierKey::LocalTaxModifier)
                .unwrap()
                .entries
                .is_empty()
        );
    }
}
