// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
use crate::{AbsolutismAction, AgeDef, AgeRules, ModifierKey, ModifierValue, script::TriggerExpr};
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

    // 同日替换热忱定义。即使专制度有余额，也不能补上热忱未声明的键。
    w.country_mut("FRA").unwrap().absolutism_milli = 50000;
    let replace = |w: crate::World, values| {
        w.with_revolution_modifiers(vec![], values, crate::revolution_types::MilliPoints(0), 500)
    };
    let w = replace(w, vec![]);
    assert_eq!(rate(&w), before - 60);
    let w = replace(
        w,
        vec![
            (ModifierKey::Discipline, ModifierValue::Permille(-51)),
            (ModifierKey::Discipline, ModifierValue::Permille(39)),
        ],
    );
    assert_eq!(rate(&w), before - 61);
    assert_eq!(rate(&replace(w, vec![])), before - 60);
}

#[test]
fn golden_era_reprices_and_clips_zeal_on_the_exact_day() {
    use crate::{AgeObjectiveDef, Command, SavedGame, Simulation, revolution_types::MilliPoints};
    for bonus in [None, Some(0), Some(-12500), Some(10000), Some(200000)] {
        let rules = AgeRules {
            golden_era_years: 1,
            golden_era_zeal_milli: bonus,
            definitions: vec![AgeDef {
                id: "age_of_revolutions".into(),
                start_year: 1700,
                can_start: TriggerExpr::Always(true),
                religious_conflicts: false,
                papacy_factor_permille: 0,
                absolutism_actions: Default::default(),
                objectives: ["bay", "city", "river"]
                    .map(|id| AgeObjectiveDef {
                        id: id.into(),
                        allow: TriggerExpr::Always(true),
                        condition: TriggerExpr::Always(true),
                    })
                    .into(),
                abilities: vec![],
            }],
            ..Default::default()
        };
        let initial = world().with_age_rules(rules, date());
        let mut w = initial.clone();
        assert_eq!(w.max_revolutionary_zeal("FRA"), None);
        embrace(&mut w, "FRA");
        for id in [1, 2] {
            w.set_revolution_in_province(id, false, None);
        }
        let base = w.max_revolutionary_zeal("FRA").unwrap().0;
        assert!(base < 100000);
        w.execute(
            Command::StartGoldenAge {
                country: "FRA".into(),
            },
            date(),
        )
        .unwrap();
        let cap = (base + bonus.unwrap_or_default()).clamp(0, 100000);
        assert_eq!(w.max_revolutionary_zeal("FRA"), Some(MilliPoints(cap)));
        w.add_revolutionary_zeal("FRA", MilliPoints(200000))
            .unwrap();
        assert_eq!(w.revolutionary_zeal("FRA"), Some(MilliPoints(cap)));
        // The revolution helper seeds enlightenment without an institution definition.
        // Once the reform is active, use the empty institution catalog for both sides.
        w = w.with_institution_rules(Default::default(), date());
        let mut resumed = SavedGame::capture(&w, &Simulation::new(date()), "FRA")
            .restore(&initial)
            .unwrap();
        let end = w.ages().countries["FRA"].golden_age_until.unwrap();
        for state in [&mut w, &mut resumed.world] {
            assert_eq!(state.max_revolutionary_zeal("FRA"), Some(MilliPoints(cap)));
            state.advance_age_dates(end);
            assert_eq!(state.max_revolutionary_zeal("FRA"), Some(MilliPoints(base)));
            assert_eq!(
                state.revolutionary_zeal("FRA"),
                Some(MilliPoints(base.min(cap)))
            );
        }
    }
}
