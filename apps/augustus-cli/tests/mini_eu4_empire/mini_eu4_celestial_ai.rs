// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    EventSink, MonarchPowerKind, Money, SavedGame, Simulation, World,
    debug::{DebugCommand, DebugContext, execute_debug},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

const SCHOOL: &str = "fund_new_centers_of_education_decree";
const NAME: &str = "proclaim_dynastic_name_decree";

fn opening(school: &str, name: &str, mandate: u32) -> OpeningWorld {
    court(school, name, mandate, &[])
}

fn court(school: &str, name: &str, mandate: u32, extra: &[(&str, &str)]) -> OpeningWorld {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    let write = |file: &str, data: &str| {
        let path = overlay.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    };
    write(
        "common/defines/court.lua",
        &format!(
            "NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = {mandate}
NDefines.NCountry.PS_STRENGTHEN_GOVERNMENT = 13
NDefines.NCountry.STRENGTHEN_GOVERNMENT_MERITOCRACY = 40"
        ),
    );
    write(
        "common/governments/court.txt",
        "monarchy = { reform_levels = { tier = { reforms = { exam } } } }",
    );
    write(
        "common/government_reforms/exam.txt",
        "exam = { has_meritocracy = yes }",
    );
    write(
        "history/countries/FRA - Fen.txt",
        "capital = 2 technology_group = belt government = monarchy add_government_reform = exam",
    );
    write(
        "history/diplomacy/celestial_empire.txt",
        "1444.1.1 = { celestial_emperor = FRA }",
    );
    // 隔离微世界首次由 AI 接管时的宪章军点奖励。
    write(
        "decisions/charter.txt",
        "country_decisions = {
        annual_exam = { potential = { tag = FRA NOT = { has_country_flag = examined } }
            allow = { is_year = 1445 } effect = { set_country_flag = examined } }
    }",
    );
    let decree = |id, weight| {
        format!(
            "{id} = {{ cost = 45 duration = 40 modifier = {{ imperial_mandate = 0.1 }} ai_will_do = {{ {weight} }} }}"
        )
    };
    write(
        "common/decrees/court.txt",
        &format!("{}\n{}", decree(SCHOOL, school), decree(NAME, name)),
    );
    for &(path, data) in extra {
        write(path, data);
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: LayerKind::Dlc,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0
}

#[test]
fn decree_choice_follows_known_positive_weights_and_current_control() {
    let unknown = "factor = 99 modifier = { factor = 2 missing_court_condition = yes }";
    for (school, name, mandate, chosen) in [
        ("factor = 1", "factor = 2", 30, Some(NAME)),
        (
            "factor = 1 modifier = { factor = 3 ai = yes }",
            "factor = 2",
            30,
            Some(SCHOOL),
        ),
        ("factor = 2", "factor = 2", 30, Some(SCHOOL)),
        (unknown, "factor = 1", 30, Some(NAME)),
        ("factor = 0", unknown, 30, None),
        ("factor = 1", "factor = 2", 100, None),
    ] {
        let start = opening(school, name, mandate);
        let mut world = start.state().clone();
        let mut sim = Simulation::new(start.start_date());
        sim.advance_days(&mut world, 20, None);
        sim.advance_days(&mut world, 31, Some("FRA"));
        assert_eq!(world.meritocracy("FRA"), Some(Money::from(100)));
        assert!(world.active_celestial_decree().is_none());
        assert!(
            world
                .quote_celestial_decree("FRA", SCHOOL, sim.clock().date())
                .is_ok()
        );
        sim.advance_days(&mut world, 31, Some("ENG"));
        assert_eq!(
            world
                .active_celestial_decree()
                .map(|d| d.decree_id.as_str()),
            chosen
        );
        assert_eq!(
            world.meritocracy("FRA"),
            Some(Money::from(if chosen.is_some() { 55 } else { 100 }))
        );
    }
}

fn mil(world: &World) -> u32 {
    world.country("FRA").unwrap().monarch_power.mil
}

fn fund_military(world: &mut World, sim: &mut Simulation) {
    let mut player = Some("ENG".into());
    let mut tainted = false;
    let mut ctx = DebugContext::when_enabled(true, world, sim, &mut player, &mut tainted).unwrap();
    execute_debug(
        &mut ctx,
        DebugCommand::AddPower {
            country: Some("FRA".into()),
            kind: MonarchPowerKind::Mil,
            amount: 200,
        },
    )
    .unwrap();
}

#[test]
fn expiring_decree_leaves_one_month_for_replenishment_before_reissue_across_reload() {
    let start = opening("factor = 0", "factor = 1", 30);
    let mut world = start.state().clone();
    let mut sim = Simulation::new(start.start_date());
    fund_military(&mut world, &mut sim);
    sim.advance_days(&mut world, 20, Some("ENG"));
    let first = world.active_celestial_decree().unwrap().clone();
    let mut loaded = SavedGame::capture(&world, &sim, "ENG")
        .restore(start.state())
        .unwrap();
    let play = |world: &mut World, sim: &mut Simulation| {
        let mut events = EventSink::for_commit();
        sim.advance_days_with_events(world, 31, Some("ENG"), Some(&mut events));
        assert_eq!(world.active_celestial_decree(), Some(&first));
        assert_eq!(world.meritocracy("FRA"), Some(Money::from(55)));
        let before = mil(world);
        let income = world.monthly_monarch_power("FRA").unwrap()[2];
        sim.advance_days_with_events(world, 31, Some("ENG"), Some(&mut events));
        assert!(world.active_celestial_decree().is_none());
        assert_eq!(world.meritocracy("FRA"), Some(Money::from(95)));
        assert_eq!(i64::from(mil(world)), i64::from(before) + income - 13);
        sim.advance_days_with_events(world, 28, Some("ENG"), Some(&mut events));
        assert_eq!(
            world.active_celestial_decree().unwrap().issued_on,
            sim.clock().date()
        );
        assert_eq!(world.meritocracy("FRA"), Some(Money::from(50)));
        let timeline = events.drain().collect::<Vec<_>>();
        assert!(!timeline.is_empty());
        timeline
    };
    assert_eq!(
        play(&mut world, &mut sim),
        play(&mut loaded.world, &mut loaded.simulation)
    );
    assert_eq!(world.celestial(), loaded.world.celestial());
    assert_eq!(mil(&world), mil(&loaded.world));
}

#[test]
fn released_seat_replenishes_only_while_unoccupied_and_with_full_gain() {
    use augustus_core::{
        Command,
        lockstep::{Control, Host, Seat},
    };
    let start = opening("factor = 0", "factor = 1", 30);
    let mut world = start.state().clone();
    let mut sim = Simulation::new(start.start_date());
    fund_military(&mut world, &mut sim);
    // 玩家连续两任主动付费，交接前只余 10 贤能。
    for days in [40, 41] {
        let date = sim.clock().date();
        let expected = world.quote_celestial_decree("FRA", NAME, date).unwrap();
        world
            .execute(
                Command::EnactCelestialDecree {
                    country: "FRA".into(),
                    expected,
                },
                date,
            )
            .unwrap();
        sim.advance_days(&mut world, days, Some("FRA"));
    }
    assert_eq!(world.meritocracy("FRA"), Some(Money::from(10)));
    let seats = [
        (
            1,
            Seat {
                country: "ENG".into(),
                peer: Some(1),
            },
        ),
        (
            2,
            Seat {
                country: "FRA".into(),
                peer: Some(2),
            },
        ),
    ]
    .into();
    let mut host = Host::new(&mut world, 1, seats, true, 0).unwrap();
    let mut events = EventSink::for_commit();
    sim.set_paused(false);
    for (days, peer, balance, charge) in [
        (1, None, 50, 13),
        (28, Some(2), 50, 0),
        (31, None, 90, 13),
        (30, None, 90, 0),
    ] {
        let before = mil(&world);
        let income = world.monthly_monarch_power("FRA").unwrap()[2];
        for day in 1..=days {
            let controls = if day == days {
                vec![Control::Assign { seat: 2, peer }]
            } else {
                vec![]
            };
            host.seal(&mut world, &mut sim, controls, true, &mut events)
                .unwrap();
        }
        assert_eq!(world.meritocracy("FRA"), Some(Money::from(balance)));
        assert_eq!(i64::from(mil(&world)), i64::from(before) + income - charge);
        assert!(world.active_celestial_decree().is_none());
    }
}

#[test]
fn wartime_emperor_can_issue_but_keeps_military_power_and_loses_authority_with_land() {
    let start = opening("factor = 1", "factor = 0", 30);
    let mut world = start.state().clone();
    let mut sim = Simulation::new(start.start_date());
    fund_military(&mut world, &mut sim);
    let debug = |world: &mut World, sim: &mut Simulation, command| {
        let mut player = Some("ENG".into());
        let mut tainted = false;
        let mut ctx =
            DebugContext::when_enabled(true, world, sim, &mut player, &mut tainted).unwrap();
        execute_debug(&mut ctx, command).unwrap();
    };
    let war = || DebugCommand::ForceWar {
        attacker: "FRA".into(),
        defender: "ENG".into(),
    };
    sim.advance_days(&mut world, 19, None);
    debug(&mut world, &mut sim, war());
    sim.advance_days(&mut world, 1, Some("ENG"));
    assert!(world.at_war("FRA", "ENG"));
    assert_eq!(world.active_celestial_decree().unwrap().decree_id, SCHOOL);
    // 单独从和平局推进到下一次可以颁令的月初前夕，消除战果对资格的影响。
    let mut world = start.state().clone();
    let mut sim = Simulation::new(start.start_date());
    fund_military(&mut world, &mut sim);
    sim.advance_days(&mut world, 20, Some("ENG"));
    sim.advance_days(&mut world, 61, None);
    debug(&mut world, &mut sim, war());
    sim.advance_days(&mut world, 1, Some("ENG"));
    assert!(world.at_war("FRA", "ENG"));
    assert!(world.active_celestial_decree().is_none());
    assert_eq!(world.meritocracy("FRA"), Some(Money::from(55)));
    assert!(
        world
            .quote_strengthen_government("FRA", sim.clock().date())
            .is_ok()
    );
    debug(
        &mut world,
        &mut sim,
        DebugCommand::ForcePeace {
            country_a: "FRA".into(),
            country_b: "ENG".into(),
            white_peace: true,
        },
    );
    for province in 1..=3 {
        debug(
            &mut world,
            &mut sim,
            DebugCommand::OwnProvince {
                province,
                country: Some("ENG".into()),
                with_core: true,
            },
        );
    }
    assert_eq!(world.celestial_emperor(), None);
    sim.advance_days_observe_with_events(&mut world, 28, None);
    assert!(world.active_celestial_decree().is_none());
    assert_eq!(world.meritocracy("FRA"), None);
}

#[test]
fn emperor_uses_unrest_decree_only_when_exhaustion_makes_it_useful() {
    let start = court(
        "factor = 0",
        "factor = 0",
        100,
        &[
            (
                "common/decrees/court.txt",
                "six_ordinances_decree = { cost = 45 duration = 40 modifier = { global_unrest = -1 } ai_will_do = { factor = 1 } }",
            ),
            (
                "common/static_modifiers/strain.txt",
                "base_values = { global_unrest = -10 } war_exhaustion = { global_unrest = 4 }",
            ),
            (
                "decisions/strain.txt",
                "country_decisions = { strain = { potential = { ai = no } allow = { always = yes } effect = { add_war_exhaustion = 5 } } }",
            ),
        ],
    );
    for strained in [false, true] {
        let mut world = start.state().clone();
        let mut sim = Simulation::new(start.start_date());
        sim.advance_days(&mut world, 51, Some("FRA"));
        let date = sim.clock().date();
        assert!(
            world
                .quote_celestial_decree("FRA", "six_ordinances_decree", date)
                .is_ok()
        );
        if strained {
            world
                .execute(
                    augustus_core::Command::EnactDecision {
                        country: "FRA".into(),
                        decision_id: "strain".into(),
                    },
                    date,
                )
                .unwrap();
        }
        sim.advance_days(&mut world, 31, Some("ENG"));
        assert_eq!(
            world
                .active_celestial_decree()
                .map(|d| d.decree_id.as_str()),
            strained.then_some("six_ordinances_decree")
        );
    }
}
