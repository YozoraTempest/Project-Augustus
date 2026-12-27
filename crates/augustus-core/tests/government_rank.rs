// SPDX-License-Identifier: GPL-3.0-only

#[path = "common/military.rs"]
mod common;

use augustus_core::{
    Command, Country, GameDate, GovernmentDef, GovernmentPublic, GovernmentRankDef,
    GovernmentRankUpgrade, GovernmentReformBlock as Block, GovernmentRules, Province, ProvinceKind,
    Simulation, World,
    debug::protocol::{SessionRead, command_args::decode},
};
use serde_json::{Map, Value};

fn fixture(prestige: i32, development: u32) -> World {
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    country.prestige_milli = prestige;
    country.government = Some(GovernmentPublic {
        kind: "guild".into(),
        base_rank: 1,
        slots: vec![],
        legacy: None,
    });
    let mut land = Province::new(ProvinceKind::Land);
    land.owner = Some("AAA".into());
    land.controller = land.owner.clone();
    land.development.tax = Some(development - 2);
    land.development.production = Some(1);
    land.development.manpower = Some(1);
    let mut rules = GovernmentRules {
        max_rank: Some(3),
        ..Default::default()
    };
    rules.governments.insert(
        "guild".into(),
        GovernmentDef {
            id: "guild".into(),
            ..Default::default()
        },
    );
    for rank in [2, 3] {
        rules.ranks.insert(
            rank,
            GovernmentRankDef {
                rank,
                modifiers: vec![],
                power_values: vec![],
                unsupported_modifiers: vec![],
            },
        );
        rules.rank_upgrades.insert(
            rank,
            GovernmentRankUpgrade {
                min_development: 17,
                min_prestige_milli: 91_500,
                prestige_gain_milli: 12_000,
            },
        );
    }
    World::new(
        [country],
        [(1, land)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_government_rules(rules)
}

#[test]
fn upgrade_rechecks_the_quote_and_applies_a_single_rank_and_capped_prestige() {
    let date = GameDate::new(1450, 3, 1).unwrap();
    let quote = |world: &World| world.quote_government_rank_upgrade("AAA", date).unwrap();
    let mut world = fixture(91_500, 17);
    assert_eq!(
        quote(&fixture(91_499, 17)).reason,
        Some(Block::RankPrestige)
    );
    assert_eq!(
        quote(&fixture(91_500, 16)).reason,
        Some(Block::RankDevelopment)
    );
    let mut expected = quote(&world);
    assert_eq!(expected.reason, None);
    let command = |expected| Command::UpgradeGovernmentRank {
        country: "AAA".into(),
        expected,
    };
    let valid = command(expected.clone());
    expected.prestige_gain_milli += 1;
    assert_eq!(
        world
            .execute(command(expected), date)
            .unwrap_err()
            .error_code(),
        "government.quote_changed"
    );
    assert_eq!(world.effective_rank("AAA"), Some(1));
    world.execute(valid.clone(), date).unwrap();
    assert_eq!(world.country("AAA").unwrap().prestige_milli, 100_000);
    assert!(world.execute(valid, date).is_err());
    assert_eq!(world.effective_rank("AAA"), Some(2));
}

#[test]
fn government_menu_rank_quotes_respect_control_and_development_on_submission() {
    let date = GameDate::new(1450, 3, 1).unwrap();
    let simulation = Simulation::new(date);
    let upgrade = |world: &World| {
        let menu = SessionRead {
            world,
            simulation: &simulation,
            player: Some("AAA"),
            events: None,
            status: Value::Null,
            country_name: &str::to_owned,
            province_name: &|id| id.to_string(),
        }
        .legal("government", &Map::new())
        .unwrap();
        menu["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["kind"] == "upgrade_government_rank")
            .unwrap()
            .clone()
    };
    let mut world = fixture(91_500, 17);
    let row = upgrade(&world);
    assert_eq!(row["available"], true);
    let kind = row["kind"].as_str().unwrap();
    let args = row["args"].as_object().unwrap();
    assert_eq!(
        decode(kind, args, "BBB").unwrap_err().code,
        "government.no_permission"
    );
    let order = decode(kind, args, "AAA").unwrap();
    assert_eq!(order.actor_country(), "AAA");
    let mut blocked = fixture(91_500, 16);
    let unavailable = upgrade(&blocked);
    assert_eq!(unavailable["available"], false);
    assert_eq!(unavailable["error_code"], "government.rank_development");
    let blocked_order = decode(kind, unavailable["args"].as_object().unwrap(), "AAA").unwrap();
    assert_eq!(
        blocked
            .execute(blocked_order, date)
            .unwrap_err()
            .error_code(),
        "government.rank_development"
    );
    world.execute(order, date).unwrap();
    assert_eq!(world.effective_rank("AAA"), Some(2));
}

#[test]
fn absent_rules_and_imperial_limits_block_the_same_upgrade() {
    let date = GameDate::new(1450, 3, 1).unwrap();
    let world = fixture(91_500, 17);
    let mut rules = world.government_rules().clone();
    rules.rank_upgrades.clear();
    let missing = world.clone().with_government_rules(rules);
    assert_eq!(
        missing
            .quote_government_rank_upgrade("AAA", date)
            .unwrap_err()
            .error_code(),
        "government.rank_undefined"
    );
    let mut hre = world.hre().clone();
    hre.dissolved = false;
    hre.emperor = Some("AAA".into());
    let member = world.with_hre(Default::default(), hre.clone());
    let quote = |world: &World| world.quote_government_rank_upgrade("AAA", date).unwrap();
    assert_eq!(quote(&member).reason, Some(Block::RankHre));
    hre.electors.insert("AAA".into());
    let mut elector = member.with_hre(Default::default(), hre);
    let expected = quote(&elector);
    assert_eq!(expected.reason, None);
    elector
        .execute(
            Command::UpgradeGovernmentRank {
                country: "AAA".into(),
                expected,
            },
            date,
        )
        .unwrap();
    assert_eq!(quote(&elector).reason, Some(Block::RankHreElector));
}
