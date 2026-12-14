// SPDX-License-Identifier: GPL-3.0-only

mod common;
use augustus_core::{
    ActiveDisaster, AgeDef, AgeRules, Country, DiplomacyState, DisasterProgressRule, DisasterState,
    GameDate, Province, ProvinceKind, SubjectKind, World,
    script::{Evaluator, Factor, ScopeContext, TriggerExpr as T, WeightSpec},
};

fn opening() -> GameDate {
    GameDate::new(1450, 1, 1).unwrap()
}
fn world() -> World {
    let mut land = Province::new(ProvinceKind::Land);
    land.owner = Some("AAA".into());
    land.controller = land.owner.clone();
    land.development.tax = Some(1);
    land.development.production = Some(1);
    land.development.manpower = Some(1);
    let mut other = land.clone();
    other.owner = Some("CCC".into());
    other.controller = other.owner.clone();
    World::new(
        ["AAA", "BBB", "CCC"].map(Country::new),
        [(1, land), (2, other)].into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
}

#[test]
fn conditional_weights_multiply_while_disaster_progress_adds() {
    let world = world();
    let eval = Evaluator::new(&world, opening(), None);
    let scope = ScopeContext::country("AAA");
    let mut weight = WeightSpec::default();
    let mut progress = Vec::new();
    for (amount, enabled) in [(1500, true), (2000, true), (4000, false)] {
        weight.modifiers.push(Factor {
            factor_milli: amount,
            trigger: T::Always(enabled),
        });
        progress.push(DisasterProgressRule {
            monthly_milli: amount as i32,
            trigger: T::Always(enabled),
        });
    }
    assert_eq!(eval.eval_weight_milli(&scope, &weight), 3000);
    assert_eq!(eval.eval_disaster_progress_milli(&scope, &progress), 3500);
    weight.modifiers.push(Factor {
        factor_milli: 0,
        trigger: T::Always(true),
    });
    assert_eq!(eval.eval_weight_milli(&scope, &weight), 0);
}

#[test]
fn age_and_disaster_triggers_respect_country_and_ownership_scopes() {
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let mut disasters = DisasterState::default();
    disasters.active.insert(
        "AAA".into(),
        ActiveDisaster {
            id: "storm".into(),
            started_on: opening(),
        },
    );
    let rules = AgeRules {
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
    };
    let mut religions = augustus_core::ReligionRules::default();
    religions.faiths.insert("light".into(), Default::default());
    let world = world()
        .with_diplomacy(diplomacy)
        .with_religion_rules(religions)
        .with_disasters(Default::default(), disasters)
        .with_age_rules(rules, opening());
    let eval = Evaluator::new(&world, opening(), None);
    let scope = ScopeContext::country("AAA");
    let subjects = |tag: &str| T::AllSubjectCountry(Box::new(T::Tag(tag.into())));
    let count = |value| T::NumOfOwnedProvincesWith {
        value,
        body: Box::new(T::Always(true)),
    };
    for (yes, no) in [
        (T::CurrentAge("dawn".into()), T::CurrentAge("night".into())),
        (
            T::IsReligionEnabled("light".into()),
            T::IsReligionEnabled("shadow".into()),
        ),
        (subjects("BBB"), subjects("CCC")),
        (count(1), count(2)),
        (
            T::HasDisaster("storm".into()),
            T::HasDisaster("flood".into()),
        ),
    ] {
        assert!(eval.eval_bool(&scope, &yes), "{yes:?}");
        assert_eq!(
            eval.eval_tri(&scope, &no),
            augustus_core::script::TriBool::False,
            "{no:?}"
        );
    }
    assert!(!eval.eval_bool(&ScopeContext::country("CCC"), &T::HasAnyDisaster));
}
