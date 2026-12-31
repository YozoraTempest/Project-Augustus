// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::revolution::guard::recruitment::SlackenRules;

fn prepared(ap: i64, available: u64) -> World {
    let mut w = war();
    w.guard_rules_mut().recruitment_rules.slacken = Some(SlackenRules {
        cost: Money::new(1, 2),
        minimum: Money::ZERO,
        manpower_limit: Money::new(95, 2),
        yearly: Money::new(-5, 2),
        recovery: 2000,
    });
    w.change_army_professionalism("AAA", Money::new(ap, 6));
    let c = w.country_mut("AAA").unwrap();
    c.finances.refund(Money::from(100));
    c.manpower.as_mut().unwrap().available = available;
    w
}

#[test]
fn recruitment_thresholds_and_restoration() {
    for (ap, pool) in [(9999, 0), (100000, 950), (100000, 1000)] {
        let mut w = prepared(ap, pool);
        assert!(w.set_slacken_recruitment("AAA", true).is_err());
        assert_eq!(w.army_professionalism("AAA"), Money::new(ap, 6));
    }
    for (ap, pool, after) in [(10000, 0, 83), (10001, 0, 250), (100000, 700, 950)] {
        let mut w = prepared(ap, pool);
        w.set_slacken_recruitment("AAA", true).unwrap();
        assert_eq!(w.army_professionalism("AAA"), Money::new(ap - 10000, 6));
        let guard = w.capture_guard();
        let encoded = serde_json::to_value(guard.professionalism["AAA"]).unwrap();
        assert!(serde_json::from_value::<u32>(encoded["ppm"].clone()).is_err());
        assert_eq!(encoded["ppm"]["slackening"], ap - 10000);
        let mut plain = world();
        assert!(plain.restore_guard(guard.clone(), date()).is_err());
        let mut invalid = guard;
        invalid.professionalism.get_mut("AAA").unwrap().ppm = 1_000_001;
        assert!(w.restore_guard(invalid, date()).is_err());
        w.recover_monthly_manpower();
        w.settle_army_drill(GameDate::new(1451, 1, 1).unwrap());
        assert!(!w.slackening("AAA"));
        assert_eq!(w.country_manpower("AAA").unwrap().available, after);
        assert_eq!(
            w.army_professionalism("AAA"),
            if ap == 100000 {
                Money::new(85833, 6)
            } else {
                Money::ZERO
            }
        );
    }
}

#[test]
fn recruitment_ai_uses_real_reserves() {
    use crate::UnitKind::Infantry;
    for enabled in [false, true] {
        let mut w = prepared(200000, 500);
        if enabled {
            w.set_slacken_recruitment("AAA", true).unwrap();
        }
        for m in 1..=2 {
            w.recover_monthly_manpower();
            w.settle_army_drill(GameDate::new(1451, m, 1).unwrap());
        }
        let pool = w.country_manpower("AAA").unwrap();
        assert_eq!(pool.capacity, 1000);
        assert_eq!(pool.available, if enabled { 1000 } else { 666 });
        let budget = w.country_monthly_budget("AAA").unwrap();
        assert_eq!(
            w.ai_regiment("AAA", 1, Infantry, date(), || &budget, true)
                .is_some(),
            enabled
        );
        assert_eq!(
            w.start_recruitment("AAA", 1, Infantry, date()).is_ok(),
            enabled
        );
        assert_eq!(
            w.country_manpower("AAA").unwrap().available,
            if enabled { 0 } else { 666 }
        );
    }
}

#[test]
fn recruitment_fort_age_control_and_empty_denominator() {
    let mut w = world();
    assert_eq!(w.province_fort_level(1), 2);
    assert_eq!(w.maintained_forts("AAA"), (0, 6));
    let fort = |id: &str, level| crate::BuildingDefinition {
        id: id.into(),
        cost: Money::ONE,
        months: 1,
        modifiers: Default::default(),
        local_regiment_cost: Money::ZERO,
        regiment_recruit_speed: Money::ZERO,
        fort_level: level,
        replaces: None,
        constructible: true,
    };
    for (id, level) in [("castle", 2), ("star", 4)] {
        w.buildings.definitions.insert(id.into(), fort(id, level));
    }
    w.buildings.rules.upgrades.insert("star".into(), (2, 5));
    w.provinces
        .get_mut(&1)
        .unwrap()
        .buildings
        .insert("castle".into());
    let r = &mut w.guard_rules_mut().recruitment_rules;
    r.development_per_fort = 50;
    r.tradition = Money::ONE;
    let gain = |w: &World| w.country_flat("AAA", ModifierKey::ArmyTradition);
    assert_eq!(gain(&w), Money::ONE);
    w.country_mut("AAA").unwrap().mil_tech = Some(5);
    assert_eq!(gain(&w), Money::ZERO);
    w.provinces.get_mut(&1).unwrap().buildings = ["star".into()].into();
    assert_eq!(gain(&w), Money::ONE);
    w.provinces.get_mut(&1).unwrap().controller = Some("BBB".into());
    assert_eq!(w.maintained_forts("AAA"), (0, 6));
    assert_eq!(gain(&w), Money::ZERO);
    w.provinces.get_mut(&1).unwrap().controller = Some("AAA".into());
    for id in [1, 3] {
        w.provinces.get_mut(&id).unwrap().development = Development {
            tax: Some(0),
            production: Some(0),
            manpower: Some(0),
        };
    }
    assert_eq!(w.maintained_forts("AAA"), (1, 0));
    assert_eq!(gain(&w), Money::ZERO);
}

#[test]
fn slackening_adds_recovery_once_without_changing_capacity() {
    use crate::{ModifierKey, ModifierValue, policy::economic_tests::*};
    let mut w = with_policy(
        prepared(100000, 0),
        &[(
            ModifierKey::ManpowerRecoverySpeed,
            ModifierValue::Permille(500),
        )],
    );
    set(&mut w, date(), true);
    let original = w.country_manpower("AAA").unwrap();
    w.set_slacken_recruitment("AAA", true).unwrap();
    let active = w.country_manpower("AAA").unwrap();
    assert_eq!(active.capacity, original.capacity);
    assert_eq!(active.available, 0);
    assert_eq!(active.monthly_recovery, 291);
    w.recover_monthly_manpower();
    assert_eq!(w.country_manpower("AAA").unwrap().available, 291);
    set(&mut w, date(), false);
    assert_eq!(w.country_manpower("AAA").unwrap().monthly_recovery, 250);
    w.set_slacken_recruitment("AAA", false).unwrap();
    // 上月 3500 / 12 实收 291，余 8，与本月 1000 一起结算。
    assert_eq!(w.country_manpower("AAA").unwrap().monthly_recovery, 84);
    w.recover_monthly_manpower();
    assert_eq!(w.country_manpower("AAA").unwrap().available, 375);
    assert_eq!(
        w.country_manpower("AAA").unwrap().capacity,
        original.capacity
    );
}
