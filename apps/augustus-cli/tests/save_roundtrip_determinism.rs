use std::collections::BTreeMap;

use augustus_core::{
    BuildingDefinition, CombatRules, Command, Country, Development, GameDate, LandConnection,
    ManpowerRules, MilitaryRules, Money, Province, ProvinceKind, SAVE_SCHEMA_VERSION, SaveCodec,
    SaveCodecError, SavedGame, Simulation, UnitKind, World,
};
use serde_json::json;
use tempfile::tempdir;

fn date() -> GameDate {
    GameDate::new(1444, 11, 11).expect("valid fixture date")
}

fn rules() -> MilitaryRules {
    MilitaryRules {
        infantry_cost: Money::from(10),
        cavalry_cost: Money::from(20),
        infantry_days: 10,
        cavalry_days: 20,
        infantry_speed: Money::from(1),
        cavalry_speed: Money::from(1),
        artillery_cost: Money::from(30),
        artillery_days: 120,
        artillery_speed: Money::from(1),
        recruitment_full_refund_progress: Money::ONE,
        land_maintenance_factor: Money::ZERO,
        monthly_reinforce: Money::ZERO,
        extra_land_reinforce_cost: Money::ZERO,
        supply_base: 6,
        base_land_forcelimit: Money::from(10),
        development_land_forcelimit: Money::from(1),
        land_forcelimit_extra_cost_factor: Money::ZERO,
        goods_land_forcelimit: BTreeMap::new(),
        tax_recruitment_time: Money::ZERO,
        starting_army_size: Money::new(5, 1),
        starting_army_size_at_war: Money::new(5, 1),
        manpower: ManpowerRules {
            base_capacity: 5_000,
            per_development: 100,
            recovery_months: 10,
            minimum_monthly: 1,
            infantry_cost: 1_000,
            cavalry_cost: 1_000,
        },
        combat: CombatRules::baseline(),
    }
}

fn country(tag: &str, capital: u32) -> Country {
    serde_json::from_value(json!({
        "tag": tag,
        "capital": capital,
        "primary_culture": "fixture",
        "religion": "fixture",
        "secondary_religion": null,
        "adm_tech": 3,
        "dip_tech": 3,
        "mil_tech": 3,
        "monarch": null,
        "heir": null,
        "finances": {
            "treasury": "100.000",
            "last_settlement": null,
            "tax_remainder": "0",
            "maintenance_remainder": "0",
            "excess_remainder": "0"
        },
        "manpower": null,
        "military": null
    }))
    .expect("fixture country")
}

fn province(owner: &str) -> Province {
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some(owner.to_owned());
    province.controller = Some(owner.to_owned());
    province.development = Development {
        tax: Some(4),
        production: Some(4),
        manpower: Some(4),
    };
    province
}

fn fixture_world() -> World {
    let market = BuildingDefinition {
        id: "market".to_owned(),
        cost: Money::from(10),
        months: 1,
        tax_modifier: Money::from(1),
        local_production_efficiency: Money::ZERO,
        land_forcelimit: Money::ZERO,
        local_regiment_cost: Money::ZERO,
        regiment_recruit_speed: Money::ZERO,
        fort_level: 0,
        replaces: None,
        constructible: true,
    };
    World::new(
        [country("AAA", 1), country("BBB", 3)],
        BTreeMap::from([
            (1, province("AAA")),
            (2, province("AAA")),
            (3, province("BBB")),
            (4, province("BBB")),
        ]),
        [1, 2, 3, 4],
        [market],
        rules(),
        [
            LandConnection {
                from: 1,
                to: 2,
                distance: 1,
            },
            LandConnection {
                from: 2,
                to: 3,
                distance: 1,
            },
            LandConnection {
                from: 3,
                to: 4,
                distance: 1,
            },
        ],
    )
    .expect("fixture world")
}

fn prepare_game() -> (World, Simulation) {
    let mut world = fixture_world();
    world.spawn_starting_armies();
    let mut simulation = Simulation::new(date());
    let start = simulation.clock().date();
    world
        .execute(
            Command::StartConstruction {
                country: "AAA".to_owned(),
                province: 1,
                building: "market".to_owned(),
            },
            start,
        )
        .expect("construction command");
    world
        .execute(
            Command::StartRecruitment {
                country: "AAA".to_owned(),
                province: 1,
                kind: UnitKind::Infantry,
            },
            start,
        )
        .expect("recruitment command");
    let army_id = world
        .armies()
        .values()
        .find(|army| army.country == "AAA")
        .expect("fixture army")
        .id();
    world
        .execute(
            Command::MoveArmy {
                country: "AAA".to_owned(),
                army_id,
                destination: 2,
            },
            start,
        )
        .expect("movement command");
    world
        .execute(
            Command::DeclareWar {
                attacker: "AAA".to_owned(),
                defender: "BBB".to_owned(),
            },
            start,
        )
        .expect("war command");
    simulation.advance_days(&mut world, 30, Some("AAA"));
    (world, simulation)
}

fn advance(mut world: World, mut simulation: Simulation, days: u32) -> (World, Simulation) {
    simulation.advance_days(&mut world, days, Some("AAA"));
    (world, simulation)
}

fn final_bytes(world: &World, simulation: &Simulation) -> Vec<u8> {
    let envelope = augustus_core::SaveEnvelope {
        debug_tainted: false,
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".to_owned(),
        content_root: "fixture".to_owned(),
        opening_date: date(),
        game: SavedGame::capture(world, simulation, "AAA"),
    };
    SaveCodec::encode_json(&envelope).expect("final save encoding")
}

#[test]
fn save_roundtrip_is_bitwise_deterministic_after_headless_simulation() {
    let (world_a, simulation_a) = prepare_game();
    let (world_a, simulation_a) = advance(world_a, simulation_a, 30);
    let snapshot = SavedGame::capture(&world_a, &simulation_a, "AAA");
    let envelope = augustus_core::SaveEnvelope {
        debug_tainted: false,
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".to_owned(),
        content_root: "fixture".to_owned(),
        opening_date: date(),
        game: snapshot,
    };
    let directory = tempdir().expect("temporary save directory");
    let path = directory.path().join("roundtrip.json");
    SaveCodec::write_atomic(&path, &envelope).expect("atomic fixture save");
    let loaded = SaveCodec::read_file(&path).expect("fixture save read");
    let restored = loaded
        .game
        .restore(&fixture_world())
        .expect("fixture restore");
    let (world_b, simulation_b) = advance(restored.world, restored.simulation, 150);
    let (world_a, simulation_a) = advance(world_a, simulation_a, 150);
    assert_eq!(simulation_a.clock().date(), simulation_b.clock().date());
    assert_eq!(
        final_bytes(&world_a, &simulation_a),
        final_bytes(&world_b, &simulation_b)
    );
}

#[test]
fn save_codec_rejects_unknown_schema_versions_and_corrupt_json() {
    let directory = tempdir().expect("temporary invalid save directory");
    for found in [0, 99] {
        let bytes = json!({"schema_version": found}).to_string();
        let error =
            SaveCodec::decode_json(bytes.as_bytes()).expect_err("unsupported schema must fail");
        assert!(matches!(
            error,
            SaveCodecError::UnsupportedSchemaVersion {
                found: actual,
                expected: SAVE_SCHEMA_VERSION
            } if actual == found
        ));
        let path = directory.path().join(format!("schema-{found}.json"));
        std::fs::write(&path, bytes).expect("invalid schema fixture");
        let error = SaveCodec::read_file(&path).expect_err("file schema must fail");
        assert!(matches!(
            error,
            SaveCodecError::UnsupportedSchemaVersion {
                found: actual,
                expected: SAVE_SCHEMA_VERSION
            } if actual == found
        ));
    }
    let incomplete_current_schema = json!({"schema_version": SAVE_SCHEMA_VERSION}).to_string();
    assert!(matches!(
        SaveCodec::decode_json(incomplete_current_schema.as_bytes()),
        Err(SaveCodecError::Decode(_))
    ));
    assert!(matches!(
        SaveCodec::decode_json(br#"{"schema_version":1,"game":"broken"}"#),
        Err(SaveCodecError::Decode(_))
    ));
}

#[test]
fn static_v1_save_migrates_and_continues_identically_after_resave() {
    let content = fixture_world();
    let bytes = include_bytes!("fixtures/save_schema_v1.json");
    let migrated = SaveCodec::decode_json(bytes).unwrap();
    assert_eq!(migrated.schema_version, SAVE_SCHEMA_VERSION);
    let current = SaveCodec::encode_json(&migrated).unwrap();
    let reloaded = SaveCodec::decode_json(&current).unwrap();
    let left = migrated.game.restore(&content).unwrap();
    let right = reloaded.game.restore(&content).unwrap();
    assert!(left.world.province(1).unwrap().cores.contains("AAA"));
    assert_eq!(
        left.world
            .country("BBB")
            .unwrap()
            .finances
            .army_maintenance_permille(),
        1_000
    );
    let (left_world, left_sim) = advance(left.world, left.simulation, 365);
    let (right_world, right_sim) = advance(right.world, right.simulation, 365);
    assert_eq!(
        final_bytes(&left_world, &left_sim),
        final_bytes(&right_world, &right_sim)
    );
}
