// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{AutonomyAction, Command, EventKind, GameDate, UnitKind};
use augustus_core::{EventSink, ModifierKey, debug::protocol::command_args};

pub(crate) fn game(enabled: bool) -> RunningGame {
    let date = GameDate::new(1444, 11, 11).unwrap();
    RunningGame::new(
        world(date),
        Simulation::new(date),
        "AAA".into(),
        "synthetic".into(),
        enabled,
    )
}

fn args(value: &Value) -> &Map<String, Value> {
    value.as_object().unwrap()
}

#[test]
fn all_command_variants_use_godot_arguments_and_pass_through_core_failures() {
    let a = || "AAA".to_owned();
    let b = || "BBB".to_owned();
    let empty = || json!({});
    let province = || json!({"province_id":2});
    let army = || json!({"army_id":9000});
    let cases = [
        (
            "boost_stability",
            empty(),
            Command::BoostStability { country: a() },
        ),
        (
            "start_coring",
            province(),
            Command::StartCoring {
                country: a(),
                province: 2,
            },
        ),
        (
            "cancel_coring",
            province(),
            Command::CancelCoring {
                country: a(),
                province: 2,
            },
        ),
        (
            "change_autonomy",
            json!({"province_id":2,"action":"raise"}),
            Command::ChangeAutonomy {
                country: a(),
                province: 2,
                action: AutonomyAction::Raise,
            },
        ),
        (
            "start_construction",
            json!({"province_id":2,"building":"temple"}),
            Command::StartConstruction {
                country: a(),
                province: 2,
                building: "temple".into(),
            },
        ),
        (
            "start_recruitment",
            json!({"province_id":2,"kind":"infantry"}),
            Command::StartRecruitment {
                country: a(),
                province: 2,
                kind: UnitKind::Infantry,
            },
        ),
        (
            "cancel_recruitment",
            json!({"province_id":2,"order_id":4294967297u64}),
            Command::CancelRecruitment {
                country: a(),
                province: 2,
                order_id: 4294967297,
            },
        ),
        (
            "move_army",
            json!({"army_id":9000,"destination":2}),
            Command::MoveArmy {
                country: a(),
                army_id: 9000,
                destination: 2,
            },
        ),
        (
            "stop_army",
            army(),
            Command::StopArmy {
                country: a(),
                army_id: 9000,
            },
        ),
        (
            "retreat_army",
            army(),
            Command::RetreatArmy {
                country: a(),
                army_id: 9000,
            },
        ),
        (
            "merge_armies",
            json!({"target":9000,"sources":[9002,9001]}),
            Command::MergeArmies {
                country: a(),
                target: 9000,
                sources: vec![9002, 9001],
            },
        ),
        (
            "split_army",
            json!({"army_id":9000,"count":1}),
            Command::SplitArmy {
                country: a(),
                army_id: 9000,
                count: 1,
            },
        ),
        (
            "disband_army",
            army(),
            Command::DisbandArmy {
                country: a(),
                army_id: 9000,
            },
        ),
        (
            "declare_war",
            json!({"defender":"BBB"}),
            Command::DeclareWar {
                attacker: a(),
                defender: b(),
            },
        ),
        (
            "set_fort_mothballed",
            json!({"province_id":2,"mothballed":true}),
            Command::SetFortMothballed {
                country: a(),
                province: 2,
                mothballed: true,
            },
        ),
        (
            "set_army_maintenance",
            json!({"ratio_permille":500}),
            Command::SetArmyMaintenance {
                country: a(),
                ratio_permille: 500,
            },
        ),
        ("take_loan", empty(), Command::TakeLoan { country: a() }),
        (
            "repay_loan",
            json!({"loan_id":9000}),
            Command::RepayLoan {
                country: a(),
                loan_id: 9000,
            },
        ),
        (
            "declare_bankruptcy",
            empty(),
            Command::DeclareBankruptcy { country: a() },
        ),
        (
            "make_peace",
            json!({"target":"BBB"}),
            Command::MakePeace {
                proposer: a(),
                target: b(),
                provinces: vec![],
            },
        ),
        (
            "make_peace",
            json!({"target":"BBB","provinces":[5,4,5],"ducats_loans":2}),
            Command::MakePeaceWithDucats {
                proposer: a(),
                target: b(),
                provinces: vec![4, 5],
                ducats_loans: 2,
            },
        ),
    ];
    for (kind, parameters, expected) in cases {
        let mut game = game(false);
        assert_eq!(
            command_args::decode(kind, args(&parameters), "AAA").unwrap(),
            expected
        );
        let mut world = game.world.clone();
        let mut sink = EventSink::default();
        let baseline =
            world.execute_with_events(expected, game.simulation.clock().date(), Some(&mut sink));
        match (game.execute(kind, args(&parameters)), baseline) {
            (Ok(reply), Ok(_)) => assert_eq!(
                reply.events,
                sink.query(0, None, None).cloned().collect::<Vec<_>>(),
                "{kind}"
            ),
            (Err(actual), Err(expected)) => {
                assert_eq!(actual.code, expected.error_code(), "{kind}")
            }
            _ => panic!("{kind} disagrees with the core command"),
        }
    }
    for parameters in [
        json!({"province":2}),
        json!({"province_id":-2}),
        json!({"province_id":2.0}),
    ] {
        assert_eq!(
            game(false)
                .execute("start_coring", args(&parameters))
                .err()
                .unwrap()
                .code,
            "command.invalid_argument"
        );
    }
}

#[test]
fn five_year_observe_act_and_feedback_loop_survives_save_load() {
    let mut game = game(false);
    let before = game.observe();
    assert_eq!(before["player"]["tag"], "AAA");
    assert_eq!(before["uncored_provinces"][0]["province_id"], 2);
    assert!(
        before["hints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hint| hint["code"] == "province.uncored")
    );
    for (parameters, expected) in [
        (
            json!({"key":"global_tax_modifier"}),
            json!(
                game.world
                    .country_modifier_breakdown("AAA", ModifierKey::GlobalTaxModifier)
                    .unwrap()
            ),
        ),
        (
            json!({"key":"core_creation_cost","province_id":2}),
            json!(
                game.world
                    .province_modifier_breakdown(2, ModifierKey::CoreCreationCost)
                    .unwrap()
            ),
        ),
    ] {
        assert_eq!(
            game.query("modifiers", args(&parameters)).unwrap(),
            expected
        );
    }
    let quotes = game.legal("province:2", args(&json!({}))).unwrap();
    assert_eq!(quotes["actions"][0]["kind"], "start_coring");
    assert_eq!(quotes["actions"][0]["available"], true);
    assert!(quotes["actions"][0]["quote"]["adm"].as_u64().unwrap() > 0);
    assert_eq!(
        game.legal("province:1", args(&json!({}))).unwrap()["actions"][0]["error_code"],
        game.execute("start_coring", args(&json!({"province_id":1})))
            .err()
            .unwrap()
            .code
    );
    for index in 0..2 {
        let action = &quotes["actions"][index];
        game.execute(action["kind"].as_str().unwrap(), args(&action["args"]))
            .unwrap();
    }
    let loan = game.execute("take_loan", args(&json!({}))).unwrap();
    assert!(matches!(loan.events[0].kind, EventKind::LoanTaken { .. }));
    let stability = game.legal("country", args(&json!({}))).unwrap();
    assert_eq!(stability["actions"][0]["available"], true);
    game.execute("boost_stability", args(&json!({}))).unwrap();
    let war = game
        .execute("declare_war", args(&json!({"defender":"BBB"})))
        .unwrap();
    assert!(matches!(war.events[0].kind, EventKind::WarDeclared { .. }));
    assert_eq!(game.observe()["wars"][0]["defender"], "BBB");
    let advance = game
        .advance(
            1_000,
            &[EventType::BuildingCompleted, EventType::CoreCompleted],
        )
        .unwrap();
    let advanced = advance.data["days"].as_u64().unwrap() as u32;
    assert!(advanced < 1000);
    assert!(matches!(
        advance.data["stop_reason"].as_str(),
        Some("building_completed" | "core_completed")
    ));
    assert_eq!(
        advance.events.last().unwrap().date,
        game.simulation.clock().date()
    );
    let poll = game.poll(
        war.events[0].seq,
        0,
        Some("AAA"),
        &[EventType::BuildingCompleted, EventType::CoreCompleted],
    );
    assert!(!poll.events.is_empty());
    assert!(poll.events.iter().all(|e| matches!(&e.kind, EventKind::BuildingCompleted { country, .. } | EventKind::CoreCompleted { country, .. } if country == "AAA")));
    let ai = game.poll(0, 0, Some("BBB"), &[]);
    assert!(!ai.data["ai_decisions"].as_array().unwrap().is_empty());
    assert_eq!(
        game.poll(0, game.history.ai_seq, Some("BBB"), &[]).data["ai_decisions"],
        json!([])
    );
    if game.world.at_war("AAA", "BBB") {
        let offer = game
            .legal("war:BBB", args(&json!({"ducats_loans": 5})))
            .unwrap();
        let offer = &offer["actions"][1];
        if offer["available"] == false {
            assert_eq!(
                offer["error_code"],
                game.execute("make_peace", args(&offer["args"]))
                    .err()
                    .unwrap()
                    .code
            );
        }
        game.execute("make_peace", args(&json!({"target":"BBB"})))
            .unwrap();
    }
    let directory = tempfile::tempdir().unwrap();
    let save = directory.path().join("midpoint.json");
    game.save(&save).unwrap();
    let checkpoint = game.query("clock", args(&json!({}))).unwrap();
    let remainder = 5 * 365 - advanced;
    game.advance(remainder, &[]).unwrap();
    let final_path = directory.path().join("final.json");
    game.save(&final_path).unwrap();
    game.load(&save).unwrap();
    assert_eq!(game.query("clock", args(&json!({}))).unwrap(), checkpoint);
    assert_eq!(game.poll(0, 0, None, &[]).data["latest_seq"], 0);
    assert_eq!(
        game.advance(remainder, &[]).unwrap().data["clock"]["date"],
        "1449.11.11"
    );
    let resumed = directory.path().join("resumed.json");
    game.save(&resumed).unwrap();
    assert_eq!(
        std::fs::read(final_path).unwrap(),
        std::fs::read(resumed).unwrap()
    );
}

#[test]
fn debug_gate_and_taint_survive_loading_in_a_normal_session() {
    let empty = Map::new();
    let mut normal = game(false);
    assert_eq!(
        normal
            .debug_exec(Some("invalid"), None, &empty)
            .err()
            .unwrap()
            .code,
        "debug.disabled"
    );
    let mut debug = game(true);
    assert_eq!(
        debug.debug_exec(Some("help"), None, &empty).unwrap().data["debug_tainted"],
        false
    );
    assert_eq!(
        debug
            .debug_exec(Some("cash 100"), None, &empty)
            .unwrap()
            .data["debug_tainted"],
        true
    );
    assert_eq!(
        debug
            .debug_exec(
                None,
                Some("add_power"),
                args(&json!({"kind":"adm","amount":200}))
            )
            .unwrap()
            .data["debug_tainted"],
        true
    );
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tainted.json");
    debug.save(&path).unwrap();
    assert_eq!(normal.load(&path).unwrap()["debug_tainted"], true);
    assert_eq!(normal.status()["debug_enabled"], false);
    normal.save(&path).unwrap();
    assert!(SaveCodec::read_file(&path).unwrap().debug_tainted);
    assert!(
        augustus_cli::read_headless_save(&path, false)
            .unwrap_err()
            .to_string()
            .starts_with("save.debug_tainted:")
    );
    assert!(
        augustus_cli::read_headless_save(&path, true)
            .unwrap()
            .debug_tainted
    );
}

use std::collections::BTreeMap;

use augustus_core::{
    BuildingDefinition, CombatRules, Country, Development, EconomyRules, LandConnection,
    ManpowerRules, MilitaryRules, Money, Province, ProvinceKind, World,
};
use serde_json::json;

fn building(id: &str, tax: Money, production: Money, fort_level: u32) -> BuildingDefinition {
    BuildingDefinition {
        id: id.to_owned(),
        cost: Money::from(if fort_level == 0 { 40 } else { 100 }),
        months: 12,
        tax_modifier: tax,
        local_production_efficiency: production,
        land_forcelimit: Money::ZERO,
        local_regiment_cost: Money::ZERO,
        regiment_recruit_speed: Money::ZERO,
        fort_level,
        replaces: None,
        constructible: true,
    }
}

fn world(date: GameDate) -> World {
    let profiles = [
        ("AAA", 5, 170, "cloth"),
        ("BBB", 10, 450, "iron"),
        ("CCC", 2, 25, "grain"),
        ("DDD", 3, 5, "grain"),
        ("EEE", 4, 90, "iron"),
        ("FFF", 8, 250, "silk"),
    ];
    let mut provinces = BTreeMap::new();
    let countries = (1..=18)
        .step_by(3)
        .zip(profiles)
        .map(|(capital, (tag, development, treasury, good))| {
            let mut country = Country::new(tag);
            country.capital = Some(capital);
            country.mil_tech = Some(3);
            country.monarch_power.adm = 500;
            country.finances = serde_json::from_value(json!({
                "treasury": treasury.to_string(),
                "tax_remainder": "0",
            }))
            .expect("fixture finances");
            for id in capital..capital + 3 {
                let mut province = Province::new(ProvinceKind::Land);
                province.owner = Some(tag.to_owned());
                province.controller = province.owner.clone();
                province.development = Development {
                    tax: Some(development),
                    production: Some(development),
                    manpower: Some(development),
                };
                province.trade_good = Some(good.to_owned());
                if id != 2 && id != 11 {
                    province.cores.insert(tag.to_owned());
                } else {
                    province.local_autonomy_milli = 50_000;
                }
                if tag == "EEE" {
                    province.buildings.insert("fort_15th".to_owned());
                }
                provinces.insert(id, province);
            }
            country
        })
        .collect::<Vec<_>>();
    let military = MilitaryRules {
        infantry_cost: Money::from(10),
        cavalry_cost: Money::from(25),
        infantry_days: 45,
        cavalry_days: 60,
        infantry_speed: Money::ONE,
        cavalry_speed: Money::ONE,
        artillery_cost: Money::from(30),
        artillery_days: 120,
        artillery_speed: Money::ONE,
        recruitment_full_refund_progress: Money::new(1, 1),
        land_maintenance_factor: Money::new(2, 1),
        monthly_reinforce: Money::new(1, 1),
        extra_land_reinforce_cost: Money::from(2),
        supply_base: 8,
        base_land_forcelimit: Money::from(3),
        development_land_forcelimit: Money::new(1, 1),
        land_forcelimit_extra_cost_factor: Money::ONE,
        goods_land_forcelimit: BTreeMap::new(),
        tax_recruitment_time: Money::ZERO,
        starting_army_size: Money::new(7, 1),
        starting_army_size_at_war: Money::new(7, 1),
        manpower: ManpowerRules {
            base_capacity: 5_000,
            per_development: 100,
            recovery_months: 120,
            minimum_monthly: 1,
            infantry_cost: 1_000,
            cavalry_cost: 1_000,
        },
        combat: CombatRules::baseline(),
    };
    let buildings = [
        building("temple", Money::new(4, 1), Money::ZERO, 0),
        building("workshop", Money::ZERO, Money::new(5, 1), 0),
        building("fort_15th", Money::ZERO, Money::ZERO, 2),
    ];
    let connections = (1..=18).map(|from| LandConnection {
        from,
        to: from % 18 + 1,
        distance: 7,
    });
    let mut world = World::new(
        countries,
        provinces,
        1..=18,
        buildings,
        military,
        connections,
    )
    .expect("construct fixture world")
    .with_economy_rules(EconomyRules {
        trade_good_prices: BTreeMap::from([
            ("grain".to_owned(), Money::from(2)),
            ("iron".to_owned(), Money::from(3)),
            ("cloth".to_owned(), Money::from(4)),
            ("silk".to_owned(), Money::from(5)),
        ]),
        ..EconomyRules::default()
    });
    world.spawn_starting_armies();
    world
        .execute(
            Command::TakeLoan {
                country: "DDD".to_owned(),
            },
            date,
        )
        .expect("fund indebted starting country");
    world
}

#[test]
fn observer_advances_ai_and_survives_save_load() {
    let mut game = game(true);
    assert!(game.debug_exec(Some("observe"), None, &Map::new()).is_ok());
    let result = game.advance(30, &[]).unwrap();
    assert_eq!(result.data["days"], 30);
    let decisions = game.poll(0, 0, None, &[]).data["ai_decisions"].clone();
    for country in ["AAA", "BBB"] {
        assert!(
            decisions
                .as_array()
                .unwrap()
                .iter()
                .any(|record| record["decision"]["country"] == country)
        );
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("observe.augustus");
    game.save(&path).unwrap();
    assert!(game.load(&path).unwrap()["country"].is_null());
}
