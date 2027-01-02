// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{Command, Country, Simulation, world::trade::test_fixtures::military_rules};

#[test]
fn zero_improvement_skips_opinion_and_diplomacy_changes_until_growth_resumes() {
    let mut world = World::new(
        ["AAA", "BBB"].map(Country::new),
        BTreeMap::new(),
        [],
        [],
        military_rules(),
        [],
    )
    .unwrap();
    let start = GameDate::new(1500, 1, 31).unwrap();
    let mut sim = Simulation::new(start);
    world
        .execute(
            Command::SendImproveRelations {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    world.set_improve_relation_bonus("AAA", "BBB", -1000);
    world.take_change_log();
    sim.advance_days(&mut world, 1, None);
    assert!(world.diplomacy().opinion_modifiers("BBB", "AAA").is_empty());
    assert!(!world.take_change_log().domains.contains(D::DIPLOMACY));

    world.set_improve_relation_bonus("AAA", "BBB", 0);
    sim.advance_days(&mut world, 28, None);
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(3000));
    assert!(world.change_log().domains.contains(D::DIPLOMACY));
}

#[test]
fn overlord_entries_follow_same_day_relation_changes_and_rule_replacement() {
    use crate::{
        ColonyRules, DiplomacyRules, ModifierKey, ModifierValue, Province, ProvinceKind,
        SubjectTypeRules,
    };

    let key = ModifierKey::GlobalTradePower;
    let rule = |kind, value| SubjectTypeRules {
        kind,
        large_colonial_modifier: true,
        modifier_overlord: vec![(key, ModifierValue::Permille(value))],
        ..Default::default()
    };
    let mut city = Province::new(ProvinceKind::Land);
    city.owner = Some("CCC".into());
    city.development.tax = Some(1);
    city.development.production = Some(1);
    city.development.manpower = Some(1);
    let mut world = World::new(
        ["AAA", "BBB", "CCC", "DDD"].map(Country::new),
        [(1, city)].into(),
        [1],
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy_rules(DiplomacyRules {
        subject_types: [
            ("vassal".into(), rule(SubjectKind::Vassal, 10)),
            ("colony".into(), rule(SubjectKind::Colony, 20)),
            ("tributary_state".into(), rule(SubjectKind::Vassal, 30)),
        ]
        .into(),
        ..Default::default()
    })
    .with_colony_rules(ColonyRules {
        large_colonial_nation_limit: 1,
        large_colonial_modifiers: vec![(key, ModifierValue::Permille(40))],
        ..Default::default()
    });
    let entries = |w: &World| {
        // 先核对两个来源的追加顺序，再核对公开明细排序、来源和合计。
        let mut raw = crate::ModifierAccumulator::new(key);
        w.collect_subject_overlord_modifiers("AAA", key, &mut raw);
        w.collect_colony_modifiers("AAA", key, &mut raw);
        let values = raw
            .entries()
            .iter()
            .map(|entry| entry.value)
            .collect::<Vec<_>>();
        assert_eq!(
            w.country_modifier_breakdown("AAA", key).unwrap(),
            raw.finish()
        );
        values
    };
    assert!(entries(&world).is_empty());
    // 朝贡标签排在普通属国之前，仍在两条普通关系之后结算。宗主与附庸均无地。
    assert!(world.diplomacy.add_opening_tributary("AAA", "BBB"));
    world
        .diplomacy
        .add_subject("AAA", "DDD", SubjectKind::Vassal);
    world
        .diplomacy
        .add_subject("AAA", "CCC", SubjectKind::Colony);
    let original = [20, 10, 30, 40].map(ModifierValue::Permille);
    assert_eq!(entries(&world), original);
    let old = world.clone();
    world.diplomacy.subjects.remove("CCC");
    assert_eq!(entries(&world), [10, 30].map(ModifierValue::Permille));
    world.diplomacy.tributary_overlords.remove("BBB");
    assert_eq!(entries(&world), [ModifierValue::Permille(10)]);
    world
        .diplomacy
        .add_subject("AAA", "CCC", SubjectKind::Colony);
    assert_eq!(entries(&world), [20, 10, 40].map(ModifierValue::Permille));

    // 空经济定义会同时屏蔽外交回退与大型殖民地奖励。
    let mut rules = world.economy_rules().clone();
    rules
        .subject_benefits
        .insert("colony".into(), Default::default());
    world = world.with_economy_rules(rules);
    assert_eq!(entries(&world), [ModifierValue::Permille(10)]);
    assert!(entries(&world.with_diplomacy(DiplomacyState::default())).is_empty());
    assert_eq!(entries(&old), original);
}
