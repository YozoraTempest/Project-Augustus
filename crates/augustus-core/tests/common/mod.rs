// SPDX-License-Identifier: GPL-3.0-only

include!("military.rs");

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
