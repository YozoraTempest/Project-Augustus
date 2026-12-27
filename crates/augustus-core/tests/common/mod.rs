// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{CombatRules, ManpowerRules, MilitaryRules, Money};
pub fn military_rules() -> MilitaryRules {
    MilitaryRules {
        officers: Default::default(),
        leader_max_pips: 6,
        infantry_cost: Money::ONE,
        cavalry_cost: Money::ONE,
        artillery_cost: Money::ONE,
        infantry_days: 1,
        cavalry_days: 1,
        artillery_days: 1,
        infantry_speed: Money::ONE,
        cavalry_speed: Money::ONE,
        artillery_speed: Money::ONE,
        recruitment_full_refund_progress: Money::ONE,
        land_maintenance_factor: Money::ZERO,
        monthly_reinforce: Money::ZERO,
        extra_land_reinforce_cost: Money::ZERO,
        supply_base: 1,
        base_land_forcelimit: Money::ONE,
        base_naval_forcelimit: Money::ZERO,
        development_naval_forcelimit: Money::ZERO,
        naval_forcelimit_extra_cost_factor: Money::ZERO,
        development_land_forcelimit: Money::ZERO,
        land_forcelimit_extra_cost_factor: Money::ZERO,
        goods_land_forcelimit: Default::default(),
        tax_recruitment_time: Money::ZERO,
        starting_army_size: Money::ZERO,
        starting_army_size_at_war: Money::ZERO,
        max_army_professionalism: Money::ONE,
        manpower: ManpowerRules {
            base_capacity: 1000,
            per_development: 0,
            recovery_months: 12,
            minimum_monthly: 0,
            infantry_cost: 1000,
            cavalry_cost: 1000,
        },
        combat: CombatRules::baseline(),
    }
}

pub fn age_rules() -> augustus_core::AgeRules {
    use augustus_core::{AgeDef, AgeRules, script::TriggerExpr as T};
    AgeRules {
        definitions: vec![AgeDef {
            id: "dawn".into(),
            start_year: 1400,
            can_start: T::Always(true),
            religious_conflicts: false,
            papacy_factor_permille: 1000,
            absolutism_actions: Default::default(),
            objectives: vec![],
            abilities: vec![],
        }],
        ..Default::default()
    }
}
