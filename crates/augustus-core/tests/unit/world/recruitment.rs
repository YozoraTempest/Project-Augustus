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
            w.ai_regiment("AAA", Infantry, date(), || &budget, true)(1).is_some(),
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

#[test]
fn monthly_recovery_matches_owner_forecasts_and_keeps_excess_refunds() {
    use crate::UnitKind::Infantry;
    // 两组有地国家间夹着无地国家和叛军，所有省都实际下单。
    let mut countries = vec![Country::new("MID"), Country::new(REBEL_TAG)];
    let mut provinces = BTreeMap::new();
    let mut rules = common::military_rules();
    rules.infantry_days = 2;
    rules.manpower.per_development = u64::from(rules.manpower.recovery_months);
    let ids = 1..=32;
    for id in ids.clone() {
        let prefix = if id % 2 == 0 { 'A' } else { 'Z' };
        let tag = format!("{prefix}{id:02}");
        let mut country = Country::new(&tag);
        country.capital = Some(id);
        country.finances.refund(rules.infantry_cost);
        countries.push(country);
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.clone());
        p.controller = p.owner.clone();
        p.cores.insert(tag);
        p.development.tax = Some(1);
        p.development.production = Some(1);
        p.development.manpower = Some(id);
        provinces.insert(id, p);
    }
    let world = World::new(countries, provinces, ids.clone(), [], rules, []).unwrap();
    let mut w = source(
        world,
        ModifierKey::ManpowerRecoverySpeed,
        ModifierValue::Permille(500),
    );
    toggle(&mut w, ScopeTarget::Country("Z01".into()), true);
    for id in ids {
        let tag = w.province_owner(id).unwrap().tag().to_owned();
        w.start_recruitment(&tag, id, Infantry, date()).unwrap();
    }
    let before = w.clone();
    w.recover_monthly_manpower();
    for tag in before
        .country_tags()
        .filter(|tag| tag.as_str() != REBEL_TAG)
    {
        let pool = before.country_manpower(tag).unwrap();
        assert_eq!(
            w.country_manpower(tag).unwrap().available,
            pool.available + pool.monthly_recovery,
            "{tag}"
        );
    }
    let order = w.recruitment(1).unwrap().id();
    w.cancel_recruitment("Z01", 1, order, date().checked_add_days(1).unwrap())
        .unwrap();
    let refunded = w.country_manpower("Z01").unwrap();
    assert!(refunded.available > refunded.capacity);
    w.recover_monthly_manpower();
    assert_eq!(w.country_manpower("Z01").unwrap(), refunded);
}

#[test]
fn wartime_quotes_keep_local_prices_and_duration_then_reread_national_cost() {
    use crate::{BuildingDefinition, RecruitmentError, UnitKind::Infantry};
    let mut w = source(
        war(),
        ModifierKey::InfantryCost,
        ModifierValue::Permille(-250),
    );
    w.disband_army("AAA", 1).unwrap();
    let id = "local_discount";
    w.buildings.definitions.insert(
        id.into(),
        BuildingDefinition {
            id: id.into(),
            cost: Money::ZERO,
            months: 1,
            modifiers: Default::default(),
            local_regiment_cost: Money::new(-25, 2),
            regiment_recruit_speed: Money::ONE,
            fort_level: 0,
            replaces: None,
            constructible: true,
        },
    );
    w.provinces.get_mut(&3).unwrap().buildings.insert(id.into());
    let cash = w.recruitment_terms(1, Infantry).0 - Money::new(1, 3);
    w.country_mut("AAA").unwrap().finances.refund(cash);
    assert!(matches!(
        w.quote_recruitment("AAA", 1, Infantry, date()),
        Err(RecruitmentError::InsufficientFunds { .. })
    ));
    let cheap = w.quote_recruitment("AAA", 3, Infantry, date()).unwrap();
    assert!(cheap.cost < cash);
    let choose = |w: &World| {
        let budget = w.forecast_country_monthly_budget("AAA", date()).unwrap();
        [1, 3]
            .into_iter()
            .find_map(w.ai_regiment("AAA", Infantry, date(), || &budget, true))
    };
    let chosen = choose(&w).unwrap();
    assert_eq!(chosen, cheap);
    let men = w.country_manpower("AAA").unwrap().available;
    w.start_quoted_regiment("AAA", &chosen, date()).unwrap();
    assert_eq!(
        w.country("AAA").unwrap().finances.treasury(),
        cash - cheap.cost
    );
    assert_eq!(
        w.country_manpower("AAA").unwrap().available,
        men - cheap.manpower
    );
    let order_id = w.recruitment(3).unwrap().id();
    w.cancel_recruitment("AAA", 3, order_id, date()).unwrap();
    w.provinces.get_mut(&3).unwrap().buildings.remove(id);
    assert!(choose(&w).is_none());
    assert_eq!(w.country("AAA").unwrap().finances.treasury(), cash);
    assert_eq!(w.country_manpower("AAA").unwrap().available, men);

    toggle(&mut w, ScopeTarget::Country("AAA".into()), true);
    let revised = w.quote_recruitment("AAA", 1, Infantry, date()).unwrap();
    assert!(revised.completes_on < cheap.completes_on);
    assert_eq!(choose(&w), Some(revised));
}
