// SPDX-License-Identifier: GPL-3.0-only

mod common;

use augustus_core::*;

#[test]
fn ordinary_fleets_see_known_seas_and_only_equipped_explorers_chart_unknown_seas() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let officer = |kind: LeaderKind, until| Leader {
        is_admiral: kind.is_naval(),
        personality: None,
        commissioned: Some(date),
        country: "AAA".into(),
        fire: 1,
        shock: 1,
        maneuver: 1,
        siege: 0,
        history: Some(LeaderHistory {
            name: "Dana".into(),
            kind,
            since: Some(date),
            until,
            personality: None,
            court_role: None,
        }),
    };
    let lights = [ShipKind::Light; 3];
    let admiral = officer(LeaderKind::Admiral, None);
    let explorer = officer(LeaderKind::Explorer, None);
    let retiring = officer(LeaderKind::Explorer, date.checked_add_days(5));
    for (hire_explorer, leader, ships, days, expected) in [
        (false, None, lights, 1, 0),
        (false, Some(admiral), lights, 1, 0),
        (false, Some(explorer), lights, 3, 2),
        (false, Some(retiring), lights, 3, 0),
        (
            true,
            None,
            [ShipKind::Light, ShipKind::Galley, ShipKind::Transport],
            1,
            0,
        ),
        (
            true,
            None,
            [ShipKind::Light, ShipKind::Heavy, ShipKind::Heavy],
            3,
            2,
        ),
    ] {
        let mut country = Country::new("AAA");
        country.capital = Some(1);
        country.dip_tech = Some(1);
        country.monarch_power.dip = 100;
        let mut port = Province::new(ProvinceKind::Land);
        port.owner = Some("AAA".to_owned());
        port.controller = port.owner.clone();
        port.development.tax = Some(4);
        port.development.production = Some(4);
        port.development.manpower = Some(2);
        let rules = NavalRules {
            ports: [(1, 2)].into(),
            exploration_travel_time: Some(3),
            sea_edges: [
                (2, [(3, 1)].into()),
                (3, [(2, 1), (4, 1)].into()),
                (4, [(3, 1)].into()),
            ]
            .into(),
            ships: ShipKind::ALL
                .into_iter()
                .map(|kind| {
                    let id = kind.id().to_owned();
                    (
                        id.clone(),
                        ShipDefinition {
                            id,
                            kind,
                            dip_tech: 1,
                            cost: Money::ZERO,
                            days: 1,
                            sailors: 0,
                            speed: Money::ONE,
                            annual_maintenance: Money::ZERO,
                            hull: 10,
                            cannons: 1,
                            trade_power: Money::ZERO,
                        },
                    )
                })
                .collect(),
            ..Default::default()
        };
        let mut world = World::new(
            [country],
            [
                (1, port),
                (2, Province::new(ProvinceKind::Sea)),
                (3, Province::new(ProvinceKind::Sea)),
                (4, Province::new(ProvinceKind::Sea)),
            ]
            .into(),
            [1, 2, 3, 4],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_naval_rules(rules)
        .with_fleet_exploration_rules(Some(3), Some(17))
        .with_idea_rules(IdeaRules {
            national: [(
                "AAA".into(),
                NationalIdeaRules {
                    traditions: vec![IdeaEffect {
                        key: ModifierKey::MayExplore,
                        script_key: "may_explore".into(),
                        value: ModifierValue::Flat(Money::ONE),
                    }],
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        })
        .with_visibility_map(
            [(1, 2), (2, 3), (3, 4)],
            [("AAA".into(), vec![2, 3])].into(),
        )
        .with_age_rules(common::age_rules(), date);
        world.enable_lockstep_exploration();
        world.track_player_visibility(Some("AAA"));
        assert_eq!(&world.player_visibility()[3..], &[1, 0]);
        let mut sim = Simulation::new(date);
        for kind in ships {
            world
                .execute(
                    Command::BuildShip {
                        country: "AAA".into(),
                        province: 1,
                        kind,
                    },
                    date,
                )
                .unwrap();
        }
        sim.advance_days(&mut world, 3, None);
        let now = sim.clock().date();
        let fleets: Vec<_> = world.fleets().keys().copied().collect();
        let (&fleet, others) = fleets.split_first().unwrap();
        for &other in others {
            world
                .execute(
                    Command::MergeFleets {
                        country: "AAA".into(),
                        fleet,
                        other,
                    },
                    now,
                )
                .unwrap();
        }
        assert_eq!(world.fleets()[&fleet].ships.len(), 3);
        if let Some(leader) = leader {
            world.install_opening_leaders(vec![leader], now);
            assert!(matches!(
                world.quote_fleet_explorer("AAA", fleet),
                Err(CommandError::Naval(NavalError::ExplorerAssigned))
            ));
        }
        if hire_explorer {
            assert_eq!(world.quote_fleet_explorer("AAA", fleet).unwrap(), 17);
            world
                .execute(
                    Command::RecruitFleetExplorer {
                        country: "AAA".into(),
                        fleet,
                    },
                    now,
                )
                .unwrap();
            assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 83);
            let explorer = world.fleets()[&fleet].admiral.unwrap();
            assert_eq!(world.generals()[&explorer].kind(), LeaderKind::Explorer);
            assert_eq!(
                world.quote_dismiss_officer("AAA", explorer),
                Err(LeaderError::Assigned)
            );
        }
        world
            .execute(
                Command::MoveFleet {
                    country: "AAA".into(),
                    fleet,
                    destination: 3,
                },
                now,
            )
            .unwrap();
        sim.advance_days(&mut world, 1, None);
        let voyage = world.fleets()[&fleet].movement.as_ref().unwrap();
        assert_eq!(voyage.leg.progress(sim.clock().date()).total_days, days);
        sim.advance_days(&mut world, days, None);
        assert_eq!(world.fleets()[&fleet].province, 3);
        assert_eq!(&world.player_visibility()[3..], &[2, expected]);
        assert_eq!(&world.visibility_for(Some("AAA"))[3..], &[2, expected]);
        let mut fog = MultiSeatFog::default();
        let view = SeatViewKind::Country("AAA".into());
        assert!(fog.add_seat(&mut world, view.clone()));
        assert_eq!(&fog.seats()[&view].states[3..], &[2, expected]);
        world
            .execute(
                Command::MoveFleet {
                    country: "AAA".into(),
                    fleet,
                    destination: 1,
                },
                sim.clock().date(),
            )
            .unwrap();
        sim.advance_days(&mut world, 3, None);
        assert_eq!(world.fleets()[&fleet].province, 1);
        assert_eq!(
            &world.player_visibility()[3..],
            &[1, u8::from(expected > 0)]
        );
        if expected > 0 {
            let start = sim.clock().date();
            world
                .execute(
                    Command::MoveFleet {
                        country: "AAA".into(),
                        fleet,
                        destination: 3,
                    },
                    start,
                )
                .unwrap();
            sim.advance_days(&mut world, 2, None);
            assert_eq!(world.fleets()[&fleet].province, 3);
        }
    }
}
