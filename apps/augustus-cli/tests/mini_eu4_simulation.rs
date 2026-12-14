// SPDX-License-Identifier: GPL-3.0-only

use std::{cell::Cell, fs, path::Path, time::Instant};

use augustus_cli::HeadlessRun;
use augustus_core::{
    Command, GameDate, Money, ProvinceKind, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope,
    SavedGame, Simulation, UnitKind, World,
    debug::protocol::{SessionEvents, SessionRead},
};
use augustus_eu4::{
    assets::validate_eu4_install,
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use serde_json::{Map, Value};
use tempfile::tempdir;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mini_eu4");
const PLAYER: &str = "FRA";
const END: u32 = 51;

fn opening() -> OpeningWorld {
    let start = Instant::now();
    let world = OpeningWorld::load(ROOT).unwrap();
    eprintln!("mini_eu4 load: {:?}", start.elapsed());
    world
}

#[test]
fn original_map_bookmarks_and_single_field_overlay() {
    let install = validate_eu4_install(Path::new(ROOT));
    assert!(install.is_valid(), "{install:?}");
    let first = opening();
    let catalog = first.bookmark_catalog();
    assert_eq!(catalog.bookmarks.len(), 2);
    let default = catalog.default_bookmark().unwrap();
    assert!(default.default);
    assert_eq!(default.name, "MINI_OPENING");
    assert_eq!(first.start_date().to_string(), "1444.11.11");
    let world = first.state();
    assert_eq!(first.map().mapped_province_ids().len(), 6);
    assert!(first.map().adjacent_pairs().contains(&(1, 6)));
    for id in 1..=6 {
        let province = world.province(id).unwrap();
        assert_eq!(province.kind, ProvinceKind::Land);
        assert_eq!(
            province.owner.as_deref(),
            Some(if id <= 3 { PLAYER } else { "ENG" })
        );
    }
    for (tag, border, interior) in [(PLAYER, 4, 5), ("ENG", 1, 2)] {
        let sight = world.visibility_for(Some(tag));
        assert_eq!(sight[border], 2);
        assert!(sight[interior] < 2);
    }
    let base = ContentStack::single_base(ROOT);
    for (date, bookmark) in [(None, Some("MINI_SECOND")), (Some("1453.5.29"), None)] {
        let (later, _) = OpeningWorld::load_requested(&base, date, bookmark, None).unwrap();
        assert_eq!(later.start_date().to_string(), "1453.5.29");
        assert_eq!(
            later.state().province(3).unwrap().owner.as_deref(),
            Some("ENG")
        );
    }

    let overlay = tempdir().unwrap();
    let relative = "history/provinces/1 - Dawn.txt";
    let source = Path::new(ROOT).join(relative);
    let original = fs::read_to_string(&source).unwrap();
    let file = overlay.path().join(relative);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, original.replace("base_tax = 8", "base_tax = 12")).unwrap();
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:tax".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    let modified = OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap();
    assert_eq!(world.province(1).unwrap().development.tax, Some(8));
    assert_eq!(
        modified.state().province(1).unwrap().development.tax,
        Some(12)
    );
    assert_eq!(fs::read_to_string(source).unwrap(), original);
}

// Return the number of accepted commands. Rejections never count as work.
fn orders(day: u32, world: &mut World, date: GameDate) -> usize {
    let country = PLAYER.to_owned();
    let command = match day {
        1 => Command::EnactDecision {
            country,
            decision_id: "ratify_charter".into(),
        },
        2 => Command::StartRecruitment {
            country,
            province: 1,
            kind: UnitKind::Infantry,
        },
        3 | 21 => Command::RecruitGeneral { country },
        4 => Command::SetArmyMaintenance {
            country,
            ratio_permille: 500,
        },
        19 | 30 => {
            let origin = if day == 19 { 2 } else { 1 };
            let army = world
                .armies()
                .values()
                .find(|a| a.country == PLAYER && a.province == origin)
                .unwrap();
            Command::MoveArmy {
                country,
                army_id: army.id(),
                destination: origin + 1,
            }
        }
        20 => {
            let before = world.country(PLAYER).unwrap().finances.clone();
            assert_eq!(before.army_maintenance_permille(), 500);
            assert!(world.recruitment(1).is_some());
            assert!(world.armies().values().any(|a| a.country == PLAYER
                && a.movement.as_ref().is_some_and(|m| m.destination() == 3)));
            let illegal = Command::SetArmyMaintenance {
                country,
                ratio_permille: 1001,
            };
            assert_eq!(
                world.execute(illegal, date).unwrap_err().error_code(),
                "economy.invalid_maintenance_ratio"
            );
            assert_eq!(world.country(PLAYER).unwrap().finances, before);
            return 0;
        }
        END => {
            assert!(world.recruitment(1).is_none());
            assert!(
                world
                    .armies()
                    .values()
                    .any(|a| a.country == PLAYER && a.province == 2 && a.regiments.len() == 1)
            );
            let leaders: Vec<_> = world
                .generals()
                .values()
                .filter(|g| g.country == PLAYER)
                .collect();
            assert_eq!(leaders.len(), 2);
            for g in leaders {
                assert_eq!(g.fire + g.shock + g.maneuver + g.siege, 4);
            }
            return 0;
        }
        _ => return 0,
    };
    world
        .execute(command, date)
        .unwrap_or_else(|e| panic!("{date}: {e}"));
    1
}

#[test]
fn resume_before_two_monthly_settlements() {
    let opening = opening();
    let checkpoint = tempdir().unwrap();
    let path = checkpoint.path().join("november.json");
    let applied = Cell::new(0);
    let report = HeadlessRun {
        start_date: opening.start_date(),
        player: PLAYER,
        content_root: "mini_eu4",
        checkpoint_day: 19,
        compare_on_days: &[20, 21, 30, END],
    }
    .verify(opening.state(), &path, |day, world, date| {
        applied.set(applied.get() + orders(day, world, date));
    })
    .unwrap();
    eprintln!("mini_eu4 verify: {:?}", report.elapsed);
    assert_eq!(report.checkpoint_date.to_string(), "1444.11.30");
    assert_eq!(report.final_date.to_string(), "1445.1.1");
    assert!(report.bytes > 0);
    // Seven in the continuous run, two replayed after the checkpoint.
    assert_eq!(applied.get(), 7 + 2);
    let saved: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(saved["schema_version"], 7);
    assert_eq!(saved["game"]["military"]["general_random"]["count"], 4);
}

fn play() -> Vec<u8> {
    let mut opening = opening();
    let opening_date = opening.start_date();
    let world = opening.state_mut();
    let full = world
        .country_monthly_budget(PLAYER)
        .unwrap()
        .army_maintenance;
    assert!(full > Money::ZERO);
    let mut simulation = Simulation::new(opening_date);
    for day in 1..=END {
        simulation.advance_days(world, 1, Some(PLAYER));
        orders(day, world, simulation.clock().date());
        if day == 20 {
            let settlement = world
                .country(PLAYER)
                .unwrap()
                .finances
                .last_settlement()
                .unwrap();
            // Half slider means 75% of full upkeep, truncated to thousandths.
            assert_eq!(
                settlement.army_maintenance,
                (full * Money::new(75, 2)).trunc_with_scale(3)
            );
        }
    }
    SaveCodec::encode_json(&SaveEnvelope {
        debug_tainted: false,
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini_eu4".into(),
        opening_date,
        game: SavedGame::capture(world, &simulation, PLAYER),
    })
    .unwrap()
}

#[test]
fn two_independent_openings_encode_identically() {
    let first = play();
    assert!(first == play(), "independent save bytes diverged");
    let saved: Value = serde_json::from_slice(&first).unwrap();
    assert_eq!(saved["game"]["military"]["general_random"]["count"], 8);
}

#[test]
fn execute_available_recruitment_quote_verbatim() {
    let mut opening = opening();
    let simulation = Simulation::new(opening.start_date());
    let world = opening.state_mut();
    orders(1, world, simulation.clock().date());
    let menu = SessionRead {
        world,
        simulation: &simulation,
        player: Some(PLAYER),
        events: None,
        status: Value::Null,
        country_name: &str::to_owned,
        province_name: &|id| id.to_string(),
    }
    .legal("province:1", &Map::new())
    .unwrap();
    let action = menu["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["available"] == true && a["kind"] == "start_recruitment")
        .unwrap();
    assert!(world.recruitment(1).is_none());
    SessionEvents::default()
        .execute(
            world,
            &simulation,
            Some(PLAYER),
            action["kind"].as_str().unwrap(),
            action["args"].as_object().unwrap(),
        )
        .unwrap();
    let order = world.recruitment(1).unwrap();
    assert_eq!(order.kind.id(), action["args"]["kind"]);
    assert_eq!(
        serde_json::to_value(order.completes_on).unwrap(),
        action["quote"]["completes_on"]
    );
}
