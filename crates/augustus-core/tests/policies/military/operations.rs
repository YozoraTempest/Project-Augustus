// SPDX-License-Identifier: GPL-3.0-only

use super::*;

fn declare(w: &mut World, now: GameDate) {
    w.execute(
        Command::DeclareWar {
            attacker: "AAA".into(),
            defender: "BBB".into(),
        },
        now,
    )
    .unwrap();
}

#[test]
fn naval_blockade_changes_enemy_orders_and_monthly_participation() {
    let run = |rate, source, cancel| {
        let key = ModifierKey::BlockadeEfficiency;
        let mut w = configured_campaign(
            &[("blockade_efficiency", key, ModifierValue::Permille(rate))],
            |rules, _, _| {
                rules
                    .war_costs
                    .blockaded
                    .insert(ModifierKey::ShipRecruitSpeed, ModifierValue::Permille(1000));
            },
        )
        .with_economy_rules(EconomyRules {
            base_modifiers: [(key, ModifierValue::Permille(source))].into(),
            ..Default::default()
        })
        .with_naval_rules(NavalRules {
            ports: [(1, 3), (2, 3)].into(),
            sea_edges: [(3, Default::default())].into(),
            ships: [(
                "sloop".into(),
                ShipDefinition {
                    id: "sloop".into(),
                    kind: ShipKind::Light,
                    dip_tech: 0,
                    cost: 10.into(),
                    days: 10,
                    sailors: 0,
                    speed: 12.into(),
                    annual_maintenance: Money::ONE,
                    hull: 10,
                    cannons: 10,
                    trade_power: Money::ZERO,
                },
            )]
            .into(),
            ..Default::default()
        });
        let mut sim = Simulation::new(opening());
        build(&mut w, "AAA", 1, ShipKind::Light);
        sim.advance_days(&mut w, 10, None);
        let now = sim.clock().date();
        declare(&mut w, now);
        let fleet = *w.fleets().keys().next().unwrap();
        w.execute(
            Command::MoveFleet {
                country: "AAA".into(),
                fleet,
                destination: 3,
            },
            now,
        )
        .unwrap();
        sim.advance_days(&mut w, 2, None);
        let now = sim.clock().date();
        let order = Command::BuildShip {
            country: "BBB".into(),
            province: 2,
            kind: ShipKind::Light,
        };
        w.execute(order.clone(), now).unwrap();
        let existing = w.ship_queue(2)[0].clone();
        let before = w.blockade_coverage(2);
        assert!(before > Money::ZERO);
        enable_policy_at(&mut w, "service", now);
        if cancel {
            cancel_policy_at(&mut w, "service", now);
        }
        w.execute(order, now).unwrap();
        assert_eq!(w.ship_queue(2)[0], existing);
        let days = w.ship_queue(2)[1].task.progress(now).total_days;
        sim.advance_days(&mut w, 8, None);
        let score = w.capture_blockades()[&1]["AAA"];
        (days, score)
    };
    let base = run(0, 0, false);
    let live = run(500, 0, false);
    let stacked = run(500, 250, false);
    eprintln!("blockade {base:?} -> {live:?} -> {stacked:?}");
    assert_eq!(run(500, 0, true), base);
    assert_eq!(run(500, 250, true), run(0, 250, false));
    assert_eq!([base.0, live.0, stacked.0], [14, 16, 17]);
    assert!(base.1 < live.1 && live.1 < stacked.1);
}

#[test]
fn artillery_levels_change_actual_siege_results_only_for_besieger() {
    let run = |tag: &str, bonus, cap, cancel| {
        let key = ModifierKey::ArtilleryLevelsAvailableVsFort;
        let mut w = configured_campaign(
            &[(
                "artillery_levels_available_vs_fort",
                key,
                ModifierValue::Flat(Money::from(bonus)),
            )],
            |rules, c, _| {
                let mut profile = augustus_core::CountryMilitary::from_shared(&rules.combat);
                profile.artillery = Some(profile.infantry.clone());
                c.military = Some(profile);
                rules.artillery_cost = Money::ONE;
                rules.supply_base = 100;
            },
        )
        .with_economy_rules(EconomyRules {
            base_modifiers: [(key, ModifierValue::Flat(Money::from(cap)))].into(),
            ..Default::default()
        });
        for _ in 0..8 {
            w.execute(
                Command::StartRecruitment {
                    country: "AAA".into(),
                    province: 1,
                    kind: UnitKind::Artillery,
                    class: Default::default(),
                    expected: None,
                },
                opening(),
            )
            .unwrap();
        }
        let mut sim = Simulation::new(opening());
        sim.advance_days(&mut w, 8, None);
        let now = sim.clock().date();
        declare(&mut w, now);
        let army_id = *w.armies().keys().next().unwrap();
        w.execute(
            Command::MoveArmy {
                country: "AAA".into(),
                army_id,
                destination: 2,
            },
            now,
        )
        .unwrap();
        sim.advance_days(&mut w, 5, None);
        assert!(w.province_siege(2).is_some());
        let now = sim.clock().date();
        w.execute(quote_command(&w, tag, "service", true, now), now)
            .unwrap();
        if cancel {
            w.execute(quote_command(&w, tag, "service", false, now), now)
                .unwrap();
        }
        let mut phases = Vec::new();
        for _ in 0..10 {
            sim.advance_days(&mut w, 30, None);
            if let Some(s) = w.province_siege(2) {
                phases.push((s.last_roll, s.status, s.breaches, w.province_garrison(2)));
            } else {
                assert_eq!(w.province(2).unwrap().controller.as_deref(), Some("AAA"));
                break;
            }
        }
        phases
    };
    let base = run("AAA", 0, 5, false);
    let live = run("AAA", 2, 5, false);
    let stacked = run("AAA", 2, 6, false);
    eprintln!("artillery {base:?} -> {live:?} -> {stacked:?}");
    assert_eq!(run("BBB", 2, 5, false), base);
    assert_eq!(run("AAA", 2, 5, true), base);
    assert_eq!(run("AAA", 2, 6, true), run("AAA", 0, 6, false));
    assert_eq!(live, run("AAA", 0, 7, false));
    assert_eq!(stacked, run("AAA", 0, 8, false));
    assert!(stacked.len() < live.len() && live.len() < base.len());
}
