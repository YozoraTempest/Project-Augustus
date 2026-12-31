// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::mercenaries::{Rules, Template};

fn employer(key: ModifierKey, rate: i64, other: i64) -> World {
    let name = match key {
        ModifierKey::MercenaryCost => "mercenary_cost",
        ModifierKey::MercMaintenanceModifier => "merc_maintenance_modifier",
        ModifierKey::MercenaryManpower => "mercenary_manpower",
        _ => unreachable!(),
    };
    let world = configured_campaign(
        &[(name, key, ModifierValue::Permille(rate))],
        |rules, _, _| rules.supply_base = 100,
    );
    let mut catalog = world.script_catalog().clone();
    catalog.mercenaries.rules = Rules {
        local: Money::from(10),
        time: Money::ONE,
        reserve: Money::TWO,
        months: Money::from(12),
        recovery: Money::from(12),
        hired: Money::TWO,
        morale: Money::ONE,
        ..Default::default()
    };
    catalog.mercenaries.templates.insert(
        "lancers".into(),
        Template {
            min_size: 2,
            max_size: 2,
            cost_modifier: Money::ONE,
            ..Default::default()
        },
    );
    world
        .with_script_catalog(catalog)
        .with_economy_rules(EconomyRules {
            base_modifiers: [(key, ModifierValue::Permille(other))].into(),
            ..Default::default()
        })
}

fn cash(w: &World) -> Money {
    w.country("AAA").unwrap().finances.treasury()
}

fn sign(w: &mut World, now: GameDate) -> u32 {
    let q = w.quote_mercenary("AAA", "lancers", 1, now).unwrap();
    w.hire_mercenary("AAA", &q, now).unwrap()
}

#[test]
fn hire_and_maintenance_have_distinct_settlement_dates() {
    use ModifierKey::*;
    for (key, rate) in [(MercenaryCost, -330), (MercMaintenanceModifier, -200)] {
        let run = |value, other, cancel| {
            let mut w = employer(key, value, other);
            let stale = w.quote_mercenary("AAA", "lancers", 1, opening()).unwrap();
            let initial = cash(&w);
            enable_policy_at(&mut w, "service", opening());
            if value != 0 {
                assert!(w.hire_mercenary("AAA", &stale, opening()).is_err());
                assert_eq!(cash(&w), initial);
            }
            let id = sign(&mut w, opening());
            let paid = initial - cash(&w);
            let contract = w.capture_mercenaries().contracts[&id].clone();
            if cancel {
                cancel_policy_at(&mut w, "service", opening());
            }
            // 读回已付款但尚未抵达的合同，不能根据当前政策重新报价。
            let saved = serde_json::to_vec(&w.capture_mercenaries()).unwrap();
            w.restore_mercenaries(serde_json::from_slice(&saved).unwrap())
                .unwrap();
            assert_eq!(w.capture_mercenaries().contracts[&id], contract);
            assert_eq!(cash(&w), initial - paid);
            advance_to_first_month_tick(&mut w, opening());
            assert_eq!(w.armies()[&id].strength(), 2000);
            let bill = w
                .country("AAA")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .army_maintenance;
            (paid, bill)
        };
        let base = run(0, 0, false);
        let live = run(rate, 0, false);
        let stopped = run(rate, 0, true);
        let stacked = run(rate, -100, false);
        eprintln!("{key:?} zero {base:?} live {live:?} stopped {stopped:?} stacked {stacked:?}");
        assert_eq!(base, (24.into(), 2.into()));
        assert_eq!(stopped, (live.0, base.1));
        if key == MercenaryCost {
            assert_eq!(live, (Money::new(1608, 2), 2.into()));
            assert_eq!(stacked, (Money::new(1368, 2), 2.into()));
        } else {
            assert_eq!(live, (Money::new(192, 1), Money::new(16, 1)));
            assert_eq!(stacked, (Money::new(168, 1), Money::new(14, 1)));
        }
    }
}

#[test]
fn occupied_muster_point_refunds_the_paid_price_after_repeal() {
    let mut w = employer(ModifierKey::MercenaryCost, -330, 0);
    w.set_country_fort_mothballed("AAA", 1, true).unwrap();
    w.execute(
        Command::StartRecruitment {
            country: "BBB".into(),
            province: 2,
            kind: UnitKind::Infantry,
            class: Default::default(),
            expected: None,
        },
        opening(),
    )
    .unwrap();
    let mut sim = Simulation::new(opening());
    sim.advance_days(&mut w, 1, None);
    let now = sim.clock().date();
    let army_id = *w.armies().keys().next().unwrap();
    let balance = cash(&w);
    enable_policy_at(&mut w, "service", now);
    let id = sign(&mut w, now);
    cancel_policy_at(&mut w, "service", now);
    assert_eq!(balance - cash(&w), Money::new(1608, 2));
    w.execute(
        Command::DeclareWar {
            attacker: "BBB".into(),
            defender: "AAA".into(),
        },
        now,
    )
    .unwrap();
    w.execute(
        Command::MoveArmy {
            country: "BBB".into(),
            army_id,
            destination: 1,
        },
        now,
    )
    .unwrap();
    sim.advance_days(&mut w, 6, None);
    assert_eq!(w.province(1).unwrap().controller.as_deref(), Some("BBB"));
    assert!(!w.is_mercenary_army(id));
    assert_eq!(cash(&w), balance);
}

#[test]
fn rehire_changes_reserve_capacity_without_refilling_it() {
    for (rate, other) in [(0, 0), (200, 0), (200, 100)] {
        let mut w = employer(ModifierKey::MercenaryManpower, rate, other);
        let mut sim = Simulation::new(opening());
        let first = sign(&mut w, opening());
        sim.advance_days(&mut w, 10, None);
        let old = w.mercenary_pool(first).unwrap().clone();
        let now = sim.clock().date();
        enable_policy_at(&mut w, "service", now);
        assert_eq!(w.mercenary_pool(first), Some(&old));
        w.disband_army("AAA", first).unwrap();
        let id = sign(&mut w, now);
        let pool = w.mercenary_pool(id).unwrap().clone();
        assert_eq!(pool.capacity, 4000 + 4 * (rate + other) as u64);
        assert_eq!(pool.men(), old.men());
        cancel_policy_at(&mut w, "service", now);
        assert_eq!(w.mercenary_pool(id), Some(&pool));
        sim.advance_days(&mut w, 10, None);
        let recovered = w.mercenary_pool(id).unwrap().men();
        eprintln!(
            "reserve {rate} + {other} {} / {} -> {recovered}",
            pool.men(),
            pool.capacity
        );
        assert_eq!(
            recovered,
            (pool.men() + pool.capacity / 24).min(pool.capacity)
        );
        sim.advance_days(&mut w, 150, None);
        assert_eq!(w.mercenary_pool(id).unwrap().men(), pool.capacity);
        w.disband_army("AAA", id).unwrap();
        let last = sign(&mut w, sim.clock().date());
        assert_eq!(w.mercenary_pool(last).unwrap(), &old);
    }
}
