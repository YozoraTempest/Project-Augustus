// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn land_cap_changes_forecast_and_actual_loss() {
    for (cap, expected) in [
        (Money::ONE, 60),
        (Money::ZERO, 0),
        (Money::new(15, 1), 90),
        (Money::from(5), 120),
    ] {
        let mut w = world();
        w.land_supply_rules.max_attrition = cap;
        assert_eq!(w.supply_forecast(1, date()).unwrap().loss, expected);
        Simulation::new(date()).advance_days(&mut w, 1, None);
        assert_eq!(w.armies()[&1].strength(), 6000 - u64::from(expected));
    }
}

fn orders() -> World {
    let mut w = war().with_script_geography(
        (1..=4)
            .map(|id| {
                (
                    id,
                    crate::script::ProvinceGeography {
                        area: Some(if id == 4 { "outside" } else { "inland" }.into()),
                        ..Default::default()
                    },
                )
            })
            .collect(),
    );
    let mut catalog = w.script_catalog().clone();
    catalog.enabled_dlcs.insert("Cradle of Civilization".into());
    w = w.with_script_catalog(catalog).with_opening_states();
    w.military_rules.max_army_professionalism = Money::ONE;
    w.install_land_supply_rules(crate::LandSupplyRules {
        scorch_cost: Some(5),
        scorch_months: Some(2),
        scorch_impact: Some(Money::from(10)),
        scorch_speed: Some(-500),
        scorch_monthly: Some(Money::new(25, 2)),
        depot_cost: Some(20),
        depot_months: Some(2),
        depot_supply: Some(500),
        depot_professionalism: Some(Money::new(2, 1)),
        ..Default::default()
    });
    w
}
fn scorch() -> crate::Command {
    crate::Command::ScorchEarth {
        country: "AAA".into(),
        army_id: 1,
        province: 1,
    }
}
fn depot() -> crate::Command {
    crate::Command::BuildSupplyDepot {
        country: "AAA".into(),
        army_id: 1,
        province: 1,
    }
}

#[test]
fn scorched_route_ai_arrival_and_month() {
    use crate::world::movement::Transit;
    let opening = orders();
    let mut w = opening.clone();
    let quote = |w: &World| w.quote_movement("BBB", 2, 1, date()).unwrap().arrives_on();
    let days = |w: &World| {
        w.land_travel_batch(
            "BBB",
            &[(2.into(), Money::ONE)],
            &Default::default(),
            Transit::Diplomatic,
        )[0][&1]
    };
    assert_eq!(days(&w), 30);
    assert_eq!(w.quote_scorch_earth("AAA", 1, 1, date()), Some(5));
    w.execute(scorch(), date()).unwrap();
    assert!(w.execute(scorch(), date()).is_err());
    assert_eq!(w.country("AAA").unwrap().monarch_power.mil, 95);
    assert_eq!(w.province_devastation(1), Some(Money::from(10)));
    assert_eq!(days(&w), 40);
    assert_eq!(w.land_leg_days("AAA", 1, 10, Money::ONE), 10);
    assert_eq!(quote(&w), date().checked_add_days(40).unwrap());
    w.move_army("BBB", 2, 1, date()).unwrap();
    let mut loaded = crate::SavedGame::capture(&w, &Simulation::new(date()), "AAA")
        .restore(&opening)
        .unwrap();
    loaded.simulation.advance_days(&mut loaded.world, 1, None);
    assert_eq!(
        loaded.world.province_devastation(1),
        Some(Money::new(1025, 2))
    );
    loaded
        .world
        .complete_movements(date().checked_add_days(40).unwrap(), None);
    assert_eq!(loaded.world.armies()[&2].province, 1);
    w.set_province_controller(1, "BBB");
    assert_eq!(w.land_leg_days("BBB", 1, 10, Money::ONE), 10);
    assert_eq!(w.land_leg_days("AAA", 1, 10, Money::ONE), 20);
    w.expire_script_modifiers(date().checked_add_months(2).unwrap(), None);
    assert_eq!(w.land_leg_days("AAA", 1, 10, Money::ONE), 10);
}

#[test]
fn depot_scope_cost_capture_restore_and_expiry() {
    let opening = orders();
    let mut w = opening.clone();
    assert_eq!(w.quote_supply_depot("AAA", 1, 1, date()), None);
    w.change_army_professionalism("AAA", Money::new(2, 1));
    assert_eq!(w.quote_supply_depot("AAA", 1, 1, date()), Some(20));
    w.execute(depot(), date()).unwrap();
    assert!(w.execute(depot(), date()).is_err());
    assert_eq!(w.country("AAA").unwrap().monarch_power.mil, 80);
    assert!(w.supplied_by_depot(3, "AAA", None));
    assert!(!w.supplied_by_depot(4, "AAA", None));
    assert!(!w.supplied_by_depot(1, "BBB", None));
    let forecast = |w: &World| w.supply_forecast(1, date()).unwrap();
    assert_eq!((forecast(&w).supply_limit, forecast(&w).loss), (7, 0));
    assert_eq!(w.supply_forecast(2, date()).unwrap().loss, 120);
    let save =
        |w: &World| crate::SavedGame::capture(w, &Simulation::new(date()), "AAA").restore(&opening);
    let mut loaded = save(&w).unwrap();
    loaded.simulation.advance_days(&mut loaded.world, 1, None);
    assert_eq!(loaded.world.armies()[&1].strength(), 6000);
    assert_eq!(loaded.world.armies()[&2].strength(), 5880);
    assert!(!w.supplied_by_depot(1, "AAA", date().checked_add_months(2)));
    let mut bad = w.clone();
    let list = bad.script_state.province_modifiers.get_mut(&1).unwrap();
    list.push(list[0].clone());
    assert!(save(&bad).is_err());
    let mut bad = w.clone();
    bad.script_state.province_modifiers.get_mut(&1).unwrap()[0].expires_on = None;
    assert!(save(&bad).is_err());
    w.set_province_controller(1, "BBB");
    w.set_province_controller(1, "AAA");
    assert_eq!((forecast(&w).supply_limit, forecast(&w).loss), (5, 120));
    assert!(save(&w).is_ok());
}

#[test]
fn order_seats_checkpoint_and_gates() {
    use crate::sync::{SeatFrame, SeatSyncTarget};
    let opening = orders();
    let mut w = opening.clone();
    assert!(w.quote_scorch_earth("BBB", 1, 1, date()).is_none());
    assert!(w.quote_scorch_earth("AAA", 1, 2, date()).is_none());
    w.military.armies.get_mut(&1).unwrap().retreating = true;
    assert!(w.execute(scorch(), date()).is_err());
    w.military.armies.get_mut(&1).unwrap().retreating = false;
    w.change_army_professionalism("AAA", Money::new(2, 1));
    let mut closed = w.clone().with_script_catalog(ScriptCatalog::default());
    assert!(closed.execute(depot(), date()).is_err());
    w.execute(depot(), date()).unwrap();
    w.execute(scorch(), date()).unwrap();
    let host = crate::lockstep::Host::local(&mut w, 1, Some("AAA")).unwrap();
    let (restored, _, _) = host
        .checkpoint(&w, &Simulation::new(date()))
        .unwrap()
        .restore(&opening, 1)
        .unwrap();
    assert!(restored.scorched(1) && restored.supplied_by_depot(3, "AAA", None));
    for (tag, sight, count) in [("AAA", 2, 2), ("BBB", 0, 0), ("BBB", 2, 2)] {
        let (base, _) = w.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &[0, sight, 2, 2, 2],
            SeatFrame {
                date: date(),
                humans: &["AAA", "BBB"],
                events: &[],
            },
        );
        let mut seat = opening.clone();
        seat.apply_authoritative_baseline(&opening, &base).unwrap();
        assert_eq!(
            seat.script_state
                .province_modifiers
                .get(&1)
                .map_or(0, Vec::len),
            count
        );
    }
}

#[test]
fn depot_retag_and_owner_change() {
    let mut opening = orders();
    opening.countries.insert("ZZZ".into(), Country::new("ZZZ"));
    let mut w = opening.clone();
    w.change_army_professionalism("AAA", Money::new(2, 1));
    w.execute(depot(), date()).unwrap();
    w.execute(scorch(), date()).unwrap();
    w.change_tag_atomic("AAA", "ZZZ", date()).unwrap();
    assert!(w.supplied_by_depot(3, "ZZZ", None));
    assert!(!w.supplied_by_depot(3, "AAA", None));
    assert!(w.valid_land_orders(date()));
    w.transfer_debug_province(1, "BBB", true, date(), None);
    assert!(!w.supplied_by_depot(3, "ZZZ", None));
    assert!(w.scorched(1));
    assert_eq!(w.land_leg_days("ZZZ", 1, 10, Money::ONE), 20);
}

#[test]
fn month_boundary_uses_arrival_area_and_expiry() {
    let start = GameDate::new(1450, 12, 22).unwrap();
    for (expiry, loss) in [(false, 0), (true, 120)] {
        let mut w = orders();
        w.change_army_professionalism("AAA", Money::new(2, 1));
        w.land_supply_rules.depot_months = Some(1);
        let built = if expiry {
            GameDate::new(1450, 12, 1).unwrap()
        } else {
            start
        };
        w.execute(depot(), built).unwrap();
        w.move_army("AAA", 1, 3, start).unwrap();
        let f = w.supply_forecast(1, start).unwrap();
        assert_eq!((f.province, f.loss), (3, loss));
        Simulation::new(start).advance_days(&mut w, 10, None);
        assert_eq!(w.armies()[&1].province, 3);
        assert_eq!(w.armies()[&1].strength(), 6000 - u64::from(loss));
        assert_eq!(w.supplied_by_depot(3, "AAA", None), !expiry);
    }
}

#[test]
fn depot_with_winter_climate_and_infrastructure() {
    let mut w = orders();
    let key = ModifierKey::SupplyLimitModifier;
    let rules = &mut w.economy_rules;
    rules.infrastructure = Some(crate::InfrastructureRules {
        development_per_level: 3.try_into().unwrap(),
        adm_cost: 2,
        effects: [(key, ModifierValue::Permille(250))].into(),
    });
    let weather = &mut rules.weather;
    weather.climate.insert(1, "dry".into());
    weather.winter.insert(1, "snow".into());
    weather.winter_window = Some(crate::climate::SeasonWindow {
        start: [1, 1],
        end: [1, 31],
    });
    for name in ["dry", "snow"] {
        weather
            .effects
            .insert(name.into(), [(key, ModifierValue::Permille(-250))].into());
    }
    let forecast = |w: &World| w.supply_forecast(1, date()).unwrap().supply_limit;
    assert_eq!(forecast(&w), 3);
    w.provinces.get_mut(&1).unwrap().infrastructure = Some(crate::Infrastructure {
        levels: 1,
        revision: 1,
    });
    assert_eq!(forecast(&w), 4);
    w.change_army_professionalism("AAA", Money::new(2, 1));
    w.execute(depot(), date()).unwrap();
    assert_eq!(forecast(&w), 6);
    w.provinces.get_mut(&1).unwrap().infrastructure = None;
    assert_eq!(forecast(&w), 5);
    w.set_province_controller(1, "BBB");
    assert_eq!(forecast(&w), 3);
}

#[test]
fn equal_load_different_beneficiaries() {
    let mut w = orders();
    w.change_army_professionalism("AAA", Money::new(2, 1));
    w.execute(depot(), date()).unwrap();
    w.military.armies.get_mut(&2).unwrap().province = 1;
    for id in [1, 2] {
        w.military
            .armies
            .get_mut(&id)
            .unwrap()
            .regiments
            .truncate(3);
    }
    let forecast = |id| w.supply_forecast(id, date()).unwrap();
    assert_eq!((forecast(1).regiment_count, forecast(1).loss), (6, 0));
    assert_eq!((forecast(2).regiment_count, forecast(2).loss), (6, 60));
    w.settle_attrition(date().checked_add_days(1).unwrap());
    assert_eq!(w.armies()[&1].strength(), 3000);
    assert_eq!(w.armies()[&2].strength(), 2940);
}

#[test]
fn policy_depots_recheck_live_permits_and_preserve_paid_stations() {
    use crate::{ModifierKey, ModifierValue, policy::economic_tests::*};
    let mut w = with_policy(
        orders(),
        &[(
            ModifierKey::MayBuildSupplyDepot,
            ModifierValue::Flat(Money::ONE),
        )],
    );
    assert_eq!(w.quote_supply_depot("AAA", 1, 1, date()), None);
    set(&mut w, date(), true);
    assert_eq!(w.quote_supply_depot("AAA", 1, 1, date()), Some(20));
    let mut closed = w.clone();
    let mut catalog = closed.script_catalog().clone();
    catalog.enabled_dlcs.remove("Cradle of Civilization");
    closed = closed.with_script_catalog(catalog);
    assert!(closed.execute(depot(), date()).is_err());
    assert_eq!(closed.country("AAA").unwrap().monarch_power.mil, 100);
    let mut peace = w.clone();
    peace.make_peace("AAA", "BBB", &[], date()).unwrap();
    assert!(peace.execute(scorch(), date()).is_err());
    assert_eq!(peace.quote_supply_depot("AAA", 1, 1, date()), Some(20));
    peace.execute(depot(), date()).unwrap();
    assert_eq!(peace.country("AAA").unwrap().monarch_power.mil, 80);
    let mut stale = w.clone();
    set(&mut stale, date(), false);
    assert!(stale.execute(depot(), date()).is_err());
    assert_eq!(stale.country("AAA").unwrap().monarch_power.mil, 100);
    stale.change_army_professionalism("AAA", Money::new(2, 1));
    assert_eq!(stale.quote_supply_depot("AAA", 1, 1, date()), Some(20));
    w.execute(depot(), date()).unwrap();
    set(&mut w, date(), false);
    assert_eq!(w.country("AAA").unwrap().monarch_power.mil, 80);
    assert!(w.supplied_by_depot(3, "AAA", None));
    assert!(!w.supplied_by_depot(3, "AAA", date().checked_add_months(2)));
}
