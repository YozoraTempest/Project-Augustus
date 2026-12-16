// SPDX-License-Identifier: GPL-3.0-only

use std::{cell::Cell, fs, path::Path, time::Instant};

use augustus_cli::HeadlessRun;
use augustus_core::{
    Command, DirtyDomains, GameDate, GovernmentReformAction, GovernmentReformBlock, ModifierKey,
    ModifierSource, Money, PoliticsRules, ProvinceKind, SAVE_SCHEMA_VERSION, SaveCodec,
    SaveEnvelope, SavedGame, Simulation, UnitKind, World,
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
    let envelope = SaveCodec::decode_json(&fs::read(path).unwrap()).unwrap();
    assert_eq!(envelope.schema_version, SAVE_SCHEMA_VERSION);
    assert_eq!(envelope.module_id, "eu4");
    assert_eq!(envelope.opening_date, opening.start_date());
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

const GOVERNMENT_DEFINES: &str = r#"
NDefines.NGovernment = {
    GOVERNMENT_REFORM_BASE_COST = 15.0,
    GOVERNMENT_REFORM_COST_INCREASE = 5.0,
    GOVERNMENT_REFORM_YEARLY_BASE_PROGRESS = 7.0,
    GOVERNMENT_REFORM_CHANGE_PROGRESS_COST = 6.0,
}
"#;

const GOVERNMENT_DECLARATIONS: &str = r#"
monarchy = {
    basic_reform = crown_mechanic
    reform_levels = {
        crown = { reforms = { alpha_reform beta_reform crown_alt growth_zero_reform } }
        council = { reforms = { gamma_reform delta_reform } }
    }
    exclusive_reforms = { alpha_reform beta_reform }
    legacy_government = { legacy_alpha }
}
"#;

const GOVERNMENT_REFORMS: &str = r#"
defaults_reform = {
    allow_normal_conversion = yes
    lock_level_when_selected = no
    fixed_rank = 0
}
crown_mechanic = {
    basic_reform = yes
    monarchy = yes
}
alpha_reform = {
    icon = "alpha"
    allow_normal_conversion = yes
    fixed_rank = 2
    modifiers = { max_absolutism = -5 }
    custom_attributes = { crown_privilege = yes }
}
beta_reform = {
    icon = "beta"
    allow_normal_conversion = yes
    fixed_rank = 2
    modifiers = { max_absolutism = -6 }
    custom_attributes = { beta_privilege = yes }
}
crown_alt = {
    icon = "alt"
    lock_level_when_selected = yes
    modifiers = { max_absolutism = -1 }
}
gamma_reform = {
    icon = "gamma"
    allow_normal_conversion = yes
    lock_level_when_selected = no
}
delta_reform = { icon = "delta" }
legacy_alpha = {
    icon = "legacy"
    legacy_government = yes
}
growth_zero_reform = {
    icon = "growth_zero"
    modifiers = {
        reform_progress_growth = -1
        monthly_reform_progress = 2
    }
}
"#;

const GOVERNMENT_RANKS: &str = r#"
2 = { max_absolutism = 2 }
3 = { max_absolutism = 4 }
"#;

const AUTONOMOUS_PROVINCE: &str = r#"
owner = ENG
controller = ENG
add_core = ENG
base_tax = 8
base_production = 6
base_manpower = 5
trade_goods = reed
local_autonomy = 100
"#;

fn government_opening(fra_reform: &str, eng_reform: &str) -> OpeningWorld {
    let overlay = tempdir().unwrap();
    let write = |relative: &str, text: &str| {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write("common/defines/government.lua", GOVERNMENT_DEFINES);
    write("common/governments/mini.txt", GOVERNMENT_DECLARATIONS);
    write("common/government_reforms/mini.txt", GOVERNMENT_REFORMS);
    write("common/government_ranks/mini.txt", GOVERNMENT_RANKS);
    write(
        "history/countries/FRA - Fen.txt",
        &format!(
            "government = monarchy\nadd_government_reform = {fra_reform}\ncapital = 2\ntechnology_group = belt\n"
        ),
    );
    write(
        "history/countries/ENG - Ember.txt",
        &format!(
            "government = monarchy\nadd_government_reform = {eng_reform}\ncapital = 5\ntechnology_group = belt\n"
        ),
    );
    write("history/provinces/4 - Rose.txt", AUTONOMOUS_PROVINCE);
    write("history/provinces/6 - Moss.txt", AUTONOMOUS_PROVINCE);
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:government_fixture".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

fn progress_state(world: &World, tag: &str) -> (i64, i64) {
    (
        world.country(tag).unwrap().reform_progress_milli,
        world.government_history(tag).unwrap().remainder,
    )
}

fn fixed_autonomy(world: World) -> World {
    world.with_politics_rules(PoliticsRules {
        autonomy_peace_decay_milli: 0,
        ..Default::default()
    })
}

fn government_source_count(world: &World, tag: &str, key: ModifierKey) -> usize {
    world
        .country_modifier_breakdown(tag, key)
        .unwrap()
        .entries
        .into_iter()
        .filter(|entry| matches!(entry.source, ModifierSource::GovernmentReform { .. }))
        .count()
}

#[test]
fn monthly_government_progress_tracks_autonomy_and_roundtrips_through_continuation() {
    let opening = government_opening("alpha_reform", "beta_reform");
    let start = opening.start_date();
    let mut world = fixed_autonomy(opening.state().clone());
    assert_eq!(world.government_invariant_violations(), Vec::new());
    let fra = world.government("FRA").unwrap();
    assert_eq!(fra.kind, "monarchy");
    assert_eq!(fra.base_rank, 2);
    assert_eq!(fra.slots, [Some("alpha_reform".into()), None]);
    assert_eq!(world.effective_rank("FRA"), Some(2));
    assert_eq!(world.reform_level("FRA"), Some(1));
    assert_eq!(
        world.government_history("FRA").unwrap().opened,
        ["crown".to_owned()].into()
    );
    assert!(
        world
            .government_history("FRA")
            .unwrap()
            .ever
            .contains("alpha_reform")
    );
    assert!(
        world
            .government_history("FRA")
            .unwrap()
            .ever
            .contains("crown_mechanic")
    );
    assert_eq!(world.has_attribute("FRA", "crown_privilege"), Some(true));
    assert_eq!(world.has_attribute("FRA", "beta_privilege"), Some(false));
    assert_eq!(world.has_attribute("ENG", "crown_privilege"), Some(false));
    assert_eq!(
        government_source_count(&world, "FRA", ModifierKey::MaxAbsolutism),
        1
    );
    assert_eq!(
        government_source_count(&world, "ENG", ModifierKey::MaxAbsolutism),
        1
    );
    let max_abs = world
        .country_modifier_breakdown("FRA", ModifierKey::MaxAbsolutism)
        .unwrap();
    assert!(max_abs.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::GovernmentReform {
                id: "alpha_reform".into(),
            }
            && entry.value == augustus_core::ModifierValue::Flat(Money::from(-5))
    }));
    assert!(max_abs.entries.iter().any(|entry| {
        entry.source == ModifierSource::GovernmentRank { rank: 2 }
            && entry.value == augustus_core::ModifierValue::Flat(Money::from(2))
    }));

    let quote_fra = world.quote_government_reform("FRA", "gamma_reform", start, Some(&["FRA"]));
    assert_eq!(quote_fra.action, Some(GovernmentReformAction::Advance));
    assert_eq!(quote_fra.cost_milli, Some(15_000));
    assert_eq!(
        quote_fra.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    assert_eq!(quote_fra.months_to_afford, Some(26));
    assert_eq!(
        quote_fra.expected_date,
        Some(GameDate::new(1447, 1, 1).unwrap())
    );
    let quote_eng = world.quote_government_reform("ENG", "gamma_reform", start, Some(&["FRA"]));
    assert_eq!(quote_eng.action, Some(GovernmentReformAction::Advance));
    assert_eq!(quote_eng.cost_milli, Some(15_000));
    assert_eq!(quote_eng.months_to_afford, Some(43));
    assert_eq!(
        quote_eng.expected_date,
        Some(GameDate::new(1448, 6, 1).unwrap())
    );
    assert!(quote_fra.months_to_afford < quote_eng.months_to_afford);

    let target = GameDate::new(1447, 1, 1).unwrap();
    let mut simulation = Simulation::new(start);
    let mid = start.checked_add_days(19).unwrap();
    simulation.advance_days(&mut world, 19, None);
    assert_eq!(simulation.clock().date(), mid);
    assert!(
        !world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT)
    );
    let unchanged = progress_state(&world, "FRA");
    let twice = (
        world.reform_progress_breakdown("FRA").unwrap(),
        world.reform_progress_breakdown("FRA").unwrap(),
    );
    assert_eq!(twice.0, twice.1);
    let _ = world.quote_government_reform("FRA", "gamma_reform", mid, Some(&["FRA"]));
    assert_eq!(progress_state(&world, "FRA"), unchanged);

    let mut resumed_world = world.clone();
    let remaining = mid.days_until(target) as u32;
    simulation.advance_days(&mut world, remaining, None);
    let mut resumed = Simulation::new(mid);
    resumed.advance_days(&mut resumed_world, remaining, None);
    assert_eq!(simulation.clock().date(), target);
    assert_eq!(resumed.clock().date(), target);
    assert_eq!(progress_state(&world, "FRA"), (15_166, 8_000));
    assert_eq!(progress_state(&world, "ENG"), (9_100, 0));
    assert_eq!(
        progress_state(&resumed_world, "FRA"),
        progress_state(&world, "FRA")
    );
    assert_eq!(
        progress_state(&resumed_world, "ENG"),
        progress_state(&world, "ENG")
    );
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT)
    );
    assert_eq!(world.government_invariant_violations(), Vec::new());
    assert_eq!(resumed_world.government_invariant_violations(), Vec::new());

    let ready = world.quote_government_reform("FRA", "gamma_reform", target, Some(&["FRA"]));
    assert!(ready.available, "{ready:?}");
    assert!(ready.affordable);
    assert_eq!(ready.cost_milli, Some(15_000));
    assert_eq!(ready.months_to_afford, Some(0));
    assert_eq!(ready.expected_date, None);
    assert_eq!(
        resumed_world.quote_government_reform("FRA", "gamma_reform", target, Some(&["FRA"])),
        ready
    );
    let waiting = world.quote_government_reform("ENG", "gamma_reform", target, Some(&["FRA"]));
    assert!(!waiting.available);
    assert_eq!(
        waiting.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    assert_eq!(waiting.months_to_afford, Some(17));
    assert_eq!(
        waiting.expected_date,
        Some(GameDate::new(1448, 6, 1).unwrap())
    );
    assert_eq!(waiting.cost_milli, Some(15_000));

    let mut ai_world =
        fixed_autonomy(government_opening("alpha_reform", "beta_reform").into_world());
    let mut ai_simulation = Simulation::new(start);
    let total = start.days_until(target) as u32;
    ai_simulation.advance_days(&mut ai_world, total, Some("FRA"));
    assert_eq!(ai_simulation.clock().date(), target);
    assert_eq!(progress_state(&ai_world, "FRA"), (15_166, 8_000));
    assert_eq!(progress_state(&ai_world, "ENG"), (9_100, 0));
}

#[test]
fn zero_growth_rate_and_fixed_monthly_progress_coexist() {
    let opening = government_opening("growth_zero_reform", "growth_zero_reform");
    let start = opening.start_date();
    let mut world = fixed_autonomy(opening.into_world());
    assert_eq!(world.government_invariant_violations(), Vec::new());
    let breakdown = world.reform_progress_breakdown("FRA").unwrap();
    assert_eq!(breakdown.growth_permille, -1000);
    assert_eq!(breakdown.annual_net_millionths, 24_000_000);
    let other = world.reform_progress_breakdown("ENG").unwrap();
    assert_eq!(other.annual_net_millionths, 24_000_000);
    let quote = world.quote_government_reform("FRA", "gamma_reform", start, Some(&["FRA"]));
    assert_eq!(
        quote.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    assert_eq!(quote.months_to_afford, Some(8));
    assert_eq!(
        quote.expected_date,
        Some(GameDate::new(1445, 7, 1).unwrap())
    );

    let target = GameDate::new(1445, 11, 1).unwrap();
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, start.days_until(target) as u32, None);
    assert_eq!(simulation.clock().date(), target);
    assert_eq!(progress_state(&world, "FRA"), (24_000, 0));
    assert_eq!(progress_state(&world, "ENG"), (24_000, 0));
    assert_eq!(world.government_invariant_violations(), Vec::new());
}
