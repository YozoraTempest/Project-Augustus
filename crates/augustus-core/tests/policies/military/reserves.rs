// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::revolution::guard::{ConstructionTerms, RegimentClass};

#[test]
fn marine_slots_gate_orders_without_issuing_sailors() {
    let class = RegimentClass::Marine;
    let key = ModifierKey::AllowedMarineFraction;
    let quote = |w: &World| w.quote_regiment("AAA", 1, UnitKind::Infantry, class, opening());
    for (policy, source, slots) in [(0, 0, 0), (10, 0, 1), (10, 15, 2)] {
        let mut w = campaign(&[(
            "allowed_marine_fraction",
            key,
            ModifierValue::Flat(Money::new(policy, 2)),
        )])
        .with_economy_rules(EconomyRules {
            base_modifiers: [(key, ModifierValue::Flat(Money::new(source, 2)))].into(),
            ..Default::default()
        });
        enable_policy_at(&mut w, "service", opening());
        assert!(quote(&w).is_err());
        w.guard_rules_mut().special_construction.insert(
            class.id().into(),
            ConstructionTerms {
                cost: Money::ONE,
                personnel: Money::ONE,
                strength: Money::ONE,
                morale: Money::ONE,
            },
        );
        let quota = |w: &World| w.special_regiment_quota("AAA", class).map_or(0, |q| q.cap);
        assert_eq!(quota(&w), slots);
        if slots == 0 {
            assert!(quote(&w).is_err());
            continue;
        }
        let balance = w.country("AAA").unwrap().finances.treasury();
        let manpower = w.country_manpower("AAA").unwrap().available;
        let q = quote(&w).unwrap();
        w.start_quoted_regiment("AAA", &q, opening()).unwrap();
        assert_eq!(w.sailors("AAA").0, 0);
        assert_eq!(w.country_manpower("AAA").unwrap().available, manpower);
        assert_eq!(w.special_regiment_quota("AAA", class).unwrap().queued, 1);
        assert!(quote(&w).is_err());
        let order = w.recruitment(1).unwrap().id();
        let refund = w.cancel_recruitment("AAA", 1, order, opening()).unwrap();
        assert_eq!(refund.sailors, 1000);
        assert_eq!(w.sailors("AAA").0, 1000);
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), balance);
        w.start_quoted_regiment("AAA", &quote(&w).unwrap(), opening())
            .unwrap();
        cancel_policy_at(&mut w, "service", opening());
        assert_eq!(quota(&w), u64::from(source != 0));
        assert_eq!(w.sailors("AAA").0, 0);
        Simulation::new(opening()).advance_days(&mut w, 1, None);
        assert_eq!(
            w.armies().values().next().unwrap().regiments[0].class,
            class
        );
        eprintln!(
            "marine {source}% + {policy}% slots {slots} -> {}, sailors refunded {}",
            quota(&w),
            refund.sailors
        );
    }
}

#[test]
fn true_faith_bonus_changes_only_matching_province_recovery() {
    let key = ModifierKey::ManpowerInTrueFaithProvinces;
    let run = |faith: &str, rate, other, cancel| {
        let w = configured_campaign(
            &[(
                "manpower_in_true_faith_provinces",
                key,
                ModifierValue::Permille(rate),
            )],
            |rules, _, p| {
                p.religion = Some(faith.into());
                rules.manpower.per_development = 1000;
            },
        );
        let mut cat = w.script_catalog().clone();
        cat.modifiers.insert(
            "parish".into(),
            ModifierDef {
                id: "parish".into(),
                values: [(key, ModifierValue::Permille(other))].into(),
                unsupported_keys: vec![],
                invalid_keys: vec![],
                power_values: vec![],
            },
        );
        let mut w = w
            .with_script_catalog(cat)
            .with_initial_country_modifiers([("AAA".into(), vec![("parish".into(), None)])].into());
        for _ in 0..3 {
            recruit(&mut w, opening());
        }
        let balance = w.country_manpower("AAA").unwrap().available;
        enable_policy_at(&mut w, "service", opening());
        if cancel {
            cancel_policy_at(&mut w, "service", opening());
        }
        let before = w.country_manpower("AAA").unwrap();
        assert_eq!(before.available, balance);
        advance_to_first_month_tick(&mut w, opening());
        let recovered = w.country_manpower("AAA").unwrap().available - balance;
        (before.capacity, recovered)
    };
    let base = run("sun", 0, 0, false);
    let active = run("sun", 150, 0, false);
    let stacked = run("sun", 150, 100, false);
    eprintln!("true faith {base:?} -> {active:?} -> {stacked:?}");
    assert_eq!(base, (12000, 1000));
    assert_eq!(active, (12300, 1025));
    assert_eq!(stacked, (12500, 1041));
    assert_eq!(run("sun", 150, 100, true), run("sun", 0, 100, false));
    assert_eq!(run("moon", 150, 100, false), base);
}
