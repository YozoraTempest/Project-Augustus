// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{script::compile_script_catalog, world::OpeningWorld};
use augustus_core::{
    ModifierKey,
    script::{Evaluator, ScopeContext, TriBool},
};

#[test]
fn first_place_and_numeric_inequalities_follow_effective_rules() {
    let base = super::super::files(&[
        (
            "common/defines.lua",
            "NDefines = { NDiplomacy = { NUM_OF_GREAT_POWERS = 2, LEAVING_GREAT_POWER_YEARS = 4, GREAT_POWER_SUBJECT_CONTRIBUTION = 0.4 } }",
        ),
        (
            "common/static_modifiers/rank.txt",
            "is_great_power = { max_absolutism = 7 prestige_decay = -0.01 embracement_cost = -0.1 }",
        ),
        (
            "decisions/rank.txt",
            "country_decisions = {
        leader = { allow = { is_great_power = yes great_power_rank = 1 num_of_great_powers = 2 } }
        lower = { allow = { great_power_rank > 1 } }
        first = { allow = { great_power_rank < 2 NOT = { great_power_rank = 2 } } }
        unknown = { allow = { NOT = { great_power_rank = 1 } } }
      }",
        ),
    ]);
    let stack = ContentStack::single_base(base.path());
    let (catalog, _) = compile_script_catalog(&stack);
    let mini = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let opening = OpeningWorld::load_requested(&mini, Some("1444.11.11"), None, None)
        .unwrap()
        .0;
    let date = opening.start_date();
    let eval = |w: &World, t: &str, id: &str| {
        Evaluator::new(w, date, None)
            .eval_tri(&ScopeContext::country(t), &catalog.decisions[id].allow)
    };
    let disabled = attach(opening.into_world(), &stack, date, &Default::default());
    assert_eq!(eval(&disabled, "FRA", "unknown"), TriBool::Unknown);
    for dlc in ["Rights of Man", "Emperor"] {
        let w = attach(disabled.clone(), &stack, date, &[dlc.into()].into());
        let (first, second) = if w.great_power_rank("FRA") == Some(1) {
            ("FRA", "ENG")
        } else {
            ("ENG", "FRA")
        };
        assert_eq!(eval(&w, first, "leader"), TriBool::True);
        assert_eq!(eval(&w, second, "leader"), TriBool::False);
        assert_eq!(eval(&w, first, "lower"), TriBool::False);
        assert_eq!(eval(&w, second, "lower"), TriBool::True);
        assert_eq!(eval(&w, first, "first"), TriBool::True);
        assert_eq!(eval(&w, second, "first"), TriBool::False);
        let modifier = |key| w.country_modifier_breakdown(first, key).unwrap();
        assert_eq!(
            modifier(ModifierKey::MaxAbsolutism).flat_total,
            Money::from(7)
        );
        let change = |key| {
            modifier(key).permille_total
                - disabled
                    .country_modifier_breakdown(first, key)
                    .unwrap()
                    .permille_total
        };
        assert_eq!(change(ModifierKey::PrestigeDecay), -10);
        assert_eq!(change(ModifierKey::EmbracementCost), -100);
    }
}
