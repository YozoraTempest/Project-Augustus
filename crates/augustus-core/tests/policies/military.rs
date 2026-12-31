// SPDX-License-Identifier: GPL-3.0-only
use super::*;

const DEFENSE: &str = "the_best_defense_policy";

fn losses(tag: &str, fire: i64, shock: i64, day: u32, cancel: bool, mandate: bool) -> [u64; 2] {
    let mut world = battle_policy_world(vec![prototype_policy_def(
        DEFENSE,
        MonarchPowerKind::Mil,
        &[
            (
                "fire_damage_received",
                ModifierKey::FireDamageReceived,
                ModifierValue::Permille(fire),
            ),
            (
                "shock_damage_received",
                ModifierKey::ShockDamageReceived,
                ModifierValue::Permille(shock),
            ),
        ],
    )]);
    if mandate {
        let mut catalog = world.script_catalog().clone();
        let id = "lost_mandate_of_heaven";
        catalog.modifiers.insert(
            id.into(),
            ModifierDef {
                id: id.into(),
                values: [
                    ModifierKey::FireDamageReceived,
                    ModifierKey::ShockDamageReceived,
                ]
                .map(|key| (key, ModifierValue::Permille(500)))
                .into(),
                unsupported_keys: vec![],
                invalid_keys: vec![],
                power_values: vec![],
            },
        );
        world = world
            .with_script_catalog(catalog)
            .with_initial_country_modifiers([("AAA".into(), vec![(id.into(), None)])].into());
    }
    let mut sim = march_to_battle(&mut world, None, UnitKind::Infantry);
    let read = |world: &World| {
        let Some(battle) = world.battle_in_province(2) else {
            return [0, 0];
        };
        let side = usize::from(
            !battle
                .side_armies(0)
                .iter()
                .any(|id| world.armies()[id].country == "AAA"),
        );
        [battle.strength_lost(side), battle.strength_lost(1 - side)]
    };
    // 同一轮之前双方的兵力与骰序均保持一致。
    for _ in 0..12 {
        if world.battle_in_province(2).map_or(0, |b| b.elapsed_days()) == day - 1 {
            let now = sim.clock().date();
            let before = read(&world);
            if !tag.is_empty() {
                for active in [true, false] {
                    world
                        .execute(quote_command(&world, tag, DEFENSE, active, now), now)
                        .unwrap();
                    if !cancel {
                        break;
                    }
                }
            }
            for _ in 0..6 {
                sim.advance_days(&mut world, 1, None);
                if world
                    .battle_in_province(2)
                    .is_some_and(|b| b.elapsed_days() == day)
                {
                    let after = read(&world);
                    return [after[0] - before[0], after[1] - before[1]];
                }
            }
            break;
        }
        sim.advance_days(&mut world, 1, None);
    }
    panic!("missing battle day {day}")
}

#[test]
fn defense_follows_recipient_and_phase_only() {
    for day in [1, 4] {
        let base = losses("", -50, -50, day, false, false);
        let attack = losses("AAA", -50, -50, day, false, false);
        let defend = losses("BBB", -50, -50, day, false, false);
        let fire = losses("AAA", -50, 0, day, false, false);
        let shock = losses("AAA", 0, -50, day, false, false);
        let penalty = losses("", -50, -50, day, false, true);
        let stacked = losses("AAA", -50, -50, day, false, true);
        eprintln!(
            "day {day} base {base:?} attack {attack:?} defend {defend:?} fire {fire:?} shock {shock:?} penalty {penalty:?} stacked {stacked:?}"
        );
        assert!(attack[0] < base[0] && defend[1] < base[1]);
        assert_eq!([defend[0], attack[1]], base);
        assert_eq!(fire, if day == 1 { attack } else { base });
        assert_eq!(shock, if day == 4 { attack } else { base });
        assert_eq!(losses("AAA", -50, -50, day, true, false), base);
        assert!(penalty[0] > stacked[0] && stacked[0] > base[0]);
        assert_eq!(losses("AAA", -50, -50, day, true, true), penalty);
    }
}

use augustus_core::{EconomyRules, NavalRules, ShipDefinition, ShipKind};

fn campaign(effects: &[(&str, ModifierKey, ModifierValue)]) -> World {
    configured_campaign(effects, |_, _, _| {})
}

fn configured_campaign(
    effects: &[(&str, ModifierKey, ModifierValue)],
    configure: impl FnOnce(&mut augustus_core::MilitaryRules, &mut Country, &mut Province),
) -> World {
    let mut rules = common::military_rules();
    rules.infantry_cost = Money::from(12);
    rules.land_maintenance_factor = Money::ONE;
    rules.base_land_forcelimit = Money::from(10);
    rules.base_naval_forcelimit = Money::from(10);
    rules.manpower.base_capacity = 10000;
    rules.officers.admiral_cost = Some(50);
    rules.war_costs.capital_level = Some(1);
    rules.war_costs.city_growth = Some(Money::new(1, 1));
    let side = |tag: &str, id| {
        let mut c = Country::new(tag);
        c.capital = Some(id);
        c.dip_tech = Some(0);
        c.primary_culture = Some("home".into());
        c.religion = Some("sun".into());
        c.monarch_power = MonarchPowerPool {
            adm: 500,
            dip: 500,
            mil: 500,
            cap: 500,
        };
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.cores.insert(tag.into());
        p.development.tax = Some(6);
        p.development.production = Some(2);
        p.development.manpower = Some(2);
        (c, p)
    };
    let (mut a, mut p) = side("AAA", 1);
    p.buildings.insert("tower".into());
    configure(&mut rules, &mut a, &mut p);
    let (b, q) = side("BBB", 2);
    let mut world = World::new(
        [a, b, Country::new(REBEL_TAG)],
        [(1, p), (2, q), (3, Province::new(ProvinceKind::Sea))].into(),
        [1, 2, 3],
        [augustus_core::BuildingDefinition {
            id: "tower".into(),
            cost: 10.into(),
            months: 1,
            modifiers: Default::default(),
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level: 1,
            replaces: None,
            constructible: true,
        }],
        rules,
        [augustus_core::LandConnection {
            from: 1,
            to: 2,
            distance: 1,
        }],
    )
    .unwrap()
    .with_technology_rules(technology_rules())
    .with_idea_rules(idea_rules(vec![]))
    .with_age_rules(common::age_rules(), opening())
    .with_economy_rules(EconomyRules {
        fort_maintenance_per_level: Money::ONE,
        min_loan_size: 200.into(),
        ..Default::default()
    })
    .with_naval_rules(NavalRules {
        ports: [(1, 3), (2, 3)].into(),
        sea_edges: [(3, Default::default())].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ships: [ShipKind::Heavy, ShipKind::Galley]
            .into_iter()
            .map(|kind| {
                let id = format!("{kind:?}");
                (
                    id.clone(),
                    ShipDefinition {
                        id,
                        kind,
                        dip_tech: 0,
                        cost: 20.into(),
                        days: 10,
                        sailors: 10,
                        speed: Money::ONE,
                        annual_maintenance: Money::ONE,
                        hull: 10,
                        cannons: 10,
                        trade_power: Money::ZERO,
                    },
                )
            })
            .collect(),
        ..Default::default()
    })
    .with_script_catalog(ScriptCatalog {
        policy_rules: rules_with(
            PolicyParams {
                minimum_years: Some(0),
                ..default_params()
            },
            vec![prototype_policy_def(
                "service",
                MonarchPowerKind::Mil,
                effects,
            )],
        ),
        ..Default::default()
    });
    for tag in ["AAA", "BBB"] {
        world.take_loan(tag, opening()).unwrap();
    }
    world
}

fn recruit(world: &mut World, now: GameDate) {
    world
        .execute(
            Command::StartRecruitment {
                country: "AAA".into(),
                province: 1,
                kind: UnitKind::Infantry,
                class: Default::default(),
                expected: None,
            },
            now,
        )
        .unwrap();
}

#[test]
fn maintenance_manpower_and_limits_settle_then_revert() {
    use ModifierKey::*;
    let run = |active: bool, speed: i64| {
        let mut world = campaign(&[
            (
                "global_manpower_modifier",
                GlobalManpowerModifier,
                ModifierValue::Permille(100),
            ),
            (
                "manpower_recovery_speed",
                ManpowerRecoverySpeed,
                ModifierValue::Permille(speed),
            ),
            (
                "land_maintenance_modifier",
                LandMaintenanceModifier,
                ModifierValue::Permille(-100),
            ),
            (
                "land_forcelimit_modifier",
                LandForcelimitModifier,
                ModifierValue::Permille(200),
            ),
            (
                "naval_forcelimit_modifier",
                NavalForcelimitModifier,
                ModifierValue::Permille(200),
            ),
            (
                "land_morale",
                LandMoraleModifier,
                ModifierValue::Permille(100),
            ),
            (
                "global_sailors_modifier",
                GlobalSailorsModifier,
                ModifierValue::Permille(200),
            ),
        ]);
        let limits = |w: &World| {
            (
                w.country_land_force_limit("AAA"),
                w.country_naval_force_limit("AAA"),
                w.country_manpower("AAA").unwrap().capacity,
                w.country_morale_milli("AAA"),
            )
        };
        let before = limits(&world);
        let stock = world.sailors("AAA");
        recruit(&mut world, opening());
        if active {
            enable_policy_at(&mut world, "service", opening());
        }
        let during = limits(&world);
        assert_eq!(world.sailors("AAA").0, stock.0);
        advance_to_first_month_tick(&mut world, opening());
        let men = world.country_manpower("AAA").unwrap().available;
        let cost = world
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .army_maintenance;
        let morale = |w: &World| {
            w.armies()
                .values()
                .find(|a| a.country == "AAA")
                .unwrap()
                .regiments[0]
                .morale
        };
        let sailors = world.sailors("AAA");
        eprintln!(
            "limits {before:?} -> {during:?}, men {men}, cost {cost}, sailors {sailors:?}, morale {}",
            morale(&world)
        );
        if active {
            assert!(
                during.0 > before.0
                    && during.1 > before.1
                    && during.2 > before.2
                    && during.3 > before.3
            );
            assert_eq!(during, (Some(12), Some(12), 11000, 2200));
            assert_eq!(sailors, (1120, 1200));
            cancel_policy_at(&mut world, "service", date(1444, 12, 1));
            assert_eq!(world.sailors("AAA"), stock);
            assert_eq!(limits(&world), before);
            assert!(morale(&world) <= before.3);
        }
        (men, cost)
    };
    let base = run(false, 100);
    let capacity = run(true, 0);
    let fast = run(true, 100);
    assert_eq!([base.0, capacity.0, fast.0], [9833, 9916, 10008]);
    assert_eq!((base.1, fast.1), (Money::ONE, Money::new(9, 1)));
}

#[test]
fn officer_bonus_is_locked_at_commission() {
    use ModifierKey::*;
    let effects = [
        ("leader_land_fire", LeaderLandFire),
        ("leader_land_shock", LeaderLandShock),
        ("leader_land_manuever", LeaderLandManeuver),
        ("leader_siege", LeaderSiege),
        ("leader_naval_fire", LeaderNavalFire),
        ("leader_naval_shock", LeaderNavalShock),
        ("leader_naval_manuever", LeaderNavalManeuver),
    ]
    .map(|(k, v)| (k, v, ModifierValue::Flat(Money::ONE)));
    let run = |active: bool| {
        let mut w = campaign(&effects);
        for round in 0..3 {
            if active && round == 1 {
                enable_policy_at(&mut w, "service", opening());
            }
            if active && round == 2 {
                cancel_policy_at(&mut w, "service", opening());
            }
            for cmd in [
                Command::RecruitGeneral {
                    country: "AAA".into(),
                },
                Command::RecruitAdmiral {
                    country: "AAA".into(),
                },
            ] {
                w.execute(cmd, opening()).unwrap();
            }
        }
        w.generals()
            .values()
            .map(|l| [l.fire, l.shock, l.maneuver, l.siege])
            .collect::<Vec<_>>()
    };
    let mut base = run(false);
    let boosted = run(true);
    eprintln!("officers {base:?} -> {boosted:?}");
    for v in &mut base[2] {
        *v = (*v + 1).min(6);
    }
    for v in &mut base[3][..3] {
        *v = (*v + 1).min(6);
    }
    assert_eq!(boosted, base);
}

fn build(w: &mut World, tag: &str, province: u32, kind: ShipKind) {
    w.execute(
        Command::BuildShip {
            country: tag.into(),
            province,
            kind,
        },
        opening(),
    )
    .unwrap();
}

#[test]
fn orders_keep_their_original_price_and_duration() {
    let mut w = campaign(&[
        (
            "global_ship_recruit_speed",
            ModifierKey::GlobalShipRecruitSpeed,
            ModifierValue::Permille(-200),
        ),
        (
            "global_ship_cost",
            ModifierKey::GlobalShipCost,
            ModifierValue::Permille(-100),
        ),
    ]);
    let cash = |w: &World| w.country("AAA").unwrap().finances.treasury();
    let balance = cash(&w);
    build(&mut w, "AAA", 1, ShipKind::Heavy);
    let first = w.ship_queue(1)[0].clone();
    enable_policy_at(&mut w, "service", opening());
    build(&mut w, "AAA", 1, ShipKind::Heavy);
    let both = w.ship_queue(1).to_vec();
    assert_eq!(both[0], first);
    let days = both
        .iter()
        .map(|o| o.task.progress(opening()).total_days)
        .collect::<Vec<_>>();
    eprintln!("ship days {days:?}, payment {}", balance - cash(&w));
    assert_eq!(days, [10, 8]);
    assert_eq!(balance - cash(&w), Money::from(38));
    cancel_policy_at(&mut w, "service", opening());
    assert_eq!(w.ship_queue(1), both);
    Simulation::new(opening()).advance_days(&mut w, 18, None);
    assert!(w.ship_queue(1).is_empty());
    assert_eq!(w.fleets().values().map(|f| f.ships.len()).sum::<usize>(), 2);
}

#[test]
fn ship_power_hits_only_its_class_and_naval_morale_only_its_owner() {
    use ModifierKey::*;
    let fight = |kind, heavy, galley, morale| {
        let mut w = campaign(&[
            (
                "heavy_ship_power",
                HeavyShipPower,
                ModifierValue::Permille(heavy),
            ),
            ("galley_power", GalleyPower, ModifierValue::Permille(galley)),
            (
                "naval_morale",
                NavalMoraleModifier,
                ModifierValue::Permille(morale),
            ),
        ]);
        build(&mut w, "AAA", 1, kind);
        build(&mut w, "BBB", 2, ShipKind::Heavy);
        let mut sim = Simulation::new(opening());
        sim.advance_days(&mut w, 10, None);
        let now = sim.clock().date();
        w.execute(
            Command::DeclareWar {
                attacker: "AAA".into(),
                defender: "BBB".into(),
            },
            now,
        )
        .unwrap();
        enable_policy_at(&mut w, "service", now);
        let fleets = w
            .fleets()
            .iter()
            .map(|(&id, f)| (id, f.country.clone()))
            .collect::<Vec<_>>();
        assert_eq!(fleets.len(), 2);
        for (fleet, country) in fleets {
            w.execute(
                Command::MoveFleet {
                    country,
                    fleet,
                    destination: 3,
                },
                now,
            )
            .unwrap();
        }
        for _ in 0..10 {
            sim.advance_days(&mut w, 1, None);
            let [a, b] = ["AAA", "BBB"].map(|tag| {
                let f = w.fleets().values().find(|f| f.country == tag).unwrap();
                f.ship_condition(*f.ships.keys().next().unwrap())
            });
            if a.hull < 1000 {
                return (a.hull, a.morale, b.hull, b.morale);
            }
        }
        panic!("fleets did not engage")
    };
    for kind in [ShipKind::Heavy, ShipKind::Galley] {
        let base = fight(kind, 0, 0, 0);
        let heavy = fight(kind, 100, 0, 0);
        let galley = fight(kind, 0, 150, 0);
        let morale = fight(kind, 0, 0, 100);
        eprintln!("{kind:?} base {base:?}, heavy {heavy:?}, galley {galley:?}, morale {morale:?}");
        let (right, other) = if kind == ShipKind::Heavy {
            (heavy, galley)
        } else {
            (galley, heavy)
        };
        assert_eq!(other, base);
        assert!(right.2 < base.2 && right.3 < base.3);
        assert_eq!((right.0, right.1), (base.0, base.1));
        assert!(morale.1 > base.1);
        assert_eq!((morale.0, morale.2, morale.3), (base.0, base.2, base.3));
    }
}

#[test]
fn annual_tradition_and_decay_survive_monthly_restore() {
    use ModifierKey::*;
    use augustus_core::tradition::{Branch, TraditionSource};
    let mut w = policy_world(
        rules_with(
            PolicyParams {
                minimum_years: Some(0),
                ..default_params()
            },
            vec![prototype_policy_def(
                "service",
                MonarchPowerKind::Mil,
                &[
                    (
                        "army_tradition",
                        ArmyTradition,
                        ModifierValue::Flat(Money::new(5, 1)),
                    ),
                    (
                        "navy_tradition",
                        NavyTradition,
                        ModifierValue::Flat(Money::ONE),
                    ),
                    (
                        "army_tradition_decay",
                        ArmyTraditionDecay,
                        ModifierValue::Permille(-10),
                    ),
                    (
                        "navy_tradition_decay",
                        NavyTraditionDecay,
                        ModifierValue::Permille(-10),
                    ),
                ],
            )],
        ),
        idea_rules(vec![]),
    )
    .with_age_rules(common::age_rules(), opening())
    .with_economy_rules(EconomyRules {
        min_loan_size: 200.into(),
        base_modifiers: [ArmyTraditionDecay, NavyTraditionDecay]
            .map(|k| (k, ModifierValue::Permille(50)))
            .into(),
        ..Default::default()
    });
    let content = w.clone();
    for branch in [Branch::Army, Branch::Navy] {
        w.change_tradition(
            "AAA",
            branch,
            10_000_000,
            TraditionSource::Script,
            opening(),
        )
        .unwrap();
    }
    enable_policy_at(&mut w, "service", opening());
    let mut sim = Simulation::new(opening());
    sim.advance_days(&mut w, 20, None);
    let month = w.traditions("AAA").unwrap();
    eprintln!("traditions {month:?}");
    assert_eq!(month.army.balance_micro, 10_008_333);
    assert_eq!(month.navy.balance_micro, 10_050_000);
    let host = Host::local(&mut w, 1, Some("AAA")).unwrap();
    let checkpoint = host.checkpoint(&w, &sim).unwrap();
    let restored = checkpoint.restore(&content, 1).unwrap().0;
    assert_eq!(restored.traditions("AAA"), Some(month));
    let mut game = SavedGame::capture(&w, &sim, "AAA")
        .restore(&content)
        .unwrap();
    for (world, clock) in [(&mut w, &mut sim), (&mut game.world, &mut game.simulation)] {
        cancel_policy_at(world, "service", clock.clock().date());
        clock.advance_days(world, 31, None);
    }
    let after = w.traditions("AAA").unwrap();
    assert_eq!(after, game.world.traditions("AAA").unwrap());
    assert!(
        after.army.balance_micro < month.army.balance_micro
            && after.navy.balance_micro < month.navy.balance_micro
    );
}

#[test]
fn morale_damage_and_cavalry_are_directional() {
    use ModifierKey::*;
    let run = |kind, power, dealt, received| {
        let mut w = battle_policy_world(vec![prototype_policy_def(
            "service",
            MonarchPowerKind::Mil,
            &[
                (
                    "cavalry_power",
                    CavalryPower,
                    ModifierValue::Permille(power),
                ),
                (
                    "morale_damage",
                    MoraleDamage,
                    ModifierValue::Permille(dealt),
                ),
                (
                    "morale_damage_received",
                    MoraleDamageReceived,
                    ModifierValue::Permille(received),
                ),
            ],
        )]);
        let mut sim = march_to_battle(&mut w, Some("service"), kind);
        for _ in 0..10 {
            sim.advance_days(&mut w, 1, None);
            if w.battle_in_province(2)
                .is_some_and(|b| b.elapsed_days() == 1)
            {
                return ["AAA", "BBB"].map(|tag| {
                    let a = w.armies().values().find(|a| a.country == tag).unwrap();
                    (
                        a.strength(),
                        a.regiments.iter().map(|r| r.morale).sum::<u32>(),
                    )
                });
            }
        }
        panic!("no battle")
    };
    let base = run(UnitKind::Cavalry, 0, 0, 0);
    let cav = run(UnitKind::Cavalry, 100, 0, 0);
    let attack = run(UnitKind::Cavalry, 0, 100, 0);
    let defense = run(UnitKind::Cavalry, 0, 0, -100);
    eprintln!("cavalry {base:?} {cav:?} {attack:?} {defense:?}");
    assert_eq!(
        run(UnitKind::Infantry, 100, 0, 0),
        run(UnitKind::Infantry, 0, 0, 0)
    );
    assert!(cav[1].0 < base[1].0);
    assert_eq!(attack[0], base[0]);
    assert_eq!(defense[1], base[1]);
    assert!(attack[1].1 < base[1].1 && defense[0].1 > base[0].1);
}

#[test]
fn forts_recover_only_on_month_tick_and_clamp_on_removal() {
    let mut w = campaign(&[
        (
            "garrison_size",
            ModifierKey::GarrisonSizeModifier,
            ModifierValue::Permille(100),
        ),
        (
            "fort_maintenance_modifier",
            ModifierKey::FortMaintenanceModifier,
            ModifierValue::Permille(-100),
        ),
        (
            "land_morale",
            ModifierKey::LandMoraleModifier,
            ModifierValue::Permille(500),
        ),
        (
            "recover_army_morale_speed",
            ModifierKey::RecoverArmyMoraleSpeed,
            ModifierValue::Permille(150),
        ),
    ]);
    let start = w.province_garrison(1).unwrap();
    recruit(&mut w, opening());
    let mut sim = Simulation::new(opening());
    sim.advance_days(&mut w, 1, None);
    let morale = |w: &World| w.armies().values().next().unwrap().regiments[0].morale;
    let before = morale(&w);
    enable_policy_at(&mut w, "service", sim.clock().date());
    assert_eq!(morale(&w), before);
    assert_eq!(w.province_garrison(1), Some(start));
    sim.advance_days(&mut w, 19, None);
    let cost = w
        .country("AAA")
        .unwrap()
        .finances
        .last_settlement()
        .unwrap()
        .fort_maintenance;
    eprintln!(
        "garrison {start} -> {:?}, fort {cost}, morale {before} -> {}",
        w.province_garrison(1),
        morale(&w)
    );
    assert_eq!(cost, Money::new(9, 1));
    assert_eq!(w.province_garrison(1), Some(2200));
    // 当前上限 3000，己方领土每月恢复 20%，政策再加 15%。
    assert_eq!(morale(&w), 2690);
    cancel_policy_at(&mut w, "service", sim.clock().date());
    assert_eq!(w.province_garrison(1), Some(start));
    assert_eq!(morale(&w), before);
}

#[test]
fn siege_uses_attacker_ability_and_controller_defense_on_actual_roll() {
    let first_roll = |tag: &str| {
        let mut w = campaign(&[
            (
                "defensiveness",
                ModifierKey::Defensiveness,
                ModifierValue::Permille(100),
            ),
            (
                "siege_ability",
                ModifierKey::SiegeAbility,
                ModifierValue::Permille(100),
            ),
        ]);
        let mut sim = Simulation::new(opening());
        for _ in 0..5 {
            recruit(&mut w, opening());
        }
        sim.advance_days(&mut w, 5, None);
        let now = sim.clock().date();
        if !tag.is_empty() {
            w.execute(quote_command(&w, tag, "service", true, now), now)
                .unwrap();
        }
        w.execute(
            Command::DeclareWar {
                attacker: "AAA".into(),
                defender: "BBB".into(),
            },
            now,
        )
        .unwrap();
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
        let mut days = 0;
        for _ in 0..45 {
            sim.advance_days(&mut w, 1, None);
            if let Some(siege) = w.province_siege(2) {
                days += 1;
                if siege.last_roll.is_some() {
                    return days;
                }
            }
        }
        panic!("no roll after {days} days")
    };
    let results = ["", "AAA", "BBB"].map(first_roll);
    eprintln!("siege {results:?}");
    assert_eq!(results, [30, 27, 33]);
}

#[test]
fn temporary_slot_loss_removes_military_effects_and_preserves_stock() {
    let w = campaign(&[
        (
            "global_sailors_modifier",
            ModifierKey::GlobalSailorsModifier,
            ModifierValue::Permille(200),
        ),
        (
            "land_morale",
            ModifierKey::LandMoraleModifier,
            ModifierValue::Permille(100),
        ),
        (
            "land_forcelimit_modifier",
            ModifierKey::LandForcelimitModifier,
            ModifierValue::Permille(200),
        ),
    ]);
    let mut cat = w.script_catalog().clone();
    cat.policy_rules.params.possible_per_kind = Some(0);
    cat.modifiers.insert(
        "slot".into(),
        ModifierDef {
            id: "slot".into(),
            values: [(ModifierKey::PossiblePolicy, ModifierValue::Flat(Money::ONE))].into(),
            unsupported_keys: vec![],
            invalid_keys: vec![],
            power_values: vec![],
        },
    );
    let mut w = w.with_script_catalog(cat).with_initial_country_modifiers(
        [(
            "AAA".into(),
            vec![("slot".into(), Some(date(1444, 11, 13)))],
        )]
        .into(),
    );
    let stock = w.sailors("AAA");
    recruit(&mut w, opening());
    enable_policy_at(&mut w, "service", opening());
    let mut sim = Simulation::new(opening());
    sim.advance_days(&mut w, 1, None);
    let morale = |w: &World| w.armies().values().next().unwrap().regiments[0].morale;
    assert_eq!(morale(&w), 2200);
    sim.advance_days(&mut w, 1, None);
    assert_eq!(morale(&w), 2000);
    assert_eq!(w.sailors("AAA"), stock);
    assert_eq!(w.country_land_force_limit("AAA"), Some(10));
    assert!(
        !w.quote_policy("AAA", "service", true, sim.clock().date(), None)
            .available
    );
    assert!(w.country("AAA").unwrap().policies().active().is_empty());
}

#[test]
fn wartime_ai_obeys_modified_limit_and_player_seat() {
    let run = |active, player| {
        let mut w = campaign(&[
            (
                "land_forcelimit_modifier",
                ModifierKey::LandForcelimitModifier,
                ModifierValue::Permille(-1000),
            ),
            (
                "land_maintenance_modifier",
                ModifierKey::LandMaintenanceModifier,
                ModifierValue::Permille(-900),
            ),
        ]);
        if active {
            enable_policy_at(&mut w, "service", opening());
        }
        w.execute(
            Command::DeclareWar {
                attacker: "AAA".into(),
                defender: "BBB".into(),
            },
            opening(),
        )
        .unwrap();
        let mut sim = Simulation::new(opening());
        for day in 1..=35 {
            sim.advance_days(&mut w, 1, Some(player));
            if !w.recruitment_queue(1).is_empty() {
                return Some(day);
            }
        }
        None
    };
    let ai = run(false, "BBB");
    let capped = run(true, "BBB");
    let human = run(false, "AAA");
    eprintln!("ai {ai:?} capped {capped:?} human {human:?}");
    assert!(ai.is_some());
    assert_eq!((capped, human), (None, None));
}

#[path = "military/contracts.rs"]
mod contracts;
#[path = "military/operations.rs"]
mod operations;
#[path = "military/reserves.rs"]
mod reserves;
