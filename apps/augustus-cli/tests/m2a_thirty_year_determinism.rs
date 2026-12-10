// SPDX-License-Identifier: GPL-3.0-only

use std::{env, fs, path::Path, time::Instant};

use augustus_cli::{HeadlessReport, HeadlessRun};
use augustus_core::{Command, GameDate, SAVE_SCHEMA_VERSION, World};
use augustus_eu4::world::OpeningWorld;

// GameDate uses a 365-day calendar. Compare the 15-year checkpoint and 30-year end.
const COMPARISON_DAYS: &[u32] = &[5_476, 10_950];
const CHECKPOINT_DAY: u32 = 5_475;

fn verify(
    world: &World,
    start_date: GameDate,
    player: &str,
    content_root: &str,
    orders: impl Fn(u32, &mut World, GameDate),
) -> HeadlessReport {
    assert_eq!(start_date, GameDate::new(1444, 11, 11).unwrap());
    assert_eq!(
        start_date.checked_add_days(10_950),
        GameDate::new(1474, 11, 11)
    );
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&scratch).unwrap();
    let directory = tempfile::tempdir_in(&scratch).unwrap();
    let report = HeadlessRun {
        start_date,
        player,
        content_root,
        checkpoint_day: CHECKPOINT_DAY,
        compare_on_days: COMPARISON_DAYS,
    }
    .verify(world, &directory.path().join("thirty-years.json"), orders)
    .expect("30-year simulation must survive a save/restore without divergence");
    assert_eq!(report.checkpoint_date, GameDate::new(1459, 11, 11).unwrap());
    assert_eq!(report.final_date, GameDate::new(1474, 11, 11).unwrap());
    assert_eq!(report.days, 10_950);
    assert!(report.bytes > 0);
    println!(
        "{content_root} simulated {} days in {:?}, with identical {}-byte final saves and {:?}",
        report.days, report.elapsed, report.bytes, report.evolution
    );
    report
}

#[test]
#[ignore = "requires AUGUSTUS_EU4_DIR and runs a full 30-year vanilla campaign"]
fn vanilla_thirty_year_determinism() {
    let game_dir =
        env::var_os("AUGUSTUS_EU4_DIR").expect("set AUGUSTUS_EU4_DIR to the EU4 install");
    let started = Instant::now();
    let opening = OpeningWorld::load(game_dir).expect("load vanilla 1444 start");
    println!(
        "loaded {} countries and {} provinces in {:?}",
        opening.state().countries().len(),
        opening.state().provinces().len(),
        started.elapsed()
    );
    let report = verify(
        opening.state(),
        opening.start_date(),
        "FRA",
        "vanilla",
        |_, _, _| {},
    );
    assert!(report.evolution.wars > 0);
    assert!(report.evolution.alliance_activity > 0);
    assert!(report.evolution.multilateral_war_activity > 0);
    assert!(report.evolution.separate_peace_activity > 0);
    assert!(report.evolution.coalition_activity > 0);
    println!("vanilla total including load: {:?}", started.elapsed());
}

#[test]
fn synthetic_thirty_year_determinism() {
    let start = GameDate::new(1444, 11, 11).unwrap();
    let player = "AAA";
    let content = synthetic::world(start);
    let report = verify(&content, start, player, "synthetic", |day, world, date| {
        let country = || player.to_owned();
        let mut order = |command| {
            world.execute(command, date).expect("scripted player order");
        };
        match day {
            0 => {
                order(Command::SetArmyMaintenance {
                    country: country(),
                    ratio_permille: 500,
                });
                order(Command::BoostStability { country: country() });
                order(Command::StartCoring {
                    country: country(),
                    province: 2,
                });
                order(Command::StartConstruction {
                    country: country(),
                    province: 1,
                    building: "temple".to_owned(),
                });
                order(Command::TakeLoan { country: country() });
                assert_eq!(world.country(player).unwrap().finances.loans().len(), 1);
            }
            31 => {
                let loan_id = world.country(player).unwrap().finances.loans()[0].id;
                world
                    .execute(
                        Command::RepayLoan {
                            country: country(),
                            loan_id,
                        },
                        date,
                    )
                    .expect("repay player loan");
                assert!(world.country(player).unwrap().finances.loans().is_empty());
            }
            4_001 => order(Command::SetArmyMaintenance {
                country: country(),
                ratio_permille: 800,
            }),
            _ => {}
        }
    });
    assert!(report.evolution.buildings_completed > 0);
    assert!(report.evolution.cores_completed > 0);
    assert!(report.evolution.maintenance_changes >= 2);
    assert!(report.evolution.wars > 0);
    assert!(report.evolution.alliance_activity > 0);
    assert!(report.evolution.multilateral_war_activity > 0);
}

#[test]
fn synthetic_year_fifteen_savecodec_v3_checkpoint() {
    let start = GameDate::new(1444, 11, 11).unwrap();
    let report = verify(
        &synthetic::world_with_separate_peace(start),
        start,
        "AAA",
        "synthetic-separate-peace",
        |day, world, _| {
            if day == 1 {
                assert!(world.truce_between("BBB", "EEE").is_some());
                assert!(world.at_war("BBB", "DDD"));
            }
        },
    );
    assert!(report.evolution.separate_peace_activity > 0);
    assert_eq!(SAVE_SCHEMA_VERSION, 3);
    assert_eq!(report.checkpoint_date, GameDate::new(1459, 11, 11).unwrap());
    assert_eq!(report.final_date, GameDate::new(1474, 11, 11).unwrap());
    assert!(report.bytes > 0);
}

#[test]
fn synthetic_coalition_activity_is_real() {
    let start = GameDate::new(1444, 11, 11).unwrap();
    let report = verify(
        &synthetic::coalition_world(start),
        start,
        "AAA",
        "synthetic-coalition",
        |_, _, _| {},
    );
    assert!(report.evolution.coalition_activity > 0);
}

mod synthetic {
    use std::collections::BTreeMap;

    use augustus_core::{
        BuildingDefinition, CombatRules, Command, Country, Development, DiplomacyState,
        EconomyRules, GameDate, LandConnection, ManpowerRules, MilitaryRules, Money,
        OpinionModifier, OpinionModifierKind, Province, ProvinceKind, World,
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

    pub fn coalition_world(date: GameDate) -> World {
        let world = world(date);
        let mut diplomacy = world.diplomacy().clone();
        diplomacy.add_opinion_modifier(
            "BBB",
            "AAA",
            OpinionModifier {
                kind: OpinionModifierKind::AggressiveExpansion,
                value_milli: -100_000,
                yearly_decay_milli: 0,
                max_abs_milli: 100_000,
            },
        );
        world.with_diplomacy(diplomacy)
    }

    pub fn world(date: GameDate) -> World {
        build_world(date, false)
    }

    pub fn world_with_separate_peace(date: GameDate) -> World {
        build_world(date, true)
    }

    fn build_world(date: GameDate, separate_peace: bool) -> World {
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
                    if separate_peace && id == 5 {
                        // EEE occupies a third of BBB's development and can negotiate separately.
                        province.controller = Some("EEE".to_owned());
                    }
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
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_alliance("BBB", "CCC");
        if separate_peace {
            diplomacy.add_alliance("DDD", "EEE");
        }
        diplomacy.add_opinion_modifier(
            "EEE",
            "DDD",
            OpinionModifier {
                kind: OpinionModifierKind::ImprovedRelations,
                value_milli: 100_000,
                yearly_decay_milli: 0,
                max_abs_milli: 100_000,
            },
        );
        world = world.with_diplomacy(diplomacy);
        if separate_peace {
            world
                .execute(
                    Command::DeclareWarWithOptions {
                        attacker: "BBB".to_owned(),
                        defender: "DDD".to_owned(),
                        cb: None,
                        call_allies: Vec::new(),
                    },
                    date,
                )
                .expect("start a war with an occupied province and an opposing ally");
            let quote = world
                .quote_peace_order("BBB", "EEE", Default::default(), date)
                .expect("quote separate peace with the occupying ally");
            assert!(quote.accepted && quote.score_milli <= -25_000);
        }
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
}
