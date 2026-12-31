// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{Command, NavalRules, SavedGame, Simulation, World};

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5)"]
fn real_city_and_core_rates_replace_the_implicit_base() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let mut paid_tax = Vec::new();
    // Inputs in percentage points. The first row uses the installed stack unchanged.
    for (city, tax, mp, sea, annual_tenths, men, sailors) in [
        (25, 75, 75, 75, 84, 1750, 960),
        (0, 75, 75, 75, 64, 1750, 960),
        (-25, 75, 75, 75, 44, 1750, 960),
        (25, 0, 75, 75, 24, 1750, 960),
        (25, -75, 75, 75, 0, 1750, 960),
        (25, 75, 0, 75, 84, 437, 960),
        (25, 75, -75, 75, 84, 0, 960),
        (25, 75, 75, 0, 84, 1750, 240),
        (25, 75, 75, -75, 84, 1750, 0),
    ] {
        let game = if (city, tax, mp, sea) == (25, 75, 75, 75) {
            opening(&rules.stack).unwrap()
        } else {
            let text = if city != 25 {
                format!("city = {{ local_tax_modifier = {} }}", Money::new(city, 2))
            } else {
                format!(
                    "core = {{ local_manpower_modifier = {} local_sailors_modifier = {} local_tax_modifier = {} }}",
                    Money::new(mp, 2),
                    Money::new(sea, 2),
                    Money::new(tax, 2)
                )
            };
            let (extra, _root) = layer("yield", &[("common/static_modifiers/z_yield.txt", &text)]);
            opening(&ContentStack::from_layers(
                [rules.stack.layers(), &[extra]].concat(),
            ))
            .unwrap()
        };
        let date = game.start_date();
        let mut w = game.into_world();
        assert!(w.port_sea(200).is_some());
        assert_eq!(w.province(200).unwrap().owner.as_deref(), Some("FRA"));
        assert_eq!(
            w.province_annual_tax(183),
            Some(Money::new(annual_tenths, 1))
        );
        assert_eq!(w.province_manpower(183), Some(men));
        assert_eq!(w.province_sailors(200), Some(sailors));
        if mp == 75 && sea == 75 {
            let budget = w.country_monthly_budget("FRA").unwrap();
            let before = w.country("FRA").unwrap().finances.treasury();
            Simulation::new(date).advance_days(&mut w, 20, Some("FRA"));
            let f = &w.country("FRA").unwrap().finances;
            let paid = f.last_settlement().unwrap();
            eprintln!(
                "city {city} core {tax} forecast {} paid {} cash {before} -> {}",
                budget.tax,
                paid.tax,
                f.treasury()
            );
            paid_tax.push(paid.tax);
        }
    }
    assert!(paid_tax.windows(2).all(|pair| pair[0] > pair[1]));
}

#[test]
fn partial_blocks_replace_only_named_shares_and_pay_the_treasury() {
    let (low, _root) = layer(
        "low",
        &[(
            "common/static_modifiers/a_rates.txt",
            "city = { local_tax_modifier = 0.8 local_sailors_modifier = 1 }
       land_province = { local_manpower_modifier = -0.15 }
       core = { local_manpower_modifier = 0.55 local_tax_modifier = 0.4 }
       base_values = { global_tax_modifier = 0.1 }",
        )],
    );
    for (city, tax) in [
        ("local_tax_modifier = 0.35", 96),
        ("local_tax_modifier = 0", 68),
        ("local_tax_modifier = -0.1", 60),
        ("", 88),
    ] {
        let (high, _dir) = layer(
            "high",
            &[(
                "common/static_modifiers/z_rates.txt",
                &format!("city = {{ {city} }} core = {{ }}"),
            )],
        );
        let game = opening(&stack(&[low.clone(), high])).unwrap();
        let date = game.start_date();
        let mut w = game.into_world().with_naval_rules(NavalRules {
            ports: [(3, 5)].into(),
            sailors_per_development: 100,
            recovery_months: 10,
            ..Default::default()
        });
        let expected = Money::new(tax, 1);
        assert_eq!(w.province_annual_tax(3), Some(expected));
        assert_eq!(w.province_manpower(3), Some(900));
        assert_eq!(w.province_sailors(3), Some(1900));
        let budget = w.country_monthly_budget("FRA").unwrap();
        assert_eq!(budget.tax, expected / Money::from(4));
        let cash = w.country("FRA").unwrap().finances.treasury();
        Simulation::new(date).advance_days(&mut w, 20, Some("FRA"));
        let f = &w.country("FRA").unwrap().finances;
        let paid = f.last_settlement().unwrap();
        assert_eq!(paid.tax, budget.tax);
        assert_eq!(f.treasury() - cash, paid.balance());
    }
}

#[test]
fn owner_core_changes_reprice_ports_and_resume_without_refilling() {
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let (rules,_root)=layer("quay",&[
        ("common/static_modifiers/port.txt","city = { local_tax_modifier = 0.25 local_sailors_modifier = 0.25 }
        land_province = { local_manpower_modifier = 0.25 }
        core = { local_sailors_modifier = 0.95 local_tax_modifier = 0.75 local_manpower_modifier = 0.75 }
        non_core = { local_missionary_strength = -0.03 }"),
        ("decisions/quay.txt","country_decisions = {
            lose = { ai_will_do = { factor = 0 } effect = { 3 = { remove_core = FRA } } }
            restore = { ai_will_do = { factor = 0 } effect = { 3 = { add_core = FRA } } }
            transfer = { ai_will_do = { factor = 0 } effect = { 3 = { cede_province = ENG } } }
        }"),
    ]);
    let game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let initial = game.into_world().with_naval_rules(NavalRules {
        ports: [(3, 5)].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ..Default::default()
    });
    let mut w = initial.clone();
    let decision = |id: &str| Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    };
    let frame = || SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let (base, mut cursor) = w.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &w.visibility_for(Some("FRA")),
        frame(),
    );
    let mut shadow = initial.clone();
    shadow
        .apply_authoritative_baseline(&initial, &base)
        .unwrap();
    let yields = |w: &World| {
        (
            w.province_annual_tax(3).unwrap(),
            w.province_manpower(3).unwrap(),
            w.province_sailors(3).unwrap(),
        )
    };
    assert_eq!(yields(&w), (Money::from(8), 1500, 2280));
    assert_eq!(yields(&shadow), yields(&w));
    assert_eq!(w.province_sailors(1), Some(0));
    let strength = w
        .province_modifier_breakdown(3, ModifierKey::GlobalMissionaryStrength)
        .unwrap()
        .permille_total;
    w.take_change_log();
    w.execute(decision("lose"), date).unwrap();
    assert_eq!(yields(&w), (Money::new(5, 1), 93, 118));
    assert_eq!(
        w.province_modifier_breakdown(3, ModifierKey::GlobalMissionaryStrength)
            .unwrap()
            .permille_total,
        strength - 30
    );
    let delta = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
    shadow.apply_authoritative_patch(&initial, &delta).unwrap();
    assert_eq!(yields(&shadow), yields(&w));
    w.execute(decision("restore"), date).unwrap();
    assert_eq!(w.sailors("FRA"), (118, 2280));
    let mut resumed = SavedGame::capture(&w, &Simulation::new(date), "FRA")
        .restore(&initial)
        .unwrap()
        .world;
    assert_eq!(resumed.sailors("FRA"), (118, 2280));
    Simulation::new(date).advance_days(&mut resumed, 20, Some("FRA"));
    assert_eq!(resumed.sailors("FRA"), (346, 2280));
    w.execute(decision("transfer"), date).unwrap();
    assert_eq!(w.sailors("FRA"), (0, 0));
    assert_eq!(w.sailors("ENG"), (0, 118));
}

#[test]
fn completing_a_colony_activates_city_yields_and_recovery_once() {
    let (rules, _root) = layer(
        "coast",
        &[
            (
                "history/provinces/3 - Gale.txt",
                "base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
            ),
            (
                "common/static_modifiers/coast.txt",
                "city = { local_tax_modifier = 0.35 local_sailors_modifier = 0.15 }
            land_province = { local_manpower_modifier = 0.45 }",
            ),
            (
                "decisions/coast.txt",
                "country_decisions = {
            settle = { ai_will_do = { factor = 0 } effect = { 3 = { create_colony = 900 } } }
            finish = { ai_will_do = { factor = 0 } effect = { 3 = { add_colonysize = 100 } } }
        }",
            ),
        ],
    );
    let game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let mut w = game
        .into_world()
        .with_naval_rules(NavalRules {
            ports: [(3, 5)].into(),
            sailors_per_development: 100,
            recovery_months: 10,
            ..Default::default()
        })
        .with_colony_rules(augustus_core::ColonyRules {
            autonomy_milli: 0,
            ..Default::default()
        });
    let decision = |id: &str| Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    };
    w.execute(decision("settle"), date).unwrap();
    assert!(!w.is_city(3));
    assert_eq!(w.province_annual_tax(3), Some(Money::ZERO));
    assert_eq!(w.province_manpower(3), Some(0));
    assert_eq!(w.province_sailors(3), Some(0));
    let old = w.country_manpower("FRA").unwrap();
    w.execute(decision("finish"), date).unwrap();
    assert!(w.is_city(3));
    assert_eq!(w.province_annual_tax(3), Some(Money::new(88, 1)));
    assert_eq!(w.province_manpower(3), Some(1800));
    assert_eq!(w.sailors("FRA"), (0, 1710));
    let new = w.country_manpower("FRA").unwrap();
    assert_eq!(new.available, old.available);
    assert_eq!(new.capacity, old.capacity + 1800);
    assert!(new.monthly_recovery > 0);
    Simulation::new(date).advance_days(&mut w, 20, Some("FRA"));
    assert_eq!(
        w.country_manpower("FRA").unwrap().available,
        old.available + new.monthly_recovery
    );
    assert_eq!(w.sailors("FRA"), (171, 1710));
}

fn district_game() -> OpeningWorld {
    let (layer,_root)=layer("district",&[
    ("map/area.txt","home = { 1 2 } district = { 3 } abroad = { 4 5 6 }"),
    ("history/countries/FRA - Fen.txt","capital = 2 technology_group = belt religion = amber"),
    ("history/provinces/3 - Gale.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 religion = blue trade_goods = reed"),
    ("common/religions/bay.txt","shore = { amber = { icon = 1 } blue = { icon = 2 } }"),
    ("common/institutions/district.txt","press = { history = { is_year = 1400 province_id = 4 } can_embrace = { always = yes } embracement_speed = { modifier = { factor = 12 always = yes } } }"),
    ("common/static_modifiers/district.txt","base_values = { missionaries = 1 global_missionary_strength = 0.1 }
      active_missionary = { local_unrest = 4.5 local_institution_spread = -0.25 }
      in_state = { local_institution_spread = 0.1 }
      colonial_core = { min_local_autonomy = 0 local_manpower_modifier = 0.35 local_missionary_strength = -0.01 }
      territory_core = { min_local_autonomy = 60 local_missionary_strength = -0.03 local_manpower_modifier = 0.55 }
      territory_non_core = { min_local_autonomy = 70 local_missionary_strength = -0.04 }"),
    ("decisions/district.txt","country_decisions = {
        lose = { effect = { 3 = { remove_core = FRA } } }
        cede = { effect = { 3 = { cede_province = ENG } } }
    }"),
 ]);
    opening(&stack(&[layer])).unwrap()
}

#[test]
fn territory_blocks_change_conversion_and_output_without_stacking_state_floors() {
    let game = district_game();
    let date = game.start_date();
    let mut w = game.into_world();
    let strength = |w: &World| w.missionary_strength("FRA", 3).unwrap().0.permille_total;
    let original = strength(&w);
    let growth = |w: &World| w.institution_monthly_growth(3, "press", date);
    let unrest = |w: &World| w.province_unrest(3, date).unwrap();
    let before = unrest(&w);
    assert_eq!(growth(&w), 1100);
    w.execute(
        Command::StartConversion {
            country: "FRA".into(),
            province: 3,
        },
        date,
    )
    .unwrap();
    assert_eq!(unrest(&w), before + Money::new(45, 1));
    assert_eq!(growth(&w), 850);
    let mut active = w.clone();
    Simulation::new(date).advance_days(&mut active, 20, None);
    assert_eq!(active.institutions().progress(3, "press"), 850);
    w.execute(
        Command::CancelConversion {
            country: "FRA".into(),
            province: 3,
        },
        date,
    )
    .unwrap();
    assert_eq!(unrest(&w), before);
    assert_eq!(growth(&w), 1100);
    let change = |w: &mut World, state| {
        let expected = w.quote_area_status("FRA", "district", state, date).unwrap();
        w.execute(
            Command::SetAreaStatus {
                country: "FRA".into(),
                expected,
            },
            date,
        )
        .unwrap();
    };
    change(&mut w, false);
    assert_eq!(growth(&w), 1000);
    assert_eq!(w.province_effective_autonomy_milli(3), Some(60000));
    assert_eq!(w.province_manpower(3), Some(480));
    assert_eq!(strength(&w), original - 30);
    change(&mut w, true);
    assert_eq!(growth(&w), 1100);
    assert_eq!(w.province_effective_autonomy_milli(3), Some(0));
    assert_eq!(w.province_manpower(3), Some(900));
    assert_eq!(strength(&w), original - 10);
    change(&mut w, false);
    w.execute(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "lose".into(),
        },
        date,
    )
    .unwrap();
    assert_eq!(w.province_effective_autonomy_milli(3), Some(70000));
    assert_eq!(w.province_manpower(3), Some(112));
    assert_eq!(strength(&w), original - 40);
}

#[test]
fn state_membership_follows_only_explored_owned_land_across_seat_changes() {
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let game = district_game();
    let date = game.start_date();
    let initial = game.into_world();
    let mut w = initial.clone();
    let frame = || SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let baseline = |w: &World, tag: &str| {
        w.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &w.visibility_for(Some(tag)),
            frame(),
        )
    };
    let (base, mut cursor) = baseline(&w, "FRA");
    assert_eq!(
        base.initial.extensions().unwrap().state_land,
        [(1, Some(true)), (2, Some(true)), (3, Some(true))].into()
    );
    let mut shadow = initial.clone();
    shadow
        .apply_authoritative_baseline(&initial, &base)
        .unwrap();
    assert_eq!(shadow.province_manpower(3), Some(1500));
    let mut hidden = w.visibility_for(Some("FRA"));
    hidden[3] = 0;
    let (restricted, _) =
        w.extract_seat_baseline(SeatSyncTarget::Country("FRA".into()), &hidden, frame());
    assert!(
        !restricted
            .initial
            .extensions()
            .unwrap()
            .state_land
            .contains_key(&3)
    );
    let (observer, _) = w.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &w.visibility_for(Some("FRA")),
        frame(),
    );
    assert!(
        observer
            .initial
            .extensions()
            .is_none_or(|e| e.state_land.is_empty())
    );
    for (state, capacity) in [(false, 480), (true, 900)] {
        w.take_change_log();
        let expected = w.quote_area_status("FRA", "district", state, date).unwrap();
        w.execute(
            Command::SetAreaStatus {
                country: "FRA".into(),
                expected,
            },
            date,
        )
        .unwrap();
        let delta = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
        let e = delta.extensions().unwrap();
        assert_eq!(e.state_land, [(3, state.then_some(true))].into());
        if state {
            assert!(e.core_levels.is_empty());
        }
        shadow.apply_authoritative_patch(&initial, &delta).unwrap();
        assert_eq!(shadow.is_state("FRA", "district"), state);
        assert_eq!(shadow.province_manpower(3), Some(capacity));
    }
    w.take_change_log();
    let ai = SeatFrame {
        date,
        humans: &["ENG"],
        events: &[],
    };
    let loss = w.extract_seat_delta(&mut cursor, ai, w.change_log(), None);
    assert_eq!(
        loss.extensions().unwrap().state_land,
        [(1, None), (2, None), (3, None)].into()
    );
    shadow.apply_authoritative_patch(&initial, &loss).unwrap();
    assert_eq!(shadow.province_manpower(3), Some(480));
    let (reconnected, mut rejoined) = baseline(&w, "FRA");
    shadow
        .apply_authoritative_baseline(&initial, &reconnected)
        .unwrap();
    assert_eq!(shadow.province_manpower(3), Some(900));
    let mut ceded = w.clone();
    ceded
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "cede".into(),
            },
            date,
        )
        .unwrap();
    let loss = ceded.extract_seat_delta(&mut rejoined, frame(), ceded.change_log(), None);
    assert_eq!(loss.extensions().unwrap().state_land, [(3, None)].into());
    shadow.apply_authoritative_patch(&initial, &loss).unwrap();
    assert!(!shadow.is_state("FRA", "district"));
    let (other, _) = baseline(&w, "ENG");
    assert_eq!(
        other.initial.extensions().unwrap().state_land,
        [(4, Some(true)), (5, Some(true)), (6, Some(true))].into()
    );
    shadow
        .apply_authoritative_baseline(&initial, &other)
        .unwrap();
    assert_eq!(shadow.core_grade("FRA", 3), None);
    assert!(!shadow.is_state("FRA", "district"));
    assert!(shadow.is_state("ENG", "abroad"));
    let mut forged = other;
    forged
        .initial
        .extensions_mut()
        .state_land
        .insert(3, Some(true));
    assert!(
        shadow
            .apply_authoritative_baseline(&initial, &forged)
            .is_err()
    );
}

#[test]
fn port_state_and_tax_reprice_spread_and_new_orders_only() {
    let (low,_dir)=layer("sites",&[
        ("map/area.txt","home = { 1 2 } outer = { 3 } abroad = { 4 5 6 }"),
        ("common/static_modifiers/sites.txt","city = { allowed_num_of_buildings = 2 allowed_num_of_manufactories = 1 }
            port = { local_institution_spread = 0.10 }
            in_state = { local_institution_spread = 0.20 }
            in_capital_state = { local_institution_spread = 0.05 local_state_maintenance_modifier = -0.3333 }
            provincial_tax_income = { local_build_time = -0.01 local_institution_spread = 0.02 }"),
        ("common/buildings/sites.txt","manufactory = { cost = 10 time = 12 } hall = { manufactory = { reed } }"),
        ("common/institutions/sites.txt","press = { history = { is_year = 1400 province_id = 4 }
            can_embrace = { always = yes }
            embracement_speed = { modifier = { factor = 12 always = yes } } }"),
        ("decisions/sites.txt","country_decisions = {
            fund = { ai_will_do = { factor = 0 } effect = { add_treasury = 500 } }
            grow = { ai_will_do = { factor = 0 } effect = { 1 = { add_base_tax = 2 } } }
            transfer = { ai_will_do = { factor = 0 } effect = { 1 = { cede_province = ENG } } }
        }")]);
    let (high, _other) = layer(
        "remove",
        &[(
            "common/static_modifiers/z.txt",
            "in_capital_state = { } provincial_tax_income = { local_build_time = 0 }",
        )],
    );
    let game = opening(&stack(std::slice::from_ref(&low))).unwrap();
    let date = game.start_date();
    let mut w = game.into_world().with_naval_rules(NavalRules {
        ports: [(1, 5)].into(),
        ..Default::default()
    });
    let growth = |w: &World, id| w.institution_monthly_growth(id, "press", date);
    let enact = |w: &mut World, name: &str| {
        w.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: name.into(),
            },
            date,
        )
        .unwrap()
    };
    enact(&mut w, "fund");
    assert_eq!(growth(&w, 1), 1510);
    assert_eq!(growth(&w, 2), 1410);
    let quote = w.quote_construction("FRA", 1, "hall", date).unwrap();
    assert_eq!(date.days_until(quote.completes_on), 336);
    w.start_construction("FRA", 1, "hall", date).unwrap();
    enact(&mut w, "grow");
    assert_eq!(growth(&w, 1), 1550);
    let mut ceded = w.clone();
    enact(&mut ceded, "transfer");
    assert_eq!(growth(&ceded, 1), 1300);
    let bill = w.state_maintenance_breakdown("FRA").unwrap();
    for row in &bill.areas["home"].provinces {
        assert_eq!(
            row.capital_province_rate + row.capital_area_rate,
            Money::new(-3333, 4)
        );
    }
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 20, Some("FRA"));
    assert_eq!(w.institutions().progress(1, "press"), 1550);
    let paid = w.state_maintenance_breakdown("FRA").unwrap();
    assert_eq!(paid.last_payment, Some(bill.next_payment));
    assert_eq!(
        paid.annual_remainder,
        (bill.monthly - bill.next_payment) * Money::from(12)
    );
    let saved = SavedGame::capture(&w, &sim, "FRA").restore(&w).unwrap();
    assert_eq!(
        saved.world.state_maintenance_breakdown("FRA").unwrap(),
        paid
    );
    sim.advance_days(&mut w, 315, Some("FRA"));
    assert!(!w.province(1).unwrap().buildings.contains("hall"));
    sim.advance_days(&mut w, 1, Some("FRA"));
    assert!(w.province(1).unwrap().buildings.contains("hall"));
    let mut cleared = opening(&stack(&[low, high])).unwrap().into_world();
    enact(&mut cleared, "fund");
    assert_eq!(growth(&cleared, 1), 1200);
    assert_eq!(
        cleared
            .state_maintenance_breakdown("FRA")
            .unwrap()
            .capital_state,
        Money::ZERO
    );
    assert_eq!(
        date.days_until(
            cleared
                .quote_construction("FRA", 1, "hall", date)
                .unwrap()
                .completes_on
        ),
        365
    );
}
