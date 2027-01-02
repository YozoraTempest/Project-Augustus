// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::script::{EffectStmt, ScriptCatalog};
use crate::world::trade::test_fixtures::{age_rules, military_rules};
use crate::{Country, Faith, FaithSwitchState, Province, ProvinceKind, SavedGame, Simulation};

#[test]
fn piety_actions_use_script_rewards_and_keep_independent_cooldowns_across_saves() {
    let date = GameDate::new(1500, 1, 31).unwrap();
    let mut country = Country::new("AAA");
    country.religion = Some("sky".into());
    country.capital = Some(1);
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = province.owner.clone();
    province.religion = country.religion.clone();
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    let mut religions = ReligionRules::default();
    religions.faiths.insert("sky".into(), Faith::default());
    let mut catalog = ScriptCatalog::default();
    let kind = FaithResourceKind::Piety;
    catalog.faith_rules.features.insert(
        "sky".into(),
        FaithFeatures {
            religion: "sky".into(),
            switches: [(kind, FaithSwitchState::Yes)].into(),
            ..Default::default()
        },
    );
    let params = &mut catalog.faith_rules.params.piety;
    params.abs_threshold_micro = Some(600_000);
    params.cost_micro = Some(200_000);
    params.corruption_micro = Some(-1_500_000);
    params.manpower_micro = Some(500_000);
    params.action_cooldown_micro = Some(2_000_000);
    let mut w = World::new(
        [country],
        [(1, province)].into(),
        [1],
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religions)
    .with_age_rules(age_rules(), date)
    .with_script_catalog(catalog.clone());
    assert_eq!(
        w.quote_piety_action("AAA", true, date),
        Err(FaithBlock::Inactive)
    );
    catalog.enabled_dlcs.insert("Cradle of Civilization".into());
    w = w.with_script_catalog(catalog);
    let adjust = |world: &mut World, delta_micro| {
        world
            .script_change(
                &ScopeContext::country("AAA"),
                &EffectStmt::AddFaithResource { kind, delta_micro },
                date,
                None,
            )
            .unwrap();
    };
    adjust(&mut w, 600_000);
    w.adjust_corruption("AAA", 2_500_000);
    assert_eq!(
        w.apply_piety_action("AAA", false, date),
        Err(FaithBlock::Insufficient)
    );
    assert!(w.quote_piety_action("AAA", true, date).unwrap().available);
    w.apply_piety_action("AAA", true, date).unwrap();
    assert_eq!(w.corruption("AAA"), Some(Money::ONE));
    assert_eq!(w.faith_resource("AAA", kind).unwrap().value_micro, 400_000);

    adjust(&mut w, -1_000_000);
    w.script_country_change("AAA", &EffectStmt::AddManpower(-1_000), date);
    w.apply_piety_action("AAA", false, date).unwrap();
    assert_eq!(w.country_manpower("AAA").unwrap().available, 498);
    assert_eq!(w.faith_resource("AAA", kind).unwrap().value_micro, -400_000);
    adjust(&mut w, 1_000_000);
    let save = SavedGame::capture(&w, &Simulation::new(date), "AAA");
    let bytes = serde_json::to_vec(&save).unwrap();
    let saved: SavedGame = serde_json::from_slice(&bytes).unwrap();
    let mut restored = saved.restore(&w).unwrap().world;
    let until = GameDate::new(1502, 1, 31).unwrap();
    let before = until.previous_day().unwrap();
    for legalism in [true, false] {
        let quote = restored
            .quote_piety_action("AAA", legalism, before)
            .unwrap();
        assert_eq!(quote.cooldown_until, Some(until));
        assert!(!quote.available);
    }
    assert_eq!(
        restored.apply_piety_action("AAA", true, before),
        Err(FaithBlock::ConditionFailed)
    );
    assert_eq!(restored.corruption("AAA"), Some(Money::ONE));
    restored.apply_piety_action("AAA", true, until).unwrap();
    assert_eq!(restored.corruption("AAA"), Some(Money::ZERO));
}
