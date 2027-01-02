// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ModifierAccumulator, ModifierKey, ModifierSource as Source, ModifierValue as Value, Money,
    PoliticsRules, SavedGame, Simulation, World,
    world::{ModifierCountry, trade::test_fixtures::coast},
};

fn entries(world: &World, key: ModifierKey) -> Vec<(Source, Value)> {
    let collect = |flags| {
        let mut out = ModifierAccumulator::new(key);
        if flags != 0 {
            world.collect_politics_country_modifiers(
                &ModifierCountry::new(world, "AAA"),
                key,
                flags,
                &mut out,
            );
        }
        out
    };
    let out = collect(world.modifier_sources(key).politics);
    // 放行两张表即为原路径，在 finish 排序之前对照作用域、来源、顺序和值。
    assert_eq!(out.entries(), collect(u8::MAX).entries());
    out.entries()
        .iter()
        .map(|e| (e.source.clone(), e.value))
        .collect()
}

#[test]
fn political_tables_follow_same_day_replacement_and_core_changes() {
    let key = ModifierKey::TradeEfficiency;
    let rate = Value::Permille;
    let mut world = coast::realm().with_politics_rules(PoliticsRules {
        overextension_per_dev_permille: 200,
        ..Default::default()
    });
    world.country_mut("AAA").unwrap().war_exhaustion_milli = 2000;
    let mut rules = world.economy_rules().clone();
    rules.peace_modifiers.insert(key, rate(-8));
    let old = world.with_economy_rules(rules.clone());
    let peace = || (Source::PeaceStatus, rate(-8));
    assert_eq!(entries(&old, key), [peace()]);
    rules.war_exhaustion_permille.insert(key, i64::MAX);
    let branch = old.clone().with_economy_rules(rules.clone());
    let exhaustion = || (Source::WarExhaustion, rate(i64::MAX));
    assert_eq!(entries(&branch, key), [peace(), exhaustion()]);
    rules.overextension_modifiers.insert(key, rate(i64::MIN));
    let mut changed = branch.clone().with_economy_rules(rules);
    changed.set_province_core(2, "AAA", false);
    // 第二省发展度 9，过扩 1800‰。两项乘积分别越过 i64 的上下界。
    assert_eq!(
        entries(&changed, key),
        [
            peace(),
            exhaustion(),
            (Source::Overextension { permille: 1800 }, rate(i64::MIN))
        ]
    );
    changed.set_province_core(2, "AAA", true);
    changed.country_mut("AAA").unwrap().war_exhaustion_milli = 0;
    assert_eq!(entries(&changed, key), [peace()]);

    let saved = SavedGame::capture(&branch, &Simulation::new(coast::date()), "AAA");
    let content = branch
        .clone()
        .with_economy_rules(old.economy_rules().clone());
    assert_eq!(entries(&content, key), [peace()]);
    let expected = content.country_modifier_breakdown("AAA", key).unwrap();
    let restored = saved.restore(&content).unwrap().world;
    assert_eq!(entries(&restored, key), [peace()]);
    assert_eq!(
        restored.country_modifier_breakdown("AAA", key).unwrap(),
        expected
    );
    assert_eq!(entries(&branch, key), [peace(), exhaustion()]);
    assert_eq!(entries(&old, key), [peace()]);
}

#[test]
fn implicit_politics_keep_live_peace_and_flat_unrest_without_rate_tables() {
    let mut world = coast::realm();
    let mut rules = world.economy_rules().clone();
    rules.overextension_modifiers.clear();
    // 稳定度为零仍会登记声明，移除后仅常驻入口能提供叛乱度平值。
    rules
        .positive_stability_modifiers
        .remove(&ModifierKey::GlobalUnrest);
    rules
        .negative_stability_modifiers
        .remove(&ModifierKey::GlobalUnrest);
    rules.unrest_per_war_exhaustion = Some(Money::ONE);
    world = world.with_economy_rules(rules);
    world.country_mut("AAA").unwrap().war_exhaustion_milli = 2000;
    assert_eq!(
        entries(&world, ModifierKey::GlobalUnrest),
        [(Source::WarExhaustion, Value::Flat(Money::TWO))]
    );
    let default_peace = entries(&world, ModifierKey::GlobalAutonomy);
    assert_eq!(
        default_peace,
        [(Source::PeaceStatus, Value::Flat(-Money::new(100, 3)))]
    );
    let old = world.clone();
    world = world.with_politics_rules(PoliticsRules {
        autonomy_peace_decay_milli: 321,
        ..Default::default()
    });
    assert_eq!(
        entries(&world, ModifierKey::GlobalAutonomy),
        [(Source::PeaceStatus, Value::Flat(-Money::new(321, 3)))]
    );
    assert_eq!(entries(&old, ModifierKey::GlobalAutonomy), default_peace);
}
