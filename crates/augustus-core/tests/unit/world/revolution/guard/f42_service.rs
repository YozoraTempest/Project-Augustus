// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{Country, Province, ProvinceKind, RecruitmentError, UnitKind::Infantry};
mod fixtures {
    #![allow(dead_code)]
    use crate as augustus_core;
    include!("../../../../common/mod.rs");
}
const TAG: &str = "AAA";
fn day(n: u8) -> GameDate {
    GameDate::new(1500, 1, n).unwrap()
}
fn world() -> World {
    let mut country = Country::new(TAG);
    country.finances.refund(Money::from(500));
    let mut other = Country::new("BBB");
    other.finances.refund(Money::from(500));
    let provinces = (1..=3)
        .map(|id| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(if id == 3 { "BBB" } else { TAG }.into());
            p.controller = p.owner.clone();
            p.development = crate::Development {
                tax: Some(12),
                production: Some(1),
                manpower: Some(1),
            };
            (id, p)
        })
        .collect();
    let mut rules = fixtures::military_rules();
    rules.manpower.base_capacity = 10_000;
    rules.base_land_forcelimit = Money::from(2);
    rules.infantry_cost = Money::from(12);
    rules.land_maintenance_factor = Money::new(25, 2);
    rules.extra_land_reinforce_cost = Money::from(2);
    rules.monthly_reinforce = Money::new(1, 1);
    rules.land_forcelimit_extra_cost_factor = Money::TWO;
    let mut w = World::new(
        [country, other],
        provinces,
        1..=3,
        [],
        rules,
        [crate::LandConnection {
            from: 1,
            to: 2,
            distance: 120,
        }],
    )
    .unwrap();
    *w.guard_rules_mut() = GuardRules {
        emperor: true,
        cradle: true,
        allowed: vec![Infantry],
        max_ratio: Money::ONE,
        initial_strength: 1000,
        recruitment: Money::TWO,
        maintenance: Money::from(3),
        reinforcement: Money::from(4),
        yearly_gain: 10_000,
        yearly_decay: 1000,
        morale_factor: Money::new(5, 1),
        movement: Money::new(2, 1),
        annual_ppm: 10_000,
        guard_gain: 1000,
        guard_decay: -500,
        guard_received: [-100, -100],
        drill_budget: Money::new(5, 1),
        ..Default::default()
    };
    w.reconcile_guard_country(
        TAG,
        GuardCountry {
            eligible: true,
            fraction: Money::new(5, 1),
            ..Default::default()
        },
        day(1),
    );
    w
}
fn recruit(w: &mut World) {
    let q = w.quote_guard_recruitment(TAG, 1, Infantry, day(1)).unwrap();
    w.start_quoted_regiment(TAG, &q, day(1)).unwrap();
    w.complete_recruitments(day(2), None);
}
fn train(w: &mut World) {
    assert!(w.quote_army_drill(TAG, 1, true, day(2)).is_none());
    w.create_general(TAG, 0);
    w.assign_general(TAG, 1, Some(1)).unwrap();
    let expected = w.quote_army_drill(TAG, 1, true, day(2)).unwrap();
    w.set_army_drill(TAG, 1, true, expected, day(2)).unwrap();
    for month in 1..=12 {
        let date = GameDate::new(1501, month, 1).unwrap();
        w.settle_army_drill(date);
        w.settle_army_drill(date);
    }
}

#[test]
fn military_competing_orders_and_failed_raised_hook_preserve_the_reservation() {
    let mut w = world();
    let a = w.quote_guard_recruitment(TAG, 1, Infantry, day(1)).unwrap();
    let b = w.quote_guard_recruitment(TAG, 2, Infantry, day(1)).unwrap();
    assert_eq!(a.cost, Money::from(24));
    w.start_quoted_regiment(TAG, &a, day(1)).unwrap();
    assert_eq!(
        w.start_quoted_regiment(TAG, &b, day(1)),
        Err(RecruitmentError::GuardFull)
    );
    w.guard_rules_mut().raised = Some(|candidate, _, order, _| {
        assert_eq!(candidate.guard_quota(&order.country).serving, 1);
        candidate.disband_army(TAG, 1).unwrap();
        false
    });
    w.complete_recruitments(day(2), None);
    assert_eq!(
        w.guard_quota(TAG),
        Quota {
            cap: 1,
            queued: 1,
            serving: 0
        }
    );
    assert!(w.army_rows().is_empty());
    w.guard_rules_mut().raised = None;
    w.complete_recruitments(day(3), None);
    assert_eq!(
        w.guard_quota(TAG),
        Quota {
            cap: 1,
            queued: 0,
            serving: 1
        }
    );
}

#[test]
fn military_paid_refunds_follow_final_eligibility_and_control() {
    let mut w = world();
    let mut country = w.guard_country(TAG);
    country.manpower = Money::new(-2, 1);
    w.reconcile_guard_country(TAG, country.clone(), day(1));
    let q = w.quote_guard_recruitment(TAG, 1, Infantry, day(1)).unwrap();
    assert_eq!(q.manpower, 800);
    w.start_quoted_regiment(TAG, &q, day(1)).unwrap();
    country.fraction = Money::ZERO;
    country.manpower = Money::ZERO;
    w.guard_rules_mut().recruitment = Money::from(5);
    w.reconcile_guard_country(TAG, country.clone(), day(1));
    assert_eq!(w.guard_quota(TAG).queued, 1);
    let mut lost = w.clone();
    country.eligible = false;
    lost.reconcile_guard_country(TAG, country, day(1));
    let mut occupied = w.clone();
    occupied.set_province_controller(1, "BBB");
    occupied.cancel_uncontrolled_recruitment(1, "BBB", day(1));
    w.cancel_recruitment(TAG, 1, 1, day(1)).unwrap();
    for state in [w, lost, occupied] {
        assert_eq!(state.guard_quota(TAG).queued, 0);
        assert_eq!(state.country_manpower(TAG).unwrap().available, 10_000);
        assert_eq!(
            state.country(TAG).unwrap().finances.treasury(),
            Money::from(500)
        );
    }
}

#[test]
fn military_organization_and_transport_stop_training_without_losing_drill() {
    let mut w = world();
    recruit(&mut w);
    w.start_recruitment(TAG, 1, Infantry, day(2)).unwrap();
    w.complete_recruitments(day(3), None);
    train(&mut w);
    let rows = &w.army_rows()[&1].regiments;
    assert_eq!(
        (rows[0].drill_milli(), rows[1].drill_milli()),
        (20_000, 10_000)
    );
    assert_eq!(w.army_professionalism(TAG), Money::new(1, 2));
    assert_eq!(w.army_march_speed(&w.army_rows()[&1]), Money::new(103, 2));
    let mut moving = w.clone();
    moving.move_army(TAG, 1, 2, day(4)).unwrap();
    assert!(!moving.army_drill(1).drilling());
    let mut detached = w.clone();
    detached.assign_general(TAG, 1, None).unwrap();
    assert!(!detached.army_drill(1).drilling());
    let split = w.split_army(TAG, 1, 1).unwrap();
    assert!(!w.army_drill(1).drilling());
    w.merge_armies(TAG, 1, &[split]).unwrap();
    let (_, right, _) = w.reorganize_army(TAG, 1, 0, &[1]).unwrap();
    assert_eq!(w.army_rows()[&right].regiments[0].drill_milli(), 20_000);
    w.assign_general(TAG, 1, None).unwrap();
    w.assign_general(TAG, right, Some(1)).unwrap();
    w.set_army_drill(TAG, right, true, ArmyDrill::default(), day(4))
        .unwrap();
    let mut naval = crate::NavalRules::default();
    naval.ports.insert(1, 4);
    naval.ships.insert(
        "boat".into(),
        crate::ShipDefinition {
            id: "boat".into(),
            kind: crate::ShipKind::Transport,
            dip_tech: 0,
            cost: Money::ONE,
            days: 1,
            sailors: 1,
            speed: Money::ONE,
            annual_maintenance: Money::ZERO,
            hull: 1,
            cannons: 0,
            trade_power: Money::ZERO,
        },
    );
    w = w.with_naval_rules(naval);
    w.naval.fleets.insert(
        1,
        crate::Fleet {
            flagships: Default::default(),
            country: TAG.into(),
            admiral: None,
            explorer: false,
            province: 1,
            ships: BTreeMap::from([(1, "boat".into())]),
            mission: None,
            movement: None,
            condition: Default::default(),
            retreating: false,
        },
    );
    let upkeep = w.projected_army_maintenance(TAG, None, None);
    w.embark_army(TAG, 1, right).unwrap();
    assert!(!w.army_drill(right).drilling());
    assert_eq!(w.guard_quota(TAG).serving, 1);
    assert_eq!(w.projected_army_maintenance(TAG, None, None), upkeep);
    let saved = w.capture_guard();
    w.restore_guard(saved.clone(), GameDate::new(1502, 1, 1).unwrap())
        .unwrap();
    assert_eq!(w.capture_guard(), saved);
    w.land_army(TAG, 1, right, 1, day(5), None).unwrap();
    assert_eq!(w.army_rows()[&right].regiments[0].drill_milli(), 20_000);
    assert!(!w.army_drill(right).drilling());
}

#[test]
fn economy_drilling_and_reinforcement_charge_different_tracks() {
    let mut w = world();
    recruit(&mut w);
    w.set_army_maintenance(TAG, 0).unwrap();
    assert_eq!(
        w.country_monthly_budget(TAG).unwrap().army_maintenance,
        Money::new(375, 3)
    );
    train(&mut w);
    assert_eq!(
        w.country_monthly_budget(TAG).unwrap().army_maintenance,
        Money::new(75, 2)
    );
    w.set_army_maintenance(TAG, 1000).unwrap();
    w.military.armies.get_mut(&1).unwrap().regiments[0].strength = 900;
    let before = w.country(TAG).unwrap().finances.treasury();
    let predicted = w.army_reinforcement(1, day(3)).unwrap();
    w.reinforce_armies();
    assert_eq!((predicted.men, predicted.cost), (100, Money::new(24, 1)));
    assert_eq!(
        before - w.country(TAG).unwrap().finances.treasury(),
        predicted.cost
    );
    assert_eq!(w.army_rows()[&1].regiments[0].drill_milli(), 18_000);
    assert_eq!(w.guard_quota(TAG).serving, 1);
}

#[test]
fn combat_guard_changes_real_losses_only_on_receiving_side() {
    let mut w = world();
    recruit(&mut w);
    w.start_recruitment("BBB", 3, Infantry, day(1)).unwrap();
    w.complete_recruitments(day(2), None);
    w.military.armies.get_mut(&2).unwrap().province = 1;
    w.war_state.insert(crate::War::new(
        1,
        "BBB",
        TAG,
        day(2),
        crate::CasusBelli::NoCb,
    ));
    let mut ordinary = w.clone();
    ordinary.military.armies.get_mut(&1).unwrap().regiments[0].class = RegimentClass::Regular;
    for state in [&mut w, &mut ordinary] {
        state.engage_province(1, day(3), 2, None, None);
        state.resolve_battles(day(3), None);
    }
    assert!(w.army_rows()[&1].strength() > ordinary.army_rows()[&1].strength());
    assert_eq!(
        w.army_rows()[&1].regiments[0].morale,
        ordinary.army_rows()[&1].regiments[0].morale
    );
    assert!(w.army_rows()[&2].strength() < 1000);
    assert_eq!(
        w.army_rows()[&2].strength(),
        ordinary.army_rows()[&2].strength()
    );
}

#[test]
fn ai_guard_quotes_keep_local_queue_tails_and_expire_when_another_province_orders() {
    let mut w = world();
    w.start_recruitment(TAG, 1, Infantry, day(1)).unwrap();
    let mut budget = w.country_monthly_budget(TAG).unwrap();
    budget.tax = Money::from(50);
    let (queued, immediate) = {
        let mut choose = w.ai_regiment(TAG, Infantry, day(1), || &budget, false);
        let queued = choose(1).unwrap();
        assert!(choose(3).is_none());
        (queued, choose(2).unwrap())
    };
    assert_eq!(
        queued,
        w.quote_guard_recruitment(TAG, 1, Infantry, day(1)).unwrap()
    );
    assert_eq!(
        immediate,
        w.quote_guard_recruitment(TAG, 2, Infantry, day(1)).unwrap()
    );
    assert!(queued.completes_on > immediate.completes_on);
    w.start_quoted_regiment(TAG, &immediate, day(1)).unwrap();
    let cash = w.countries[TAG].finances.treasury();
    assert_eq!(
        w.start_quoted_regiment(TAG, &queued, day(1)),
        Err(RecruitmentError::GuardFull)
    );
    assert_eq!(w.countries[TAG].finances.treasury(), cash);
    assert_eq!(
        w.ai_regiment(TAG, Infantry, day(1), || &budget, false)(1).unwrap(),
        w.quote_recruitment(TAG, 1, Infantry, day(1)).unwrap()
    );
}

#[test]
fn wartime_cash_covers_full_reinforcement_and_reprices_after_cancellation() {
    use crate::world::economy::RecruitBudget;
    let mut w = world();
    recruit(&mut w);
    w.military.armies.get_mut(&1).unwrap().regiments[0].strength = 900;
    // 现役卫队月费为 0.75025，结算时只扣 0.750，新增军费必须与后者相减。
    w.guard_rules_mut().maintenance = Money::new(3001, 3);
    // 原场景两个非首都省的实收不足。让驻军省成为首都，先满足战时税收条件。
    assert_eq!(
        w.recruit_budgets([TAG])[0].1,
        RecruitBudget::MaintenanceExceedsTax
    );
    w.country_mut(TAG).unwrap().capital = Some(1);
    assert_eq!(w.recruit_budgets([TAG])[0].1, RecruitBudget::Available);
    let date = day(3);
    let order = w.quote_recruitment(TAG, 2, Infantry, date).unwrap();
    let monthly = w.projected_army_maintenance(TAG, Some((Infantry, RegimentClass::Regular)), None);
    let forecast = w.forecast_country_monthly_budget(TAG, date).unwrap();
    let extra = monthly - forecast.army_maintenance;
    assert!(forecast.balance() < extra);
    assert_eq!(forecast.army_reinforcement, Money::new(24, 1));
    let cash = order.cost + extra * Money::from(12) + forecast.army_reinforcement;
    let finances = &mut w.country_mut(TAG).unwrap().finances;
    let step = Money::new(1, 3);
    finances.spend(finances.treasury() - cash + step);
    let short = w.forecast_country_monthly_budget(TAG, date).unwrap();
    assert!(w.ai_regiment(TAG, Infantry, date, || &short, true)(2).is_none());
    w.country_mut(TAG).unwrap().finances.refund(step);
    let men = w.country_manpower(TAG).unwrap().available;
    let chosen = w.ai_regiment(
        TAG,
        Infantry,
        date,
        || panic!("cash covers the entire bill"),
        true,
    )(2)
    .unwrap();
    assert_eq!(chosen, order);
    w.start_quoted_regiment(TAG, &chosen, date).unwrap();
    assert_eq!(w.countries[TAG].finances.treasury(), cash - order.cost);
    assert_eq!(
        w.country_manpower(TAG).unwrap().available,
        men - order.manpower
    );
    assert_eq!(w.recruit_budgets([TAG])[0].1, RecruitBudget::Pending);
    let id = w.recruitment(2).unwrap().id();
    w.cancel_recruitment(TAG, 2, id, date).unwrap();
    assert_eq!(w.countries[TAG].finances.treasury(), cash);
    assert_eq!(w.country_manpower(TAG).unwrap().available, men);
    assert_eq!(w.recruit_budgets([TAG])[0].1, RecruitBudget::Available);
    w.guard_rules_mut().reinforcement = Money::from(5);
    let revised = w.forecast_country_monthly_budget(TAG, date).unwrap();
    assert!(revised.army_reinforcement > forecast.army_reinforcement);
    assert!(w.ai_regiment(TAG, Infantry, date, || &revised, true)(2).is_none());
    // 超出现金条件时仍可由月收支通过，不能按上界直接拒绝。
    let surplus = w.forecast_with_trade(TAG, date, Money::from(10));
    assert!(surplus.balance() >= extra);
    assert_eq!(
        w.ai_regiment(TAG, Infantry, date, || &surplus, true)(2),
        Some(order)
    );
}

#[test]
fn f42_ai_reserves_all_queued_upkeep_and_falls_back_to_regular() {
    let mut w = world();
    assert!(
        w.ai_regiment(
            TAG,
            Infantry,
            day(1),
            || panic!("foreign province has no quote"),
            true
        )(3)
        .is_none()
    );
    let mut budget = w.country_monthly_budget(TAG).unwrap();
    budget.tax = Money::from(5);
    assert_eq!(
        w.ai_regiment(TAG, Infantry, day(1), || &budget, false)(2)
            .unwrap()
            .class,
        RegimentClass::RevolutionaryGuard
    );
    w.start_recruitment(TAG, 1, Infantry, day(1)).unwrap();
    budget.tax = Money::new(8, 1);
    assert_eq!(
        w.ai_regiment(TAG, Infantry, day(1), || &budget, false)(2)
            .unwrap()
            .class,
        RegimentClass::Regular
    );
    budget.tax = Money::new(4, 1);
    assert!(w.ai_regiment(TAG, Infantry, day(1), || &budget, false)(2).is_none());
}

#[test]
fn inflation_changes_guard_affordability_and_preserves_paid_refunds() {
    let w = world();
    let mut rules = w.economy_rules().clone();
    rules
        .unit_cost_per_inflation
        .insert(crate::ModifierKey::InfantryCost, 10);
    let mut w = w.with_economy_rules(rules);
    w.country_mut(TAG).unwrap().finances.spend(Money::from(473));
    let mut budget = w.country_monthly_budget(TAG).unwrap();
    budget.tax = Money::from(5);
    let choose = |w: &World| w.ai_regiment(TAG, Infantry, day(1), || &budget, false)(2).unwrap();
    let guard = choose(&w);
    assert_eq!(guard.class, RegimentClass::RevolutionaryGuard);
    assert_eq!(guard.cost, Money::from(24));
    let maintenance = w.projected_army_maintenance(TAG, Some((Infantry, guard.class)), None);
    w.country_mut(TAG).unwrap().finances.inflation = Money::TEN;
    assert_eq!(
        w.projected_army_maintenance(TAG, Some((Infantry, guard.class)), None),
        maintenance
    );
    assert_eq!(
        w.start_quoted_regiment(TAG, &guard, day(1)),
        Err(RecruitmentError::StaleQuote)
    );
    assert_eq!(w.guard_quota(TAG).queued, 0);
    let regular = choose(&w);
    assert_eq!(regular.class, RegimentClass::Regular);
    assert_eq!(regular.cost, Money::new(132, 1));
    let fresh = w.quote_guard_recruitment(TAG, 2, Infantry, day(1)).unwrap();
    assert_eq!(fresh.cost, Money::new(264, 1));
    assert_eq!(w.guard_recruitment_terms(TAG, 0, Infantry).0, fresh.cost);
    assert_eq!(w.national_recruitment_cost(TAG, Infantry), regular.cost);
    w.start_quoted_regiment(TAG, &fresh, day(1)).unwrap();
    assert_eq!(
        w.country(TAG).unwrap().finances.treasury(),
        Money::new(6, 1)
    );
    w.country_mut(TAG).unwrap().finances.inflation = Money::ZERO;
    w.cancel_recruitment(TAG, 2, 1, day(1)).unwrap();
    assert_eq!(w.country(TAG).unwrap().finances.treasury(), Money::from(27));
}

#[test]
fn exhaustion_reprices_guard_dates_for_ai_without_spending_a_stale_quote() {
    let w = world();
    let mut rules = w.economy_rules().clone();
    rules
        .war_exhaustion_permille
        .insert(crate::ModifierKey::GlobalRegimentRecruitSpeed, 100);
    let mut w = w.with_economy_rules(rules);
    let mut budget = w.country_monthly_budget(TAG).unwrap();
    budget.tax = Money::from(5);
    let choose = |w: &World| w.ai_regiment(TAG, Infantry, day(1), || &budget, false)(2).unwrap();
    let old = choose(&w);
    assert_eq!(old.class, RegimentClass::RevolutionaryGuard);
    w.country_mut(TAG).unwrap().war_exhaustion_milli = 5000;
    assert_eq!(
        w.start_quoted_regiment(TAG, &old, day(1)),
        Err(RecruitmentError::StaleQuote)
    );
    assert_eq!(w.guard_quota(TAG).queued, 0);
    let fresh = choose(&w);
    assert_eq!(fresh.class, old.class);
    assert_eq!(fresh.cost, old.cost);
    assert!(fresh.completes_on > old.completes_on);
    assert_eq!(
        fresh.completes_on,
        w.quote_recruitment(TAG, 2, Infantry, day(1))
            .unwrap()
            .completes_on
    );
    w.start_quoted_regiment(TAG, &fresh, day(1)).unwrap();
    w.country_mut(TAG).unwrap().war_exhaustion_milli = 0;
    assert_eq!(w.recruitment(2).unwrap().completes_on, fresh.completes_on);
    assert_eq!(
        w.cancel_recruitment(TAG, 2, 1, day(1)).unwrap().cost,
        old.cost
    );
    assert_eq!(
        w.country(TAG).unwrap().finances.treasury(),
        Money::from(500)
    );
}

#[test]
fn special_regiment_quota_reserves_once_refunds_and_never_inherits_guard_costs() {
    use crate::{EconomyRules, ModifierKey::*, ModifierValue};
    let mut w = world().with_culture_groups([("island".into(), "japanese_g".into())].into());
    for id in [1, 2] {
        w.provinces.get_mut(&id).unwrap().culture = Some("island".into());
    }
    let mut catalog = w.script_catalog().clone();
    catalog.enabled_dlcs.insert("Domination".into());
    catalog
        .culture_permits
        .insert("island".into(), [LocalHasSamurai].into());
    catalog.political_rates.insert(
        "army_tradition".into(),
        [("allowed_samurai_fraction".into(), Money::ONE)].into(),
    );
    catalog.political_rates.insert(
        "high_army_professionalism".into(),
        [("allowed_samurai_fraction".into(), Money::ONE)].into(),
    );
    w = w.with_script_catalog(catalog);
    w.guard_rules_mut().special_construction.insert(
        "samurai".into(),
        ConstructionTerms {
            cost: Money::ONE,
            personnel: Money::ONE,
            strength: Money::ONE,
            morale: Money::new(1, 1),
        },
    );
    let class = RegimentClass::Samurai;
    assert!(w.special_regiment_quota(TAG, class).is_none());
    w = w.with_economy_rules(EconomyRules {
        base_modifiers: [(HasSamurai, ModifierValue::Flat(Money::ONE))].into(),
        ..Default::default()
    });
    assert_eq!(w.special_regiment_quota(TAG, class).unwrap().free(), 0);
    w.change_tradition(
        TAG,
        crate::tradition::Branch::Army,
        50_000_000,
        crate::tradition::TraditionSource::Script,
        day(1),
    )
    .unwrap();
    let mut ai = w.clone();
    ai.guard_rules_mut().emperor = false;
    let mut budget = ai.country_monthly_budget(TAG).unwrap();
    budget.tax = Money::from(5);
    let choice = |w: &World| w.ai_regiment(TAG, Infantry, day(1), || &budget, false)(2).unwrap();
    let first = choice(&ai);
    assert_eq!(first.class, class);
    ai.start_quoted_regiment(TAG, &first, day(1)).unwrap();
    assert_eq!(choice(&ai).class, RegimentClass::Regular);
    assert!(ai.change_army_professionalism(TAG, Money::new(5, 1)));
    assert_eq!(ai.special_regiment_quota(TAG, class).unwrap().free(), 1);
    assert_eq!(choice(&ai).class, class);
    ai.change_tradition(
        TAG,
        crate::tradition::Branch::Army,
        -50_000_000,
        crate::tradition::TraditionSource::Script,
        day(1),
    )
    .unwrap();
    ai.change_army_professionalism(TAG, -Money::ONE);
    ai.complete_recruitments(day(2), None);
    let excess = ai.special_regiment_quota(TAG, class).unwrap();
    assert_eq!((excess.cap, excess.serving, excess.free()), (0, 1, 0));
    let a = w.quote_regiment(TAG, 1, Infantry, class, day(1)).unwrap();
    let b = w.quote_regiment(TAG, 2, Infantry, class, day(1)).unwrap();
    assert_eq!(a.cost, Money::from(12));
    w.start_quoted_regiment(TAG, &a, day(1)).unwrap();
    let cash = w.country(TAG).unwrap().finances.treasury();
    assert_eq!(
        w.start_quoted_regiment(TAG, &b, day(1)),
        Err(RecruitmentError::GuardFull)
    );
    assert_eq!(w.country(TAG).unwrap().finances.treasury(), cash);
    let saved = w.capture_guard();
    w.restore_guard(saved, day(1)).unwrap();
    assert_eq!(w.special_regiment_quota(TAG, class).unwrap().queued, 1);
    let refund = w.cancel_recruitment(TAG, 1, 1, day(1)).unwrap();
    assert_eq!(refund.cost, a.cost);
    assert_eq!(w.country(TAG).unwrap().finances.treasury(), cash + a.cost);
    assert_eq!(w.special_regiment_quota(TAG, class).unwrap().free(), 1);
    w.start_quoted_regiment(TAG, &b, day(1)).unwrap();
    w.complete_recruitments(day(2), None);
    assert_eq!(w.special_regiment_quota(TAG, class).unwrap().serving, 1);
    assert_eq!(w.guard_quota(TAG).serving, 0);
}
#[path = "f42_service/unit_effects.rs"]
mod unit_effects;
