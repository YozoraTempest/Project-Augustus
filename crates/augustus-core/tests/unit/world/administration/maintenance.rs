// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::debug::{DebugCommand, DebugContext, execute_debug};
use crate::script::ProvinceGeography;
use crate::world::trade::test_fixtures::military_rules;
use crate::{
    Command, Country, CultureRules, Development, EconomyRules, GameDate, Province, ProvinceKind,
    SavedGame, Simulation,
};

fn start() -> GameDate {
    GameDate::new(1500, 1, 1).unwrap()
}

fn opening(occupied: bool, rules: StateMaintenanceRules) -> World {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.primary_culture = Some("plain".into());
    a.monarch_power.dip = 100;
    let mut b = Country::new("BBB");
    b.capital = Some(4);
    let mut provinces = BTreeMap::new();
    let mut geography = BTreeMap::new();
    for id in 1..=4 {
        let tag = if id == 4 { "BBB" } else { "AAA" };
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = Some(if occupied && id == 3 { "BBB" } else { tag }.into());
        p.cores.insert(tag.into());
        p.culture = Some(if id == 3 { "hill" } else { "plain" }.into());
        p.development = Development {
            tax: Some(5),
            production: Some(3),
            manpower: Some(2),
        };
        provinces.insert(id, p);
        geography.insert(
            id,
            ProvinceGeography {
                area: Some(if id <= 2 { "home" } else { "cape" }.into()),
                continent: Some(if id <= 2 { "west" } else { "east" }.into()),
                ..Default::default()
            },
        );
    }
    let hall = crate::BuildingDefinition {
        id: "hall".into(),
        cost: Money::ZERO,
        months: 1,
        modifiers: [(
            crate::ModifierKey::LocalTaxModifier,
            crate::ModifierValue::Permille(500),
        )]
        .into(),
        local_regiment_cost: Money::ZERO,
        regiment_recruit_speed: Money::ZERO,
        fort_level: 0,
        replaces: None,
        constructible: true,
    };
    World::new([a, b], provinces, 1..=4, [hall], military_rules(), [])
        .unwrap()
        .with_script_geography(geography)
        .with_culture_groups(
            [
                ("plain".into(), "ridge".into()),
                ("hill".into(), "ridge".into()),
            ]
            .into(),
        )
        .with_culture_rules(CultureRules {
            base_max_accepted_cultures: 1,
            ..Default::default()
        })
        .with_economy_rules(EconomyRules {
            inflation_per_loan: Money::TEN,
            state_maintenance_per_inflation: Some(Money::new(1, 2)),
            default_trade_good_price: Money::from(2),
            ..Default::default()
        })
        .with_opening_states()
        .with_state_maintenance(
            rules,
            100,
            [(1, [99, 0]), (2, [99, 12]), (3, [2, 4]), (4, [5, 4])].into(),
        )
        .unwrap()
}

#[test]
fn national_and_local_maintenance_apply_once_and_with_opposite_signs() {
    use crate::ModifierKey::*;
    use augustus_engine::modifier::ModifierValue::Permille;
    let w = opening(false, StateMaintenanceRules::default());
    let before = w.state_maintenance_breakdown("AAA").unwrap();
    let mut rules = w.economy_rules().clone();
    rules
        .base_modifiers
        .insert(StateMaintenanceModifier, Permille(200));
    let mut w = w.with_economy_rules(rules);
    w.buildings
        .definitions
        .get_mut("hall")
        .unwrap()
        .modifiers
        .insert(LocalStateMaintenanceModifier, Permille(-300));
    w.provinces
        .get_mut(&2)
        .unwrap()
        .buildings
        .insert("hall".into());
    let now = w.state_maintenance_breakdown("AAA").unwrap();
    let home = &now.areas["home"].provinces;
    assert_eq!(home[0].national_rate, Money::new(2, 1));
    assert_eq!(home[1].national_rate, home[0].national_rate);
    assert_eq!(home[0].local_rate, Money::ZERO);
    assert_eq!(home[1].local_rate, Money::new(-3, 1));
    assert!(home[0].monthly > before.areas["home"].provinces[0].monthly);
    assert!(home[1].monthly < before.areas["home"].provinces[1].monthly);
}

#[test]
fn occupied_state_tracks_owner_culture_inflation_and_capital_changes() {
    let mut w = opening(true, StateMaintenanceRules::default());
    let mut free = opening(false, StateMaintenanceRules::default());
    let initial = w.state_maintenance_breakdown("AAA").unwrap();
    assert_eq!(initial, free.state_maintenance_breakdown("AAA").unwrap());
    assert!(
        w.country_monthly_budget("AAA").unwrap().tax
            < free.country_monthly_budget("AAA").unwrap().tax
    );
    assert_eq!(initial.areas["home"].monthly, Money::new(7084, 5));
    let home = &initial.areas["home"].provinces;
    assert_eq!(home[0].capital_province_rate, Money::new(-5, 1));
    assert_eq!(home[1].capital_area_rate, Money::new(-5, 1));
    assert_eq!(
        w.country_monthly_budget("AAA").unwrap().state_maintenance,
        Money::new(176, 3)
    );
    let before_tax = free.province_monthly_tax(1).unwrap();
    free.start_construction("AAA", 1, "hall", start()).unwrap();
    let mut builder = Simulation::new(start());
    builder.advance_days(&mut free, 31, None);
    assert!(free.province_monthly_tax(1).unwrap() > before_tax);
    assert_eq!(
        free.state_maintenance_breakdown("AAA").unwrap().monthly,
        initial.monthly
    );
    free.execute(
        Command::DevelopProvince {
            country: "AAA".into(),
            province: 1,
            kind: crate::DevelopmentKind::Production,
        },
        builder.clock().date(),
    )
    .unwrap();
    assert_eq!(
        free.state_maintenance_breakdown("AAA").unwrap().monthly,
        Money::new(17969, 5)
    );

    let cape = &initial.areas["cape"].provinces[0];
    assert_eq!(cape.culture, Some(CultureStatus::SameGroup));
    assert_eq!(cape.distance_pixels, 5);
    assert_eq!(cape.monthly, Money::new(10535, 5));
    w.execute(
        Command::PromoteCulture {
            country: "AAA".into(),
            culture: "hill".into(),
        },
        start(),
    )
    .unwrap();
    let promoted = w.state_maintenance_breakdown("AAA").unwrap();
    assert_eq!(promoted.areas["cape"].monthly, Money::new(8785, 5));
    w.execute(
        Command::TakeLoan {
            country: "AAA".into(),
        },
        start(),
    )
    .unwrap();
    assert_eq!(
        w.state_maintenance_breakdown("AAA").unwrap().monthly,
        Money::new(174559, 6)
    );
    let other = w.state_maintenance_breakdown("BBB").unwrap();
    let mut sim = Simulation::new(start());
    execute_debug(
        &mut DebugContext::when_enabled(true, &mut w, &mut sim, &mut None, &mut false).unwrap(),
        DebugCommand::OwnProvince {
            province: 1,
            country: Some("BBB".into()),
            with_core: false,
        },
    )
    .unwrap();
    let moved = w.state_maintenance_breakdown("AAA").unwrap();
    assert_eq!(moved.areas["cape"].provinces[0].distance_pixels, 8);
    assert_eq!(moved.areas["home"].monthly, Money::new(385, 4));
    assert_eq!(w.state_maintenance_breakdown("BBB").unwrap(), other);
    let expected = w.quote_area_status("AAA", "cape", false, start()).unwrap();
    w.execute(
        Command::SetAreaStatus {
            country: "AAA".into(),
            expected,
        },
        start(),
    )
    .unwrap();
    assert_eq!(
        w.state_maintenance_breakdown("AAA").unwrap().monthly,
        Money::new(385, 4)
    );
}

#[test]
fn economy_state_bills_conserve_treasury_and_remainder_across_reload() {
    let original = opening(false, StateMaintenanceRules::default());
    let mut w = original.clone();
    let mut control = opening(
        false,
        StateMaintenanceRules {
            development: Money::ZERO,
            ..Default::default()
        },
    );
    let mut sim = Simulation::new(start());
    let mut control_sim = sim.clone();
    let mut resumed = None;
    let mut paid = Money::ZERO;
    for month in 1..=12 {
        let date = sim.clock().date();
        let forecast = w.forecast_country_monthly_budget("AAA", date).unwrap();
        let quote = w.state_maintenance_breakdown("AAA").unwrap();
        assert_eq!(quote.next_payment, forecast.state_maintenance);
        assert_eq!(
            w.country_monthly_budget("AAA").unwrap().state_maintenance,
            forecast.state_maintenance
        );
        let before = w.country("AAA").unwrap().finances.treasury();
        let days = date.days_until(start().checked_add_months(month).unwrap()) as u32;
        sim.advance_days(&mut w, days, None);
        control_sim.advance_days(&mut control, days, None);
        let finances = &w.country("AAA").unwrap().finances;
        let record = finances.last_settlement().unwrap();
        assert_eq!(record.state_maintenance, forecast.state_maintenance);
        assert_eq!(record.balance(), forecast.balance());
        assert_eq!(
            finances.treasury() - before,
            forecast.total_income() - forecast.total_expense()
        );
        let no_fee = &control.country("AAA").unwrap().finances;
        let comparison = no_fee.last_settlement().unwrap();
        assert_eq!(
            (record.tax, record.production),
            (comparison.tax, comparison.production)
        );
        paid += record.state_maintenance;
        assert_eq!(no_fee.treasury() - finances.treasury(), paid);
        assert_eq!(
            paid * Money::from(12) + finances.state_maintenance_remainder(),
            Money::new(211428, 5) * Money::from(month)
        );
        if month == 6 {
            let bytes = serde_json::to_vec(&SavedGame::capture(&w, &sim, "AAA")).unwrap();
            let saved: SavedGame = serde_json::from_slice(&bytes).unwrap();
            resumed = Some(saved.restore(&original).unwrap());
        } else if let Some(game) = &mut resumed {
            game.simulation.advance_days(&mut game.world, days, None);
        }
        if let Some(game) = &resumed {
            assert_eq!(&game.world.country("AAA").unwrap().finances, finances);
            assert_eq!(
                game.world.state_maintenance_breakdown("AAA"),
                w.state_maintenance_breakdown("AAA")
            );
        }
    }
    assert_eq!(paid, Money::new(2114, 3));
    let next = w.state_maintenance_breakdown("AAA").unwrap();
    assert_eq!(next.last_payment, Some(Money::new(176, 3)));
    assert_eq!(next.annual_remainder, Money::new(336, 5));
}

#[test]
fn recruitment_tax_threshold_tracks_negative_flat_tax_and_same_day_control() {
    use crate::world::economy::RecruitBudget;
    let w = opening(false, StateMaintenanceRules::default());
    let mut rules = w.economy_rules().clone();
    rules.all_nations_tax = Some(-Money::from(5));
    let mut w = w.with_economy_rules(rules);
    let budget = |w: &World| w.recruit_budgets(["BBB"])[0].1;
    assert_eq!(budget(&w), RecruitBudget::MaintenanceExceedsTax);
    w.set_province_controller(2, "BBB");
    assert_eq!(budget(&w), RecruitBudget::Available);
    w.set_province_controller(2, "AAA");
    assert_eq!(budget(&w), RecruitBudget::MaintenanceExceedsTax);
}

#[test]
fn occupied_tax_keeps_owner_local_rates_and_controller_income_separate() {
    use crate::{ModifierKey::*, ModifierSource};
    use augustus_engine::modifier::ModifierValue::Permille;
    let mut w = opening(false, StateMaintenanceRules::default());
    let p = w.provinces.get_mut(&2).unwrap();
    p.local_autonomy_milli = 20_000;
    p.buildings.insert("hall".into());
    let mut rules = w.economy_rules().clone();
    rules.all_nations_tax = Some(Money::from(12));
    rules
        .occupied_modifiers
        .insert(LocalTaxModifier, Permille(-400));
    rules
        .occupied_modifiers
        .insert(ProvinceTradePowerModifier, Permille(-350));
    for (tag, key, amount) in [
        ("AAA", LocalTaxModifier, 100),
        ("BBB", GlobalTaxModifier, 300),
    ] {
        rules.opening_modifiers.insert(
            tag.into(),
            vec![(key, ModifierSource::BaseRule, Permille(amount))],
        );
    }
    let mut w = w.with_economy_rules(rules);
    let occupied = |w: &World| {
        let tax_applies = w
            .province_modifier_breakdown(2, LocalTaxModifier)
            .unwrap()
            .entries
            .into_iter()
            .any(|e| e.source == ModifierSource::Occupied);
        assert_eq!(
            w.province_trade_power(2).unwrap().local_permille,
            if tax_applies { -350 } else { 0 }
        );
        tax_applies
    };
    let tax = |w: &World| w.province_annual_tax(2).unwrap();
    w.set_province_controller(2, "BBB");
    assert!(!occupied(&w));
    assert_eq!(tax(&w), Money::new(76, 1));
    w.declare_war("BBB", "AAA", start()).unwrap();
    assert!(occupied(&w));
    // 5 × (1 + .3 + .1 + .5 − .4) × .8
    assert_eq!(tax(&w), Money::from(6));
    let monthly = w.country_monthly_budget("BBB").unwrap();
    assert_eq!(
        monthly.tax,
        (Money::new(65, 1) + Money::from(6 + 12)) / Money::from(12)
    );
    assert_eq!(w.monthly_taxes(["BBB"])[0].1, monthly.tax);
    assert_eq!(
        w.recruit_budgets(["BBB"])[0].1,
        crate::world::economy::RecruitBudget::Available
    );
    assert!(w.recruitment_tax_covers("BBB", monthly.tax, &Default::default()));
    assert!(!w.recruitment_tax_covers("BBB", monthly.tax + Money::new(1, 3), &Default::default()));
    assert_eq!(
        w.projected_monthly_income("BBB"),
        Some(monthly.total_income())
    );
    assert_eq!(
        w.prepare_monthly_budgets().0["BBB"].monthly().tax,
        monthly.tax
    );
    assert!(w.declare_war("BBB", "AAA", start()).is_err());
    assert_eq!(tax(&w), Money::from(6));
    let mut colony = w.clone();
    colony.colonies.active_colonies.insert(
        2,
        crate::ColonyProgress {
            owner: "AAA".into(),
            population: 100,
            started_on: start(),
            native_uprising_cooldown: None,
            trade_good_revealed: false,
        },
    );
    assert!(!occupied(&colony));
    assert_eq!(tax(&colony), Money::ZERO);
    let mut transferred = w.clone();
    transferred.transfer_debug_province(2, "BBB", true, start(), None);
    assert!(!occupied(&transferred));
    w.set_province_controller(2, crate::REBEL_TAG);
    assert!(!occupied(&w));
    assert_eq!(w.province_tax_country(2), None);
    w.provinces.get_mut(&2).unwrap().controller = None;
    assert!(!occupied(&w));
    assert_eq!(w.province_tax_country(2), Some("AAA"));
}

#[test]
fn construction_ai_reserves_six_current_state_bills_after_inflation() {
    let mut w = opening(false, StateMaintenanceRules::default());
    let mut temple = w.buildings.definitions["hall"].clone();
    temple.id = "temple".into();
    temple.cost = Money::from(20);
    w.buildings.definitions.insert(temple.id.clone(), temple);
    let mut rules = w.economy_rules().clone();
    rules
        .fee_per_inflation
        .insert(crate::ModifierKey::BuildCost, 50);
    let mut w = w.with_economy_rules(rules);
    w.country_mut("AAA").unwrap().finances.inflation = Money::TEN;
    let budget = w.country_monthly_budget("AAA").unwrap();
    assert_eq!(budget.state_maintenance, Money::new(193, 3));
    assert_eq!(budget.total_expense(), budget.state_maintenance);
    let threshold = Money::from(30) + budget.state_maintenance * Money::from(6);
    for extra in [Money::ZERO, Money::new(1, 3)] {
        let mut ai = w.clone();
        ai.country_mut("AAA")
            .unwrap()
            .finances
            .refund(threshold + extra);
        ai.direct_peace_ai(&["BBB"], start(), start(), None);
        let paid =
            (1..=3).find_map(|id| ai.province(id)?.construction.as_ref().map(|p| p.paid_cost));
        assert_eq!(paid, (extra > Money::ZERO).then_some(Money::from(30)));
    }
}

#[test]
fn economic_policy_preserves_paid_contracts_and_monthly_remainders() {
    use crate::{ModifierKey::*, policy::economic_tests::*};
    use augustus_engine::modifier::ModifierValue::*;
    let mut w = opening(false, StateMaintenanceRules::default());
    w.buildings.definitions.get_mut("hall").unwrap().cost = Money::from(20);
    let mut rules = w.economy_rules().clone();
    rules.fee_per_inflation.insert(BuildCost, 50);
    let mut w = with_policy(
        w.with_economy_rules(rules),
        &[
            (BuildCost, Permille(-200)),
            (StateMaintenanceModifier, Permille(-250)),
            (InterestRate, Permille(-2)),
            (DevelopmentCost, Permille(-200)),
        ],
    );
    let content = w.clone();
    let a = w.country_mut("AAA").unwrap();
    a.finances.refund(Money::from(200));
    a.finances.inflation = Money::TEN;
    let d = start();
    let kind = crate::DevelopmentKind::Production;
    let price = w.quote_develop_province("AAA", 2, kind).unwrap();
    let fee = w.country_monthly_budget("AAA").unwrap().state_maintenance;
    assert_eq!(
        w.quote_construction("AAA", 1, "hall", d).unwrap().cost,
        Money::from(30)
    );
    set(&mut w, d, true);
    let cost = w.quote_develop_province("AAA", 2, kind).unwrap();
    assert!(cost < price);
    w.develop_province("AAA", 2, kind, d).unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.dip, 100 - cost);
    let gold = |w: &World| w.country("AAA").unwrap().finances.treasury();
    w.start_construction("AAA", 1, "hall", d).unwrap();
    assert_eq!(gold(&w), Money::from(174));
    w.take_loan("AAA", d).unwrap();
    let rate = w.country("AAA").unwrap().finances.loans()[0].annual_interest_permille;
    let mut sim = Simulation::new(d);
    let bytes = serde_json::to_vec(&SavedGame::capture(&w, &sim, "AAA")).unwrap();
    let mut loaded = serde_json::from_slice::<SavedGame>(&bytes)
        .unwrap()
        .restore(&content)
        .unwrap();
    let expected = w
        .forecast_country_monthly_budget("AAA", d)
        .unwrap()
        .state_maintenance;
    assert!(expected < fee);
    sim.advance_days(&mut w, 31, None);
    loaded.simulation.advance_days(&mut loaded.world, 31, None);
    let finances = &w.country("AAA").unwrap().finances;
    assert_eq!(finances, &loaded.world.country("AAA").unwrap().finances);
    assert_eq!(
        finances.last_settlement().unwrap().state_maintenance,
        expected
    );
    let mut w = serde_json::from_slice::<SavedGame>(&bytes)
        .unwrap()
        .restore(&content)
        .unwrap()
        .world;
    assert_eq!(w.monthly_state_maintenance("AAA"), Some(expected));
    set(&mut w, d, false);
    assert!(w.state_maintenance_breakdown("AAA").unwrap().next_payment > expected);
    let refund = w.quote_cancel_construction("AAA", 1, "hall", d).unwrap();
    assert_eq!(refund.money, Money::from(26));
    let before = gold(&w);
    w.cancel_construction("AAA", 1, "hall", 1, refund, d)
        .unwrap();
    assert_eq!(gold(&w), before + Money::from(26));
    w.take_loan("AAA", d).unwrap();
    let loans = w.country("AAA").unwrap().finances.loans();
    assert_eq!(loans[0].annual_interest_permille, rate);
    assert_eq!(loans[1].annual_interest_permille, rate + 2);
    eprintln!("development {price}->{cost}, maintenance {fee}->{expected}, loan {rate}");
}
