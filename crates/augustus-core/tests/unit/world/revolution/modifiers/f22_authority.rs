// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
use crate::{
    AbsolutismAction, AgeDef, AgeRules, ModifierKey, ModifierValue, script::TriggerExpr,
};
#[test]
fn zealous_government_suspends_absolutism_and_pays_for_each_strengthening_once() {
    let mut w = world().with_age_rules(
        AgeRules {
            base_max_absolutism: 100,
            absolutism_modifiers: vec![(ModifierKey::Discipline, ModifierValue::Permille(120))],
            definitions: vec![AgeDef {
                id: "age_of_revolutions".into(),
                start_year: 1700,
                can_start: TriggerExpr::Always(true),
                religious_conflicts: false,
                papacy_factor_permille: 0,
                absolutism_actions: [(AbsolutismAction::Stability, 1)].into(),
                objectives: vec![],
                abilities: vec![],
            }],
            ..Default::default()
        },
        date(),
    );
    w.country_mut("FRA").unwrap().absolutism_milli = 50000;
    let rate = |w: &crate::World| {
        w.country_modifier_breakdown("FRA", ModifierKey::Discipline)
            .unwrap()
            .permille_total
    };
    let before = rate(&w);
    embrace(&mut w, "FRA");
    assert_eq!(rate(&w), before - 60);
    assert_eq!(
        w.absolutism_after_action("FRA", AbsolutismAction::Stability),
        Some(50000)
    );
    let quote = w.quote_strengthen_government("FRA", date()).unwrap();
    w.strengthen_government("FRA", quote.clone(), date())
        .unwrap();
    assert!(w.strengthen_government("FRA", quote, date()).is_err());
    assert_eq!(w.country("FRA").unwrap().monarch_power.mil, 200);
    assert_eq!(w.revolutionary_zeal("FRA").unwrap().0, 5000);
    assert_eq!(rate(&w), before - 58);
}
