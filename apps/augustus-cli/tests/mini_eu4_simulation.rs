// SPDX-License-Identifier: GPL-3.0-only

use std::{cell::Cell, fs, path::Path, time::Instant};

use augustus_cli::HeadlessRun;
use augustus_core::{
    Command, DirtyDomains, EventKind, EventSink, GameDate, GovernmentProgressRules,
    GovernmentReformAction, GovernmentReformBlock, LedgerPolicy, ModifierKey, ModifierSource,
    Money, PoliticsRules, ProvinceKind, QueryRequest, QueryResponse, SAVE_SCHEMA_VERSION,
    SaveCodec, SaveEnvelope, SavedGame, Simulation, UnitKind, World,
    debug::{
        DebugContext,
        protocol::{SessionEvents, SessionRead},
    },
    query::QueryError,
    sync::SeatSyncTarget,
};
use augustus_eu4::{
    assets::validate_eu4_install,
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use serde_json::{Map, Value, json};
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

const T7_REFORMS: &str = r#"
defaults_reform = {
    allow_normal_conversion = yes
    lock_level_when_selected = no
    fixed_rank = 0
}
crown_mechanic = {
    basic_reform = yes
    monarchy = yes
    custom_attributes = { enables_aristocratic_idea_group = yes }
}
alpha_reform = {
    icon = "alpha"
    allow_normal_conversion = yes
    fixed_rank = 2
    modifiers = { max_absolutism = -5 }
    custom_attributes = { crown_privilege = yes }
    ai = { factor = 1 }
}
beta_reform = {
    icon = "beta"
    allow_normal_conversion = yes
    modifiers = {
        governing_capacity = 50
        max_absolutism = -1
    }
    ai = { factor = 0 }
}
delta_reform = {
    icon = "delta"
    allow_normal_conversion = yes
    modifiers = { max_absolutism = -2 }
    ai = { factor = 1 }
}
gamma_reform = {
    icon = "gamma"
    allow_normal_conversion = yes
    has_parliament = yes
    modifiers = { max_absolutism = 4 }
    government_abilities = { open_mechanic missing_mechanic }
    ai = { factor = 2 }
}
zeta_reform = {
    icon = "zeta"
    allow_normal_conversion = yes
    modifiers = { max_absolutism = 2 }
    ai = { factor = 1 }
}
epsilon_reform = {
    icon = "epsilon"
    allow_normal_conversion = yes
    modifiers = { max_absolutism = 1 }
    ai = { factor = 1 }
}
blocked_reform = {
    icon = "blocked"
    allow_normal_conversion = yes
    trigger = { always = no }
    ai = { factor = 1 }
}
hidden_reform = {
    icon = "hidden"
    allow_normal_conversion = yes
    potential = { tag = ENG }
    ai = { factor = 1 }
}
unknown_potential_reform = {
    icon = "unknown"
    allow_normal_conversion = yes
    potential = { some_unknown_trigger = yes }
    ai = { factor = 1 }
}
legacy_alpha = {
    icon = "legacy"
    legacy_government = yes
}
"#;

fn government_t7_opening(
    tier0: &[&str],
    fra_initial: &[&str],
    eng_initial: &[&str],
    extra_reforms: &str,
) -> OpeningWorld {
    let overlay = tempdir().unwrap();
    let write = |relative: &str, text: &str| {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write("common/defines/government.lua", GOVERNMENT_DEFINES);
    write(
        "common/governments/mini.txt",
        &format!(
            r#"
monarchy = {{
    basic_reform = crown_mechanic
    reform_levels = {{
        crown = {{ reforms = {{ {} }} }}
        council = {{ reforms = {{ gamma_reform zeta_reform }} }}
        administration = {{ reforms = {{ epsilon_reform }} }}
    }}
    legacy_government = {{ legacy_alpha }}
}}
"#,
            tier0.join(" ")
        ),
    );
    write(
        "common/government_reforms/mini.txt",
        &format!("{T7_REFORMS}{extra_reforms}"),
    );
    write("common/government_ranks/mini.txt", GOVERNMENT_RANKS);
    write(
        "common/government_mechanics/mini.txt",
        "open_mechanic = { available = { always = yes } }\n",
    );
    let history = |capital: u32, reforms: &[&str]| {
        let mut text =
            format!("government = monarchy\ncapital = {capital}\ntechnology_group = belt\n");
        for reform in reforms {
            text.push_str(&format!("add_government_reform = {reform}\n"));
        }
        text
    };
    write("history/countries/FRA - Fen.txt", &history(2, fra_initial));
    write(
        "history/countries/ENG - Ember.txt",
        &history(5, eng_initial),
    );
    write("history/provinces/4 - Rose.txt", AUTONOMOUS_PROVINCE);
    write("history/provinces/6 - Moss.txt", AUTONOMOUS_PROVINCE);
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:government_t7".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

fn t7_ai_progress_rules() -> GovernmentProgressRules {
    GovernmentProgressRules {
        base_cost_milli: 100_000,
        cost_increase_milli: 40_000,
        change_progress_cost_milli: 50_000,
        yearly_base_progress_milli: 12_000_000,
        ..Default::default()
    }
}

fn t7_ai_world(
    tier0: &[&str],
    fra_initial: &[&str],
    eng_initial: &[&str],
    extra_reforms: &str,
) -> (World, Simulation) {
    let opening = government_t7_opening(tier0, fra_initial, eng_initial, extra_reforms);
    let start = opening.start_date();
    let world =
        fixed_autonomy(opening.into_world()).with_government_progress_rules(t7_ai_progress_rules());
    (world, Simulation::new(start))
}

fn next_month_start(date: GameDate) -> GameDate {
    let (year, month) = if date.month() == 12 {
        (date.year() + 1, 1)
    } else {
        (date.year(), date.month() + 1)
    };
    GameDate::new(year, month, 1).unwrap()
}

fn days_until(from: GameDate, to: GameDate) -> u32 {
    u32::try_from(from.days_until(to)).unwrap()
}

fn country_label(tag: &str) -> String {
    tag.to_owned()
}

fn province_label(id: u32) -> String {
    id.to_string()
}

fn session_read<'a>(
    world: &'a World,
    simulation: &'a Simulation,
    player: Option<&'a str>,
) -> SessionRead<'a> {
    SessionRead {
        world,
        simulation,
        player,
        events: None,
        status: Value::Null,
        country_name: &country_label,
        province_name: &province_label,
    }
}

#[test]
fn government_overview_reports_own_state_and_hides_private_candidates() {
    let opening = government_t7_opening(
        &[
            "alpha_reform",
            "beta_reform",
            "blocked_reform",
            "hidden_reform",
            "unknown_potential_reform",
        ],
        &["alpha_reform"],
        &["alpha_reform"],
        "",
    );
    let start = opening.start_date();
    let world = fixed_autonomy(opening.state().clone());
    let simulation = Simulation::new(start);
    let revision_before_queries = world.change_log().revision;
    let diagnostics_before_queries = world.government_diagnostics().len();
    let history_before_queries = world.government_history("FRA").unwrap().clone();
    let slots_before_queries = world.government("FRA").unwrap().slots.clone();
    let request = QueryRequest::GovernmentOverview;
    let first = world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &request,
    );
    let QueryResponse::GovernmentOverview(overview) = first.clone() else {
        panic!("expected government overview");
    };
    assert_eq!(overview.country, "FRA");
    assert!(overview.has_government_content);
    assert_eq!(overview.government_kind.as_deref(), Some("monarchy"));
    assert_eq!(
        overview.government_name_key.as_deref(),
        Some("monarchy_name")
    );
    assert_eq!(overview.government_type_icon_frame, None);
    assert_eq!(overview.base_reform.as_deref(), Some("crown_mechanic"));
    assert_eq!(overview.base_reform_icon_key, None);
    assert_eq!(overview.base_rank, Some(2));
    assert_eq!(overview.effective_rank, Some(2));
    assert_eq!(overview.fixed_rank, Some(2));
    assert_eq!(overview.rank_name_key.as_deref(), Some("gov_rank_2"));
    assert_eq!(overview.tier_count, 3);
    assert_eq!(overview.reform_level, 1);
    assert_eq!(overview.legacy, None);
    assert_eq!(overview.reform_progress_milli, 0);
    let progress = overview.progress.as_ref().expect("progress breakdown");
    assert_eq!(progress.country, "FRA");
    assert_eq!(progress.remainder, 0);
    assert!(progress.annual_net_millionths > 0);
    assert!(overview.sources.is_some());
    let expected_next = world.quote_government_next_tier("FRA", start).unwrap();
    assert_eq!(overview.next_tier.as_ref(), Some(&expected_next));
    assert_eq!(overview.next_cost_milli, Some(15_000));
    assert_eq!(expected_next.tier_index, 1);
    assert_eq!(expected_next.tier_key, "council");
    assert_eq!(expected_next.action, Some(GovernmentReformAction::Advance));
    assert_eq!(expected_next.cost_milli, Some(15_000));
    assert!(!expected_next.affordable);
    assert!(
        expected_next
            .months_to_afford
            .is_some_and(|months| months > 0)
    );
    assert!(expected_next.expected_date.is_some());
    assert_eq!(
        expected_next.expected_government.as_deref(),
        Some("monarchy")
    );
    assert_eq!(expected_next.expected_current, None);
    assert_eq!(expected_next.expected_cost_milli, Some(15_000));
    assert_eq!(overview.progress_ratio_permille, Some(0));
    assert_eq!(overview.monthly_net_milli, Some(583));
    assert_eq!(overview.current_tier, Some(1));
    assert!(!overview.is_last_tier);
    assert_eq!(
        overview.next_cost_months_to_afford,
        expected_next.months_to_afford
    );
    assert_eq!(
        overview.next_cost_expected_date,
        expected_next.expected_date
    );
    assert!(!overview.can_afford_next_tier);
    assert_eq!(overview.tiers.len(), 3);
    let crown = &overview.tiers[0];
    assert_eq!(crown.tier_index, 0);
    assert_eq!(crown.tier_key, "crown");
    assert!(crown.opened);
    assert!(!crown.locked);
    assert_eq!(crown.lock_reason_code, None);
    assert_eq!(crown.selected_id.as_deref(), Some("alpha_reform"));
    let alpha = crown.selected.as_ref().expect("selected alpha");
    assert_eq!(alpha.id, "alpha_reform");
    assert_eq!(
        alpha.action_kind,
        Some(GovernmentReformAction::AlreadySelected)
    );
    assert_eq!(alpha.icon_key.as_deref(), Some("alpha"));
    assert_eq!(alpha.name_key, None);
    assert_eq!(alpha.desc_key, None);
    assert!(alpha.selected);
    assert!(!alpha.is_legacy);
    assert!(!alpha.can_select);
    assert!(!alpha.available);
    assert_eq!(alpha.potential_met, Some(true));
    assert_eq!(alpha.cost_milli, Some(0));
    assert_eq!(alpha.balance_milli, 0);
    assert!(alpha.affordable);
    assert_eq!(alpha.expected_government.as_deref(), Some("monarchy"));
    assert_eq!(alpha.expected_current.as_deref(), Some("alpha_reform"));
    assert_eq!(alpha.expected_cost_milli, Some(0));
    assert_eq!(
        alpha.disabled_reason_code.as_deref(),
        Some("government.already_selected")
    );
    assert!(alpha.quote.selected);
    assert_eq!(
        alpha.quote.expected_current.as_deref(),
        Some("alpha_reform")
    );
    assert_eq!(alpha.quote.expected_cost_milli, Some(0));
    assert_eq!(alpha.quote.cost_milli, Some(0));
    assert!(!alpha.quote.available);
    assert_eq!(
        alpha.quote.reason,
        Some(GovernmentReformBlock::AlreadySelected)
    );
    assert_eq!(
        alpha.modifiers,
        vec![(
            ModifierKey::MaxAbsolutism,
            augustus_core::ModifierValue::Flat(Money::from(-5))
        )]
    );
    assert_eq!(alpha.attributes.get("crown_privilege"), Some(&true));
    assert!(!alpha.conditional_effects_unknown);
    let visible: Vec<_> = crown
        .visible_reforms
        .iter()
        .map(|reform| reform.id.as_str())
        .collect();
    assert_eq!(visible, ["alpha_reform", "beta_reform", "blocked_reform"]);
    let beta = &crown.visible_reforms[1];
    assert_eq!(beta.action_kind, Some(GovernmentReformAction::Replace));
    assert_eq!(beta.quote.cost_milli, Some(6_000));
    assert_eq!(
        beta.quote.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    assert_eq!(
        beta.disabled_reason_code.as_deref(),
        Some("government.insufficient_progress")
    );
    assert_eq!(
        beta.modifiers,
        vec![(
            ModifierKey::MaxAbsolutism,
            augustus_core::ModifierValue::Flat(Money::from(-1))
        )]
    );
    assert_eq!(beta.unsupported_modifiers, ["governing_capacity"]);
    assert!(!beta.available);
    assert_eq!(beta.cost_milli, Some(6_000));
    assert!(!beta.affordable);
    assert_eq!(beta.expected_government.as_deref(), Some("monarchy"));
    assert_eq!(beta.expected_current.as_deref(), Some("alpha_reform"));
    assert_eq!(beta.expected_cost_milli, Some(6_000));
    assert_eq!(beta.potential_met, Some(true));
    assert_eq!(beta.months_to_afford, beta.quote.months_to_afford);
    assert_eq!(beta.expected_date, beta.quote.expected_date);
    let blocked = &crown.visible_reforms[2];
    assert_eq!(
        blocked.quote.reason,
        Some(GovernmentReformBlock::TriggerUnmet)
    );
    assert_eq!(
        blocked.disabled_reason_code.as_deref(),
        Some("government.trigger_unmet")
    );
    let serialized = serde_json::to_string(&overview).unwrap();
    assert!(!serialized.contains("hidden_reform"));
    assert!(!serialized.contains("some_unknown_trigger"));
    assert!(!serialized.contains("tag = ENG"));
    assert!(overview.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "government.potential_unknown"
            && diagnostic.tier_index == Some(0)
            && diagnostic.reform_id.as_deref() == Some("unknown_potential_reform")
    }));
    assert_eq!(overview.tiers[1].selected, None);
    let gamma = overview.tiers[1]
        .visible_reforms
        .iter()
        .find(|reform| reform.id == "gamma_reform")
        .unwrap();
    assert_eq!(gamma.supported_abilities, ["open_mechanic"]);
    assert_eq!(gamma.unsupported_abilities, ["missing_mechanic"]);
    assert_eq!(
        gamma.government_abilities,
        ["missing_mechanic", "open_mechanic"]
    );
    assert_eq!(gamma.effective_flags.get("has_parliament"), Some(&true));
    assert_eq!(gamma.can_select, gamma.quote.available);

    let second = world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &request,
    );
    assert_eq!(
        serde_json::to_string(&first).unwrap(),
        serde_json::to_string(&second).unwrap()
    );
    let roundtrip: QueryResponse =
        serde_json::from_str(&serde_json::to_string(&first).unwrap()).unwrap();
    assert_eq!(roundtrip, first);
    let QueryResponse::GovernmentSummary(summary) = world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &QueryRequest::GovernmentSummary,
    ) else {
        panic!("expected government summary");
    };
    assert_eq!(summary.country, "FRA");
    assert_eq!(summary.reform_progress_milli, 0);
    assert_eq!(summary.next_cost_milli, Some(15_000));
    assert_eq!(summary.next_tier.as_ref(), overview.next_tier.as_ref());
    assert_eq!(summary.progress_ratio_permille, Some(0));
    assert_eq!(summary.current_tier, Some(1));
    assert!(!summary.is_last_tier);
    let summary_json = serde_json::to_value(&summary).unwrap();
    assert!(summary_json.get("tiers").is_none());
    assert!(summary_json.get("visible_reforms").is_none());

    // Observer without own seat has no country, so no government payload.
    let observer = world.execute_query(
        &SeatSyncTarget::Observer { focus: None },
        &[],
        LedgerPolicy::Standard,
        start,
        &request,
    );
    assert_eq!(observer, QueryResponse::Error(QueryError::NoCountry));

    // The state report exposes balance and next cost only to the own seat.
    let fra_session = session_read(&world, &simulation, Some("FRA"));
    let own = fra_session.query("government", &Map::new()).unwrap();
    assert_eq!(own["country"], "FRA");
    assert_eq!(own["reform_progress_milli"], 0);
    assert_eq!(own["next_cost_milli"], 15_000);
    assert!(own.get("tiers").is_none());
    let mut foreign_args = Map::new();
    foreign_args.insert("tag".into(), json!("ENG"));
    let foreign = fra_session.query("government", &foreign_args).unwrap();
    assert_eq!(foreign["country"], "ENG");
    assert_eq!(foreign["government_kind"], "monarchy");
    assert!(foreign.get("reform_progress_milli").is_none());
    assert!(foreign.get("next_cost_milli").is_none());
    assert!(foreign.get("next_tier").is_none());
    assert!(foreign.get("progress").is_none());
    let foreign_country = fra_session.query("country", &foreign_args).unwrap();
    assert!(
        foreign_country["government"]
            .get("reform_progress_milli")
            .is_none()
    );
    assert_eq!(foreign_country["government"]["government_kind"], "monarchy");
    let own_country = fra_session.query("country", &Map::new()).unwrap();
    assert_eq!(own_country["government"]["reform_progress_milli"], 0);
    assert_eq!(own_country["government"]["next_cost_milli"], 15_000);
    let observer_session = session_read(&world, &simulation, None);
    let missing_player = observer_session
        .query("government", &Map::new())
        .unwrap_err();
    assert_eq!(missing_player.code, "session.no_player");
    let observer_foreign = observer_session.query("government", &foreign_args).unwrap();
    assert!(observer_foreign.get("reform_progress_milli").is_none());
    assert!(observer_foreign.get("next_cost_milli").is_none());
    assert_eq!(world.change_log().revision, revision_before_queries);
    assert_eq!(
        world.government_diagnostics().len(),
        diagnostics_before_queries
    );
    assert_eq!(
        world.government_history("FRA").unwrap(),
        &history_before_queries
    );
    assert_eq!(world.government("FRA").unwrap().slots, slots_before_queries);
    assert_eq!(world.country("FRA").unwrap().reform_progress_milli, 0);
}

#[test]
fn government_legal_actions_match_quotes_and_execute_exactly() {
    let opening = government_t7_opening(
        &[
            "alpha_reform",
            "beta_reform",
            "blocked_reform",
            "hidden_reform",
            "unknown_potential_reform",
        ],
        &[],
        &["alpha_reform"],
        "",
    );
    let start = opening.start_date();
    let mut world =
        fixed_autonomy(opening.into_world()).with_government_progress_rules(t7_ai_progress_rules());
    let mut simulation = Simulation::new(start);
    let menu = session_read(&world, &simulation, Some("FRA"))
        .legal("government", &Map::new())
        .unwrap();
    let actions = menu["actions"].as_array().unwrap();
    let kinds: Vec<_> = actions
        .iter()
        .map(|action| action["args"]["reform_id"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "alpha_reform",
            "beta_reform",
            "blocked_reform",
            "gamma_reform",
            "zeta_reform",
            "epsilon_reform"
        ]
    );
    let alpha_action = &actions[0];
    assert_eq!(alpha_action["kind"], "enact_government_reform");
    assert_eq!(alpha_action["available"], true);
    assert!(alpha_action["error_code"].is_null());
    assert_eq!(actions[1]["available"], true);
    assert_eq!(actions[2]["available"], false);
    assert_eq!(actions[2]["error_code"], "government.trigger_unmet");
    assert_eq!(actions[2]["quote"]["reason"], "trigger_unmet");
    assert_eq!(actions[3]["available"], false);
    assert_eq!(
        actions[3]["error_code"],
        "government.previous_tier_required"
    );
    assert_eq!(actions[3]["quote"]["reason"], "previous_tier_required");
    let alpha_quote = world.quote_government_reform("FRA", "alpha_reform", start, Some(&["FRA"]));
    assert_eq!(
        alpha_action["quote"],
        serde_json::to_value(&alpha_quote).unwrap()
    );
    assert_eq!(alpha_action["args"]["expected_government"], "monarchy");
    assert_eq!(alpha_action["args"]["expected_current"], Value::Null);
    assert_eq!(alpha_action["args"]["expected_cost_milli"], 0);
    let reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            alpha_action["kind"].as_str().unwrap(),
            alpha_action["args"].as_object().unwrap(),
        )
        .unwrap();
    assert_eq!(
        world.government("FRA").unwrap().slots,
        [Some("alpha_reform".into()), None, None]
    );
    assert_eq!(world.country("FRA").unwrap().reform_progress_milli, 0);
    assert!(
        world
            .government_history("FRA")
            .unwrap()
            .opened
            .contains("crown")
    );
    assert!(reply.events.iter().any(|event| matches!(
        &event.kind,
        EventKind::GovernmentReformChanged {
            country,
            tier_id,
            previous,
            current,
        } if country == "FRA"
            && tier_id == "crown"
            && previous.is_none()
            && current.as_deref() == Some("alpha_reform")
    )));

    let target = next_month_start(start);
    simulation.advance_days(&mut world, days_until(start, target), Some("FRA"));
    assert_eq!(simulation.clock().date(), target);
    let balance_before = world.country("FRA").unwrap().reform_progress_milli;
    assert_eq!(balance_before, 1_000_000);
    let menu = session_read(&world, &simulation, Some("FRA"))
        .legal("government", &Map::new())
        .unwrap();
    let actions = menu["actions"].as_array().unwrap();
    let alpha_again = actions
        .iter()
        .find(|action| action["args"]["reform_id"] == "alpha_reform")
        .unwrap();
    assert_eq!(alpha_again["available"], false);
    assert_eq!(alpha_again["error_code"], "government.already_selected");
    assert_eq!(alpha_again["quote"]["selected"], true);
    let gamma = actions
        .iter()
        .find(|action| action["args"]["reform_id"] == "gamma_reform")
        .unwrap();
    assert_eq!(gamma["available"], true);
    assert!(gamma["error_code"].is_null());
    assert_eq!(gamma["args"]["expected_current"], Value::Null);
    assert_eq!(gamma["args"]["expected_cost_milli"], 100_000);
    let gamma_quote = world.quote_government_reform("FRA", "gamma_reform", target, Some(&["FRA"]));
    assert_eq!(gamma["quote"], serde_json::to_value(&gamma_quote).unwrap());
    let gamma_kind = gamma["kind"].as_str().unwrap().to_owned();
    let gamma_args = gamma["args"].as_object().unwrap().clone();
    let slots_before = world.government("FRA").unwrap().slots.clone();
    let history_before = world.government_history("FRA").unwrap().clone();
    let revision_before = world.change_log().revision;
    let mut forged = gamma_args.clone();
    forged.insert("expected_cost_milli".into(), json!(0));
    let stale = SessionEvents::default()
        .execute(&mut world, &simulation, Some("FRA"), &gamma_kind, &forged)
        .err()
        .expect("stale expected cost");
    assert_eq!(stale.code, "government.quote_changed");
    let mut foreign = gamma_args.clone();
    foreign.insert("country".into(), json!("ENG"));
    let foreign_error = SessionEvents::default()
        .execute(&mut world, &simulation, Some("FRA"), &gamma_kind, &foreign)
        .err()
        .expect("foreign country argument");
    assert_eq!(foreign_error.code, "government.no_permission");
    let mut missing = gamma_args.clone();
    missing.remove("reform_id");
    let missing_error = SessionEvents::default()
        .execute(&mut world, &simulation, Some("FRA"), &gamma_kind, &missing)
        .err()
        .expect("missing reform id");
    assert_eq!(missing_error.code, "command.invalid_argument");
    let mut negative = gamma_args.clone();
    negative.insert("expected_cost_milli".into(), json!(-1));
    let negative_error = SessionEvents::default()
        .execute(&mut world, &simulation, Some("FRA"), &gamma_kind, &negative)
        .err()
        .expect("negative expected cost");
    assert_eq!(negative_error.code, "command.invalid_argument");
    assert_eq!(
        world.country("FRA").unwrap().reform_progress_milli,
        balance_before
    );
    assert_eq!(world.government("FRA").unwrap().slots, slots_before);
    assert_eq!(world.government_history("FRA").unwrap(), &history_before);
    assert_eq!(world.change_log().revision, revision_before);

    let reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            &gamma_kind,
            &gamma_args,
        )
        .unwrap();
    assert_eq!(
        world.country("FRA").unwrap().reform_progress_milli,
        balance_before - 100_000
    );
    assert_eq!(
        world.government("FRA").unwrap().slots,
        [
            Some("alpha_reform".into()),
            Some("gamma_reform".into()),
            None
        ]
    );
    assert!(
        world
            .government_history("FRA")
            .unwrap()
            .opened
            .contains("council")
    );
    assert!(reply.events.iter().any(|event| matches!(
        &event.kind,
        EventKind::GovernmentReformChanged {
            country,
            tier_id,
            previous,
            current,
        } if country == "FRA"
            && tier_id == "council"
            && previous.is_none()
            && current.as_deref() == Some("gamma_reform")
    )));
    let replay = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            &gamma_kind,
            &gamma_args,
        )
        .err()
        .expect("replayed command");
    assert_eq!(replay.code, "government.quote_changed");
    assert_eq!(
        world.country("FRA").unwrap().reform_progress_milli,
        balance_before - 100_000
    );

    let mut hidden_args = Map::new();
    hidden_args.insert("reform_id".into(), json!("hidden_reform"));
    let hidden_menu = session_read(&world, &simulation, Some("FRA"))
        .legal("government", &hidden_args)
        .unwrap();
    let hidden_action = &hidden_menu["actions"][0];
    assert_eq!(hidden_action["available"], false);
    assert_eq!(hidden_action["error_code"], "government.hidden");
    assert_eq!(hidden_action["quote"]["hidden"], true);
    assert_eq!(hidden_action["quote"]["reason"], "hidden");
    assert!(hidden_action["quote"]["tier_index"].is_null());
    assert!(hidden_action["quote"]["cost_milli"].is_null());
    assert!(hidden_action["quote"]["expected_current"].is_null());
    assert!(hidden_action["quote"]["expected_cost_milli"].is_null());
    let hidden_error = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            hidden_action["kind"].as_str().unwrap(),
            hidden_action["args"].as_object().unwrap(),
        )
        .err()
        .expect("hidden reform command");
    assert_eq!(hidden_error.code, "government.hidden");
    assert_eq!(
        world.country("FRA").unwrap().reform_progress_milli,
        balance_before - 100_000
    );
    let no_permission = session_read(&world, &simulation, Some("ZZZ"))
        .legal("government", &hidden_args)
        .unwrap_err();
    assert_eq!(no_permission.code, "government.no_permission");
    let observer_error = session_read(&world, &simulation, None)
        .legal("government", &Map::new())
        .unwrap_err();
    assert_eq!(observer_error.code, "session.no_player");
}

#[test]
fn government_ai_skips_zero_weight_and_breaks_ties_by_declaration_order() {
    let run = |tier0: &[&str]| {
        let (mut world, mut simulation) = t7_ai_world(tier0, &[], &["alpha_reform"], "");
        let start = simulation.clock().date();
        let target = next_month_start(start);
        let advance = simulation.advance_days(&mut world, days_until(start, target), Some("ENG"));
        assert_eq!(simulation.clock().date(), target);
        assert_eq!(
            world.government("ENG").unwrap().slots,
            [Some("alpha_reform".into()), None, None]
        );
        assert_eq!(
            world.country("FRA").unwrap().reform_progress_milli,
            1_000_000
        );
        let slots = world.government("FRA").unwrap().slots.clone();
        let mut host_world = world.clone();
        let host = augustus_core::lockstep::Host::local(&mut host_world, 1, Some("ENG")).unwrap();
        let fingerprint = host.fingerprint(&world, &simulation).unwrap();
        (
            slots,
            serde_json::to_value(&advance.peace_decisions).unwrap(),
            serde_json::to_value(fingerprint).unwrap(),
        )
    };
    let (slots_a, decisions_a, fingerprint_a) =
        run(&["beta_reform", "alpha_reform", "delta_reform"]);
    assert_eq!(slots_a, [Some("alpha_reform".into()), None, None]);
    let (slots_b, decisions_b, fingerprint_b) =
        run(&["beta_reform", "delta_reform", "alpha_reform"]);
    assert_eq!(slots_b, [Some("delta_reform".into()), None, None]);
    let (slots_c, decisions_c, fingerprint_c) =
        run(&["beta_reform", "delta_reform", "alpha_reform"]);
    assert_eq!(slots_c, slots_b);
    assert_eq!(decisions_c, decisions_b);
    assert_eq!(fingerprint_c, fingerprint_b);
    assert_ne!(fingerprint_a, fingerprint_b);
    assert_ne!(decisions_a, decisions_b);
}

#[test]
fn government_ai_fills_one_missing_tier_without_replacing_and_records_trace() {
    const OMEGA: &str = r#"
omega_reform = {
    icon = "omega"
    allow_normal_conversion = yes
    modifiers = { max_absolutism = 10 }
    ai = { factor = 100 }
}
"#;
    let (mut world, mut simulation) = t7_ai_world(
        &["omega_reform", "alpha_reform"],
        &["alpha_reform"],
        &["alpha_reform"],
        OMEGA,
    );
    let mut player = Some("ENG".to_owned());
    let mut tainted = false;
    {
        let _trace = DebugContext::when_enabled(
            true,
            &mut world,
            &mut simulation,
            &mut player,
            &mut tainted,
        )
        .unwrap();
    }
    let start = simulation.clock().date();
    let target = next_month_start(start);
    let mut sink = EventSink::for_commit();
    let advance = simulation.advance_days_with_events(
        &mut world,
        days_until(start, target),
        Some("ENG"),
        Some(&mut sink),
    );
    assert_eq!(simulation.clock().date(), target);
    assert_eq!(
        world.government("FRA").unwrap().slots,
        [
            Some("alpha_reform".into()),
            Some("gamma_reform".into()),
            None
        ]
    );
    assert_eq!(world.country("FRA").unwrap().reform_progress_milli, 900_000);
    assert_eq!(
        world.government("ENG").unwrap().slots,
        [Some("alpha_reform".into()), None, None]
    );
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                &event.kind,
                EventKind::GovernmentReformChanged { country, .. } if country == "FRA"
            ))
            .count(),
        1
    );
    assert!(!events.iter().any(|event| matches!(
        &event.kind,
        EventKind::GovernmentReformChanged { country, .. } if country == "ENG"
    )));
    let decision = advance
        .peace_decisions
        .iter()
        .find(|decision| decision.country == "FRA" && decision.date == target)
        .expect("FRA AI decision");
    let action = decision.actions.iter().find_map(|action| match action {
        augustus_core::PeaceAiAction::EnactGovernmentReform {
            reform_id,
            expected_government,
            expected_current,
            expected_cost_milli,
            ..
        } => Some((
            reform_id.clone(),
            expected_government.clone(),
            expected_current.clone(),
            *expected_cost_milli,
        )),
        _ => None,
    });
    assert_eq!(
        action,
        Some((
            "gamma_reform".into(),
            Some("monarchy".into()),
            None,
            Some(100_000)
        ))
    );
    let trace = decision
        .trace
        .as_ref()
        .unwrap()
        .government
        .as_ref()
        .unwrap();
    assert_eq!(trace.tier_index, Some(1));
    assert_eq!(trace.tier_key.as_deref(), Some("council"));
    assert_eq!(trace.balance_before_milli, Some(1_000_000));
    assert_eq!(trace.cost_milli, Some(100_000));
    assert_eq!(trace.action_kind, Some(GovernmentReformAction::Advance));
    assert_eq!(trace.selected.as_deref(), Some("gamma_reform"));
    assert_eq!(trace.charged_milli, Some(100_000));
    assert_eq!(trace.balance_after_milli, Some(900_000));
    assert_eq!(trace.candidates.len(), 2);
    let gamma = trace
        .candidates
        .iter()
        .find(|candidate| candidate.id == "gamma_reform")
        .unwrap();
    assert_eq!(gamma.weight_milli, Some(2_000));
    assert!(gamma.eligible);
    let zeta = trace
        .candidates
        .iter()
        .find(|candidate| candidate.id == "zeta_reform")
        .unwrap();
    assert_eq!(zeta.weight_milli, Some(1_000));
    assert!(zeta.eligible);
    assert!(trace.skipped.is_empty());

    let second_target = next_month_start(target);
    simulation.advance_days(&mut world, days_until(target, second_target), Some("ENG"));
    assert_eq!(simulation.clock().date(), second_target);
    assert_eq!(
        world.government("FRA").unwrap().slots,
        [
            Some("alpha_reform".into()),
            Some("gamma_reform".into()),
            Some("epsilon_reform".into())
        ]
    );
    assert_eq!(
        world.country("FRA").unwrap().reform_progress_milli,
        900_000 + 1_000_000 - 140_000
    );
    assert_eq!(
        world.government("ENG").unwrap().slots,
        [Some("alpha_reform".into()), None, None]
    );
}

#[test]
fn government_ai_reports_idle_diagnostics_for_gray_candidates() {
    let (mut world, mut simulation) = t7_ai_world(&["beta_reform"], &[], &[], "");
    let start = simulation.clock().date();
    let target = next_month_start(start);
    simulation.advance_days(&mut world, days_until(start, target), Some("ENG"));
    assert_eq!(simulation.clock().date(), target);
    assert_eq!(world.government("FRA").unwrap().slots, [None, None, None]);
    assert_eq!(
        world.country("FRA").unwrap().reform_progress_milli,
        1_000_000
    );
    let diagnostic = world
        .government_diagnostics()
        .iter()
        .rev()
        .find(|diagnostic| diagnostic.tag == "FRA")
        .expect("idle diagnostic");
    assert_eq!(diagnostic.code, "government.ai_no_positive_weight");
    assert!(diagnostic.message.contains("tier=0"));
    assert!(diagnostic.message.contains("visible=1"));
    assert!(diagnostic.message.contains("available=1"));
    assert!(diagnostic.message.contains("positive=0"));

    let (mut hidden_world, mut hidden_simulation) = t7_ai_world(&["hidden_reform"], &[], &[], "");
    let hidden_start = hidden_simulation.clock().date();
    hidden_simulation.advance_days(
        &mut hidden_world,
        days_until(hidden_start, next_month_start(hidden_start)),
        Some("ENG"),
    );
    assert_eq!(
        hidden_world.government("FRA").unwrap().slots,
        [None, None, None]
    );
    assert_eq!(
        hidden_world.country("FRA").unwrap().reform_progress_milli,
        1_000_000
    );
    let hidden_diagnostic = hidden_world
        .government_diagnostics()
        .iter()
        .rev()
        .find(|diagnostic| diagnostic.tag == "FRA")
        .expect("hidden idle diagnostic");
    assert_eq!(hidden_diagnostic.code, "government.ai_no_visible_candidate");
    assert!(hidden_diagnostic.message.contains("visible=0"));

    let opening = government_t7_opening(&["alpha_reform"], &["alpha_reform"], &[], "");
    let start = opening.start_date();
    let mut poor = fixed_autonomy(opening.into_world()).with_government_progress_rules(
        GovernmentProgressRules {
            yearly_base_progress_milli: 0,
            ..t7_ai_progress_rules()
        },
    );
    let mut poor_simulation = Simulation::new(start);
    poor_simulation.advance_days(
        &mut poor,
        days_until(start, next_month_start(start)),
        Some("ENG"),
    );
    assert_eq!(poor.country("FRA").unwrap().reform_progress_milli, 0);
    assert_eq!(
        poor.government("FRA").unwrap().slots,
        [Some("alpha_reform".into()), None, None]
    );
    assert!(
        !poor
            .government_diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.tag == "FRA"
                && diagnostic.code.starts_with("government.ai_"))
    );
}

#[test]
fn government_ai_applies_known_weight_modifiers_and_skips_unknown_zero_branch() {
    const OVERRIDES: &str = r#"
alpha_reform = {
    icon = "alpha"
    allow_normal_conversion = yes
    ai = {
        factor = 1
        modifier = { factor = 5 some_unknown_trigger = yes }
    }
}
beta_reform = {
    icon = "beta"
    allow_normal_conversion = yes
    ai = {
        factor = 5
        modifier = { factor = 0 some_unknown_trigger = yes }
    }
}
delta_reform = {
    icon = "delta"
    allow_normal_conversion = yes
    ai = {
        factor = 1
        modifier = { factor = 2 always = yes }
    }
}
"#;
    let (mut world, mut simulation) = t7_ai_world(
        &["beta_reform", "alpha_reform", "delta_reform"],
        &[],
        &["alpha_reform"],
        OVERRIDES,
    );
    let mut player = Some("ENG".to_owned());
    let mut tainted = false;
    {
        let _trace = DebugContext::when_enabled(
            true,
            &mut world,
            &mut simulation,
            &mut player,
            &mut tainted,
        )
        .unwrap();
    }
    let start = simulation.clock().date();
    let target = next_month_start(start);
    let advance = simulation.advance_days(&mut world, days_until(start, target), Some("ENG"));
    assert_eq!(
        world.government("FRA").unwrap().slots,
        [Some("delta_reform".into()), None, None]
    );
    let trace = advance
        .peace_decisions
        .iter()
        .find(|decision| decision.country == "FRA" && decision.date == target)
        .unwrap()
        .trace
        .as_ref()
        .unwrap()
        .government
        .as_ref()
        .unwrap();
    assert_eq!(trace.selected.as_deref(), Some("delta_reform"));
    let beta = trace
        .candidates
        .iter()
        .find(|candidate| candidate.id == "beta_reform")
        .unwrap();
    assert_eq!(beta.weight_milli, Some(5_000));
    assert!(!beta.eligible);
    assert_eq!(
        beta.error_code.as_deref(),
        Some("government.ai_unknown_zero_weight")
    );
    let alpha = trace
        .candidates
        .iter()
        .find(|candidate| candidate.id == "alpha_reform")
        .unwrap();
    assert_eq!(alpha.weight_milli, Some(1_000));
    assert!(alpha.eligible);
    let delta = trace
        .candidates
        .iter()
        .find(|candidate| candidate.id == "delta_reform")
        .unwrap();
    assert_eq!(delta.weight_milli, Some(2_000));
    assert!(delta.eligible);
}

#[test]
fn government_mechanic_monthly_power_and_autonomy_decision_flow_through_opening_world() {
    let overlay = tempdir().unwrap();
    let write = |relative: &str, text: &str| {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write(
        "common/defines/government.lua",
        &format!("{GOVERNMENT_DEFINES}\nNDefines.NCountry.COUNTRY_DEVELOPMENT_SCALE = 12\n"),
    );
    write("common/governments/mini.txt", GOVERNMENT_DECLARATIONS);
    let reforms = GOVERNMENT_REFORMS
        .replace("\r\n", "\n")
        .replace(
            "crown_mechanic = {\n    basic_reform = yes\n    monarchy = yes\n}",
            "crown_mechanic = {\n    basic_reform = yes\n    monarchy = yes\n    government_abilities = { test_mech }\n}",
        );
    assert!(reforms.contains("test_mech"));
    write("common/government_reforms/mini.txt", &reforms);
    write(
        "common/government_mechanics/mini_mechanics.txt",
        r#"
test_mech = {
    available = { always = yes }
    powers = {
        authority = {
            max = 100
            default = 0
            base_monthly_growth = 1.0
        }
        dev_power = {
            max = 100
            default = 0
            development_scaled_monthly_growth = 1.0
        }
    }
    interactions = {
        reduce_focus = {
            cost_type = authority
            cost = 10
            cooldown_years = 0
            trigger = {
                any_owned_province = { local_autonomy_above_min = 5 }
            }
            effect = {
                hidden_effect = {
                    every_owned_province = {
                        add_local_autonomy_no_authority_effect = -5
                    }
                }
            }
            ai_chance = { factor = 1 }
        }
    }
}
"#,
    );
    write(
        "decisions/government_mechanic.txt",
        r#"
country_decisions = {
    grant_authority = {
        potential = { always = yes }
        allow = { always = yes }
        effect = {
            add_government_power = { mechanic_type = test_mech power_type = authority value = 20 }
        }
    }
    lower_autonomy = {
        potential = {
            has_government_power = {
                mechanic_type = test_mech
                power_type = authority
                value = 1
            }
        }
        allow = { always = yes }
        effect = {
            hidden_effect = {
                every_owned_province = {
                    add_local_autonomy_no_authority_effect = -5
                }
            }
        }
    }
}
"#,
    );
    write(
        "history/countries/FRA - Fen.txt",
        "government = monarchy\nadd_government_reform = alpha_reform\ncapital = 2\ntechnology_group = belt\n",
    );
    write(
        "history/countries/ENG - Ember.txt",
        "government = monarchy\nadd_government_reform = beta_reform\ncapital = 5\ntechnology_group = belt\n",
    );
    let base_province = "owner = {owner}\ncontroller = {owner}\nadd_core = {owner}\nbase_tax = 8\nbase_production = 6\nbase_manpower = 5\ntrade_goods = reed\nlocal_autonomy = {autonomy}\n";
    write(
        "history/provinces/1 - Dawn.txt",
        &base_province
            .replace("{owner}", "FRA")
            .replace("{autonomy}", "20"),
    );
    write(
        "history/provinces/3 - Gale.txt",
        &base_province
            .replace("{owner}", "FRA")
            .replace("{autonomy}", "3"),
    );
    write(
        "history/provinces/4 - Rose.txt",
        &base_province
            .replace("{owner}", "ENG")
            .replace("{autonomy}", "20"),
    );
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:government_mechanic_fixture".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    let opening = OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap();
    let start = opening.start_date();
    let mut world = opening.state().clone();
    assert_eq!(world.government_progress_rules().development_scale, 12);
    assert!(
        world
            .script_catalog()
            .interaction_support("test_mech", "reduce_focus")
            .supported
    );
    assert_eq!(world.province(1).unwrap().local_autonomy_milli, 20_000);
    assert_eq!(world.province(3).unwrap().local_autonomy_milli, 3_000);
    assert_eq!(world.province(4).unwrap().local_autonomy_milli, 20_000);
    let absolutism = world.country("FRA").unwrap().absolutism_milli;
    let lower = |world: &mut World, date: GameDate| {
        world.execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "lower_autonomy".into(),
            },
            date,
        )
    };
    assert!(lower(&mut world, start).is_err());
    world
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "grant_authority".into(),
            },
            start,
        )
        .unwrap();
    assert_eq!(
        world
            .power_balance("FRA", "test_mech", "authority", start, None)
            .unwrap()
            .value_milli,
        20_000
    );
    let quote = world
        .quote_government_interaction("FRA", "test_mech", "reduce_focus", start, None)
        .unwrap();
    assert!(quote.supported);
    assert_eq!(quote.eligible, Some(true));
    assert_eq!(quote.block, None);
    assert_eq!(quote.affordable, Some(true));
    lower(&mut world, start).unwrap();
    assert_eq!(world.province(1).unwrap().local_autonomy_milli, 15_000);
    assert_eq!(world.province(2).unwrap().local_autonomy_milli, 0);
    assert_eq!(world.province(3).unwrap().local_autonomy_milli, 0);
    assert_eq!(world.province(4).unwrap().local_autonomy_milli, 20_000);
    assert_eq!(world.country("FRA").unwrap().absolutism_milli, absolutism);
    let next = next_month_start(start);
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, days_until(start, next), None);
    assert_eq!(simulation.clock().date(), next);
    assert_eq!(
        world
            .power_balance("FRA", "test_mech", "authority", next, None)
            .unwrap()
            .value_milli,
        21_000
    );
    assert_eq!(
        world
            .power_balance("FRA", "test_mech", "dev_power", next, None)
            .unwrap()
            .value_milli,
        4_750
    );
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT_MECHANICS)
    );
}

#[test]
fn government_mechanic_interaction_command_through_opening_world() {
    use augustus_core::{InteractionPaymentExpectation, MechanicBlock};
    let overlay = tempdir().unwrap();
    let write = |relative: &str, text: &str| {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write(
        "common/defines/government.lua",
        &format!("{GOVERNMENT_DEFINES}\nNDefines.NCountry.COUNTRY_DEVELOPMENT_SCALE = 12\n"),
    );
    write("common/governments/mini.txt", GOVERNMENT_DECLARATIONS);
    let reforms = GOVERNMENT_REFORMS
        .replace("\r\n", "\n")
        .replace(
            "crown_mechanic = {\n    basic_reform = yes\n    monarchy = yes\n}",
            "crown_mechanic = {\n    basic_reform = yes\n    monarchy = yes\n    government_abilities = { command_mech }\n}",
        );
    assert!(reforms.contains("command_mech"));
    write("common/government_reforms/mini.txt", &reforms);
    write(
        "common/government_mechanics/command_mech.txt",
        r#"
command_mech = {
    available = { always = yes }
    powers = {
        authority = {
            max = 100
            default = 0
            base_monthly_growth = 1.0
        }
    }
    interactions = {
        reduce_focus = {
            cost_type = authority
            cost = 10
            cooldown_years = 5
            cooldown_token = shared_focus
            trigger = { }
            effect = {
                hidden_effect = {
                    every_owned_province = {
                        add_local_autonomy_no_authority_effect = -5
                    }
                }
            }
            ai_chance = { factor = 4 }
        }
        alternate_focus = {
            cost_type = authority
            cost = 10
            cooldown_years = 2
            cooldown_token = shared_focus
            trigger = { }
            effect = { add_stability = 1 }
            ai_chance = { factor = 2 }
        }
        free_focus = {
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
            ai_chance = { factor = 1 }
        }
    }
}
"#,
    );
    write(
        "decisions/command_mechanics.txt",
        r#"
country_decisions = {
    grant_authority = {
        potential = { always = yes }
        allow = { always = yes }
        effect = {
            add_government_power = { mechanic_type = command_mech power_type = authority value = 20 }
        }
    }
}
"#,
    );
    write(
        "history/countries/FRA - Fen.txt",
        "government = monarchy\nadd_government_reform = alpha_reform\ncapital = 2\ntechnology_group = belt\n",
    );
    write(
        "history/countries/ENG - Ember.txt",
        "government = monarchy\nadd_government_reform = beta_reform\ncapital = 5\ntechnology_group = belt\n",
    );
    let base_province = "owner = {owner}\ncontroller = {owner}\nadd_core = {owner}\nbase_tax = 8\nbase_production = 6\nbase_manpower = 5\ntrade_goods = reed\nlocal_autonomy = {autonomy}\n";
    write(
        "history/provinces/1 - Dawn.txt",
        &base_province
            .replace("{owner}", "FRA")
            .replace("{autonomy}", "20"),
    );
    write(
        "history/provinces/3 - Gale.txt",
        &base_province
            .replace("{owner}", "FRA")
            .replace("{autonomy}", "3"),
    );
    write(
        "history/provinces/4 - Rose.txt",
        &base_province
            .replace("{owner}", "ENG")
            .replace("{autonomy}", "20"),
    );
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:command_mechanic_fixture".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    let opening = OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap();
    let start = opening.start_date();
    let mut world = opening.state().clone();
    assert!(
        world
            .script_catalog()
            .interaction_support("command_mech", "reduce_focus")
            .supported
    );
    world
        .execute(
            Command::EnactDecision {
                country: "FRA".into(),
                decision_id: "grant_authority".into(),
            },
            start,
        )
        .unwrap();
    assert_eq!(
        world
            .power_balance("FRA", "command_mech", "authority", start, None)
            .unwrap()
            .value_milli,
        20_000
    );
    let absolutism = world.country("FRA").unwrap().absolutism_milli;
    let quote = world
        .quote_government_interaction("FRA", "command_mech", "reduce_focus", start, None)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.block, None);
    assert_eq!(quote.affordable, Some(true));
    assert_eq!(quote.cooldown_years, Some(5));
    assert_eq!(
        quote.effect_keys,
        ["add_local_autonomy_no_authority_effect"]
    );
    let expected = quote.expected.clone().unwrap();
    assert_eq!(expected.token, "shared_focus");
    assert_eq!(expected.government_kind, "monarchy");
    assert_eq!(
        expected.payment,
        InteractionPaymentExpectation::Power {
            power_id: "authority".into(),
            cost_milli: 10_000,
            balance_milli: 20_000,
            remainder_micro: 0,
        }
    );
    let mut sink = EventSink::for_commit();
    let outcome = world
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "FRA".into(),
                mechanic_id: "command_mech".into(),
                interaction_id: "reduce_focus".into(),
                expected: expected.clone(),
            },
            start,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, augustus_core::CommandOutcome::Applied);
    assert_eq!(
        world
            .power_balance("FRA", "command_mech", "authority", start, None)
            .unwrap()
            .value_milli,
        10_000
    );
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    let ready_one = start.checked_add_months(60).unwrap();
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared_focus"),
        Some(ready_one)
    );
    assert_eq!(world.province(1).unwrap().local_autonomy_milli, 15_000);
    assert_eq!(world.province(3).unwrap().local_autonomy_milli, 0);
    assert_eq!(world.province(4).unwrap().local_autonomy_milli, 20_000);
    assert_eq!(world.country("FRA").unwrap().absolutism_milli, absolutism);
    let events: Vec<_> = sink.drain().map(|event| event.kind).collect();
    assert_eq!(
        events,
        vec![EventKind::GovernmentInteractionUsed {
            country: "FRA".into(),
            mechanic_id: "command_mech".into(),
            interaction_id: "reduce_focus".into(),
        }]
    );
    let stale = world
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "FRA".into(),
                mechanic_id: "command_mech".into(),
                interaction_id: "reduce_focus".into(),
                expected,
            },
            start,
            None,
        )
        .unwrap_err();
    assert_eq!(stale.error_code(), "mechanic.stale_quote");
    assert_eq!(
        world
            .power_balance("FRA", "command_mech", "authority", start, None)
            .unwrap()
            .value_milli,
        10_000
    );
    let shared = world
        .quote_government_interaction("FRA", "command_mech", "alternate_focus", start, None)
        .unwrap();
    assert_eq!(shared.block, Some(MechanicBlock::Cooldown));
    assert_eq!(shared.ready_on, Some(ready_one));
    let blocked = world
        .execute(
            Command::UseGovernmentInteraction {
                country: "FRA".into(),
                mechanic_id: "command_mech".into(),
                interaction_id: "alternate_focus".into(),
                expected: shared.expected.unwrap(),
            },
            start,
        )
        .unwrap_err();
    assert_eq!(blocked.error_code(), "mechanic.cooldown");
    let stability_before = world.country("FRA").unwrap().stability;
    let alternate = world
        .quote_government_interaction("FRA", "command_mech", "alternate_focus", ready_one, None)
        .unwrap();
    assert!(alternate.available, "{alternate:?}");
    assert_eq!(alternate.ready_on, None);
    let mut sink = EventSink::for_commit();
    let outcome = world
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "FRA".into(),
                mechanic_id: "command_mech".into(),
                interaction_id: "alternate_focus".into(),
                expected: alternate.expected.unwrap(),
            },
            ready_one,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, augustus_core::CommandOutcome::Applied);
    let ready_two = ready_one.checked_add_months(24).unwrap();
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared_focus"),
        Some(ready_two)
    );
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        2
    );
    assert_eq!(
        world.country("FRA").unwrap().stability,
        (stability_before + 1).min(3)
    );
    assert_eq!(
        sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        vec![EventKind::GovernmentInteractionUsed {
            country: "FRA".into(),
            mechanic_id: "command_mech".into(),
            interaction_id: "alternate_focus".into(),
        }]
    );
    let free = world
        .quote_government_interaction("FRA", "command_mech", "free_focus", ready_one, None)
        .unwrap();
    assert!(free.available, "{free:?}");
    assert_eq!(
        free.expected.as_ref().unwrap().payment,
        InteractionPaymentExpectation::None
    );
    assert_eq!(free.cooldown_years, Some(0));
    let (outcome, events) = {
        let mut sink = EventSink::for_commit();
        let outcome = world
            .execute_with_events(
                Command::UseGovernmentInteraction {
                    country: "FRA".into(),
                    mechanic_id: "command_mech".into(),
                    interaction_id: "free_focus".into(),
                    expected: free.expected.unwrap(),
                },
                ready_one,
                Some(&mut sink),
            )
            .unwrap();
        (
            outcome,
            sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        )
    };
    assert_eq!(outcome, augustus_core::CommandOutcome::Applied);
    assert_eq!(events.len(), 1);
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        3
    );
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .cooldown("free_focus"),
        None
    );
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared_focus"),
        Some(ready_two)
    );
}

const WP5_REFORMS: &str = r#"
defaults_reform = {
    allow_normal_conversion = yes
    lock_level_when_selected = no
    fixed_rank = 0
}
crown_mechanic = {
    basic_reform = yes
    monarchy = yes
    government_abilities = { wp5_mechanic paid_mech dormant_mech missing_mech }
}
alpha_reform = {
    icon = "alpha"
    allow_normal_conversion = yes
    fixed_rank = 2
    modifiers = {
        max_absolutism = -5
        monthly_authority = 0.5
    }
    custom_attributes = { crown_privilege = yes }
}
beta_reform = {
    icon = "beta"
    allow_normal_conversion = yes
    fixed_rank = 2
    modifiers = { max_absolutism = -6 }
    custom_attributes = { beta_privilege = yes }
}
gamma_reform = {
    icon = "gamma"
    allow_normal_conversion = yes
    lock_level_when_selected = no
}
delta_reform = { icon = "delta" }
crown_alt = {
    icon = "alt"
    lock_level_when_selected = yes
    modifiers = { max_absolutism = -1 }
}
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

const WP5_MECHANICS: &str = r#"
wp5_mechanic = {
    alert_icon_gfx = GFX_alerticons_government_mechanics
    alert_icon_index = 6
    available = { always = yes }
    powers = {
        authority = {
            gui = authority_bar
            max = 100
            default = 20
            base_monthly_growth = 1.0
            monarch_power = ADM
        }
        frozen_power = {
            max = 50
            default = 5
        }
        capped_dev = {
            max = 100
            default = 0
            base_monthly_growth = 1.0
            development_scaled_capped_monthly_growth = 0.5
            development_scale_cap = 1.0
        }
    }
    interactions = {
        spend_authority = {
            icon = GFX_wp5_action
            gui = wp5_action_gui
            cost_type = authority
            cost = 10
            cooldown_years = 5
            cooldown_token = shared_focus
            cooldown_desc = shared_focus_desc
            trigger = { }
            effect = { add_stability = 1 }
            ai_chance = { factor = 2 }
        }
        alternate_focus = {
            cost_type = authority
            cost = 10
            cooldown_years = 2
            cooldown_token = shared_focus
            trigger = { }
            effect = { add_stability = 1 }
            ai_chance = { factor = 1 }
        }
        free_focus = {
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
            ai_chance = { factor = 1 }
        }
        unsupported_action = {
            cost_type = authority
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { }
            ai_chance = { factor = 1 }
        }
    }
}
paid_mech = {
    available = { always = yes }
    powers = {
        limited = {
            max = 200
            default = 0
        }
        locked = {
            max = 100
            default = 0
            base_monthly_growth = 1.0
        }
    }
    interactions = {
        big_spend = {
            cost_type = limited
            cost = 50
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
        frozen_spend = {
            cost_type = locked
            cost = 10
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
dormant_mech = {
    available = { always = no }
    powers = {
        dormant_power = {
            max = 10
            default = 0
        }
    }
    interactions = {
        dormant_action = {
            cost_type = dormant_power
            cost = 1
            cooldown_years = 0
            trigger = { }
            effect = { add_stability = 1 }
        }
    }
}
unrelated_mech = {
    available = { always = yes }
    powers = {
        unrelated_power = {
            max = 10
            default = 0
        }
    }
}
"#;

fn write_wp5_mod(root: &Path) {
    let write = |relative: &str, text: &str| {
        let file = root.join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write(
        "common/defines/government.lua",
        &format!("{GOVERNMENT_DEFINES}\nNDefines.NCountry.COUNTRY_DEVELOPMENT_SCALE = 12\n"),
    );
    write("common/governments/mini.txt", GOVERNMENT_DECLARATIONS);
    write("common/government_reforms/mini.txt", WP5_REFORMS);
    write("common/government_ranks/mini.txt", GOVERNMENT_RANKS);
    write(
        "common/government_mechanics/wp5_mechanics.txt",
        WP5_MECHANICS,
    );
    write(
        "history/countries/FRA - Fen.txt",
        "government = monarchy\nadd_government_reform = alpha_reform\ncapital = 2\ntechnology_group = belt\n",
    );
    write(
        "history/countries/ENG - Ember.txt",
        "government = monarchy\nadd_government_reform = beta_reform\ncapital = 5\ntechnology_group = belt\n",
    );
    let base_province = "owner = {owner}\ncontroller = {owner}\nadd_core = {owner}\nbase_tax = 8\nbase_production = 6\nbase_manpower = 5\ntrade_goods = reed\nlocal_autonomy = {autonomy}\n";
    write(
        "history/provinces/1 - Dawn.txt",
        &base_province
            .replace("{owner}", "FRA")
            .replace("{autonomy}", "20"),
    );
    write(
        "history/provinces/3 - Gale.txt",
        &base_province
            .replace("{owner}", "FRA")
            .replace("{autonomy}", "3"),
    );
    write(
        "history/provinces/4 - Rose.txt",
        &base_province
            .replace("{owner}", "ENG")
            .replace("{autonomy}", "20"),
    );
}

fn wp5_opening_with_overlay(overlay: &Path) -> OpeningWorld {
    write_wp5_mod(overlay);
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:wp5_query_protocol_fixture".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

fn wp5_opening() -> OpeningWorld {
    let overlay = tempdir().unwrap();
    wp5_opening_with_overlay(overlay.path())
}

fn wp5_world() -> (World, Simulation, GameDate) {
    let opening = wp5_opening();
    let start = opening.start_date();
    let mut world = opening.into_world();
    // 冻结 locked 资源，覆盖冻结阻断与账面可读性；其余资源保持默认。
    world
        .change_government_power(
            "FRA",
            "paid_mech",
            "locked",
            augustus_core::PowerChange::Freeze,
            start,
            Some(&["FRA"]),
            None,
        )
        .unwrap();
    world
        .change_government_power(
            "FRA",
            "wp5_mechanic",
            "frozen_power",
            augustus_core::PowerChange::Freeze,
            start,
            Some(&["FRA"]),
            None,
        )
        .unwrap();
    world.take_change_log();
    (world, Simulation::new(start), start)
}

fn reject_protocol_command(
    world: &mut World,
    simulation: &Simulation,
    kind: &str,
    args: &Map<String, Value>,
) -> (String, String) {
    let error = SessionEvents::default()
        .execute(world, simulation, Some("FRA"), kind, args)
        .err()
        .expect("rejected command");
    (error.code.to_owned(), error.message)
}

#[test]
fn government_mechanics_query_reports_own_resources_quotes_and_gaps() {
    use augustus_core::{
        GovernmentMechanicsView, InteractionPaymentExpectation, MechanicBlock, SupportCategory,
        SupportGapCode,
    };
    let (mut world, simulation, start) = wp5_world();
    let revision = world.change_log().revision;
    let history = world.government_history("FRA").unwrap().clone();
    let diagnostics = world.government_diagnostics().len();
    let session = session_read(&world, &simulation, Some("FRA"));
    let value = session.query("government_mechanics", &Map::new()).unwrap();
    let view: GovernmentMechanicsView = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(view.country, "FRA");
    assert_eq!(view.as_of, start);
    assert!(!view.read_only);
    assert!(view.can_submit);
    assert_eq!(
        view.mechanics
            .iter()
            .map(|mechanic| mechanic.id.as_str())
            .collect::<Vec<_>>(),
        ["wp5_mechanic", "paid_mech", "dormant_mech"]
    );
    assert!(!value.to_string().contains("unrelated_mech"));
    assert!(view.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "mechanic.unknown_mechanic"
            && diagnostic.mechanic_id.as_deref() == Some("missing_mech")
    }));
    // 与核心查询同源；观察焦点只读且不可提交。
    let QueryResponse::GovernmentMechanics(core_view) = world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("expected government mechanics view");
    };
    assert_eq!(*core_view, view);
    let QueryResponse::GovernmentMechanics(observer_view) = world.execute_query(
        &SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &[],
        LedgerPolicy::Standard,
        start,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("expected observer view");
    };
    assert!(observer_view.read_only);
    assert!(!observer_view.can_submit);
    assert_eq!(observer_view.mechanics.len(), view.mechanics.len());
    for (own, observed) in view.mechanics.iter().zip(&observer_view.mechanics) {
        assert_eq!(own.id, observed.id);
        assert_eq!(own.eligible, observed.eligible);
        for (own_action, observed_action) in own.interactions.iter().zip(&observed.interactions) {
            assert_eq!(own_action.id, observed_action.id);
            assert_eq!(own_action.quote, observed_action.quote);
            assert!(!observed_action.can_submit);
        }
    }
    // 无 tag 参数、观察者无焦点与外国席位均不泄露本国机制私有数据。
    let mut tagged = Map::new();
    tagged.insert("tag".into(), json!("ENG"));
    assert_eq!(
        session
            .query("government_mechanics", &tagged)
            .unwrap_err()
            .code,
        "query.invalid_argument"
    );
    assert_eq!(
        session_read(&world, &simulation, None)
            .query("government_mechanics", &Map::new())
            .unwrap_err()
            .code,
        "session.no_player"
    );
    let QueryResponse::GovernmentMechanics(eng_view) = world.execute_query(
        &SeatSyncTarget::Country("ENG".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("expected ENG view");
    };
    assert_eq!(eng_view.country, "ENG");
    assert!(
        eng_view
            .mechanics
            .iter()
            .all(|mechanic| mechanic.id != "unrelated_mech")
    );
    let observer_none = world.execute_query(
        &SeatSyncTarget::Observer { focus: None },
        &[],
        LedgerPolicy::Standard,
        start,
        &QueryRequest::GovernmentMechanics,
    );
    assert_eq!(observer_none, QueryResponse::Error(QueryError::NoCountry));

    let wp5 = &view.mechanics[0];
    assert_eq!(wp5.name_key, "ability_wp5_mechanic");
    assert_eq!(wp5.eligible, Some(true));
    assert!(wp5.supported);
    assert_eq!(wp5.block, None);
    let alert = wp5.alert.as_ref().expect("alert");
    assert_eq!(
        alert.icon_gfx.as_deref(),
        Some("GFX_alerticons_government_mechanics")
    );
    assert_eq!(alert.icon_index, Some(6));
    assert_eq!(
        wp5.powers
            .iter()
            .map(|power| power.id.as_str())
            .collect::<Vec<_>>(),
        ["authority", "frozen_power", "capped_dev"]
    );

    let authority = &wp5.powers[0];
    assert_eq!(authority.order, 0);
    assert_eq!(authority.gui.as_deref(), Some("authority_bar"));
    assert_eq!(authority.min_milli, 0);
    assert_eq!(authority.max_milli, 100_000);
    assert_eq!(authority.default_milli, 20_000);
    assert_eq!(authority.value_milli, Some(20_000));
    assert_eq!(authority.remainder_micro, Some(0));
    assert_eq!(authority.frozen, Some(false));
    assert!(authority.supported);
    assert_eq!(authority.block, None);
    assert!(
        authority
            .missing
            .iter()
            .any(|code| code == "unverified_ruler_conversion")
    );
    assert!(
        authority
            .missing
            .iter()
            .any(|code| code == "ruler_unverified")
    );
    assert!(authority.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnverifiedRulerConversion
            && gap.category == SupportCategory::Calibration
            && !gap.blocking
    }));
    let monthly = authority.monthly.as_ref().expect("authority monthly");
    assert_eq!(monthly.base_micro, 1_000_000);
    assert_eq!(monthly.ruler_micro, 0);
    assert!(monthly.ruler_unverified);
    assert_eq!(monthly.development_micro, 0);
    assert_eq!(monthly.monthly_sources_micro, 500_000);
    assert_eq!(monthly.suppressed_monthly_sources_micro, 0);
    assert_eq!(monthly.raw_monthly_micro, 1_500_000);
    assert_eq!(monthly.monthly_micro, 1_500_000);
    assert_eq!(monthly.projected_value_milli, 21_500);
    assert_eq!(monthly.projected_remainder_micro, 0);
    assert!(!monthly.held_frozen);
    assert!(!monthly.capped);
    assert_eq!(monthly.edge, None);
    assert_eq!(authority.passive_sources.len(), 1);
    assert_eq!(
        authority.passive_sources[0].source,
        ModifierSource::GovernmentReform {
            id: "alpha_reform".into()
        }
    );
    assert_eq!(authority.passive_sources[0].amount_micro, 500_000);

    let frozen = &wp5.powers[1];
    assert_eq!(frozen.value_milli, Some(5_000));
    assert_eq!(frozen.frozen, Some(true));
    assert_eq!(frozen.block, None);
    assert!(frozen.monthly.as_ref().unwrap().held_frozen);

    let capped = &wp5.powers[2];
    assert!(capped.supported);
    assert_eq!(capped.value_milli, None);
    assert_eq!(capped.frozen, None);
    assert_eq!(capped.monthly, None);
    assert_eq!(capped.block, Some(MechanicBlock::UnsupportedEffect));
    assert!(
        capped
            .missing
            .iter()
            .any(|code| code == "unverified_development_scaling")
    );
    assert!(capped.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnverifiedDevelopmentScaling
            && gap.category == SupportCategory::Calibration
            && !gap.blocking
    }));

    let spend = &wp5.interactions[0];
    assert_eq!(spend.id, "spend_authority");
    assert_eq!(spend.name_key, "spend_authority");
    assert_eq!(spend.desc_key, "spend_authority_desc");
    assert_eq!(spend.icon.as_deref(), Some("GFX_wp5_action"));
    assert_eq!(spend.gui.as_deref(), Some("wp5_action_gui"));
    assert_eq!(spend.order, 0);
    assert_eq!(spend.cooldown_token, "shared_focus");
    assert_eq!(spend.cooldown_desc.as_deref(), Some("shared_focus_desc"));
    assert_eq!(spend.group_ready_on, None);
    assert_eq!(spend.eligible, Some(true));
    assert!(spend.supported);
    assert!(spend.available);
    assert!(spend.can_submit);
    assert_eq!(spend.block, None);
    assert_eq!(spend.cost_type.as_deref(), Some("authority"));
    assert_eq!(spend.cost_milli, Some(10_000));
    assert_eq!(spend.affordable, Some(true));
    assert_eq!(spend.cooldown_years, Some(5));
    assert_eq!(spend.effect_keys, ["add_stability"]);
    let quote = spend.quote.as_ref().expect("spend quote");
    assert_eq!(
        *quote,
        world
            .quote_government_interaction(
                "FRA",
                "wp5_mechanic",
                "spend_authority",
                start,
                Some(&["FRA"])
            )
            .unwrap()
    );
    assert_eq!(spend.expected, quote.expected);
    assert_eq!(
        spend.expected.as_ref().unwrap().payment,
        InteractionPaymentExpectation::Power {
            power_id: "authority".into(),
            cost_milli: 10_000,
            balance_milli: 20_000,
            remainder_micro: 0,
        }
    );
    assert_eq!(spend.expected.as_ref().unwrap().serial, 0);
    assert_eq!(spend.expected.as_ref().unwrap().government_kind, "monarchy");
    assert_eq!(spend.expected.as_ref().unwrap().token, "shared_focus");
    assert_eq!(spend.expected.as_ref().unwrap().ready_on, None);
    assert_eq!(spend.expected.as_ref().unwrap().cooldown_years, 5);

    let free = &wp5.interactions[2];
    assert_eq!(free.id, "free_focus");
    assert_eq!(free.cooldown_token, "free_focus");
    assert_eq!(free.cooldown_years, Some(0));
    assert!(free.available);
    assert!(free.can_submit);
    assert_eq!(free.cost_type, None);
    assert_eq!(free.cost_milli, None);
    assert_eq!(
        free.expected.as_ref().unwrap().payment,
        InteractionPaymentExpectation::None
    );
    let unsupported = &wp5.interactions[3];
    assert_eq!(unsupported.id, "unsupported_action");
    assert!(!unsupported.supported);
    assert!(!unsupported.available);
    assert!(!unsupported.can_submit);
    assert_eq!(unsupported.block, Some(MechanicBlock::UnsupportedEffect));
    assert!(
        unsupported
            .missing
            .iter()
            .any(|code| code == "empty_effect")
    );
    assert_eq!(
        unsupported.quote.as_ref().unwrap().block,
        Some(MechanicBlock::UnsupportedEffect)
    );

    let paid = &view.mechanics[1];
    assert_eq!(paid.eligible, Some(true));
    assert!(paid.supported);
    let big = &paid.interactions[0];
    assert_eq!(big.id, "big_spend");
    assert!(!big.available);
    assert!(!big.can_submit);
    assert_eq!(big.block, Some(MechanicBlock::InsufficientPower));
    assert_eq!(big.affordable, Some(false));
    assert_eq!(big.cost_milli, Some(50_000));
    assert_eq!(
        big.expected.as_ref().unwrap().payment,
        InteractionPaymentExpectation::Power {
            power_id: "limited".into(),
            cost_milli: 50_000,
            balance_milli: 0,
            remainder_micro: 0,
        }
    );
    let frozen_action = &paid.interactions[1];
    assert_eq!(frozen_action.id, "frozen_spend");
    assert!(!frozen_action.available);
    assert!(!frozen_action.can_submit);
    assert_eq!(frozen_action.block, Some(MechanicBlock::Frozen));
    assert_eq!(frozen_action.affordable, Some(false));

    let dormant = &view.mechanics[2];
    assert_eq!(dormant.eligible, Some(false));
    assert!(dormant.supported);
    assert_eq!(dormant.block, Some(MechanicBlock::Inactive));
    assert_eq!(dormant.powers[0].value_milli, None);
    assert_eq!(dormant.powers[0].block, Some(MechanicBlock::Inactive));
    assert_eq!(dormant.interactions[0].eligible, Some(false));
    assert!(!dormant.interactions[0].available);
    assert!(!dormant.interactions[0].can_submit);
    assert_eq!(dormant.interactions[0].block, Some(MechanicBlock::Inactive));
    assert_eq!(dormant.interactions[0].expected, None);

    // `country` 报告仅给本国附带轻量摘要，不含交互报价或他国私有资源。
    let own_country = session.query("country", &Map::new()).unwrap();
    let summary = &own_country["government_mechanics"];
    assert_eq!(summary["country"], "FRA");
    assert_eq!(summary["mechanics"][0]["id"], "wp5_mechanic");
    assert_eq!(summary["mechanics"][0]["powers"][0]["value_milli"], 20_000);
    assert!(!summary.to_string().contains("spend_authority"));
    let mut foreign_args = Map::new();
    foreign_args.insert("tag".into(), json!("ENG"));
    let foreign_country = session.query("country", &foreign_args).unwrap();
    assert!(foreign_country.get("government_mechanics").is_none());
    let observer_foreign = session_read(&world, &simulation, None)
        .query("country", &foreign_args)
        .unwrap();
    assert!(observer_foreign.get("government_mechanics").is_none());

    // 查询只读：不改状态、不推进时间、不标脏、不写缓存到权威世界。
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(world.government_history("FRA").unwrap(), &history);
    assert_eq!(world.government_diagnostics().len(), diagnostics);
    assert_eq!(
        world
            .power_balance("FRA", "wp5_mechanic", "authority", start, Some(&["FRA"]))
            .unwrap()
            .value_milli,
        20_000
    );
    // 外国席位只读取本国状态：FRA 私有余额变化不泄露进 ENG 视图。
    world
        .change_government_power(
            "FRA",
            "wp5_mechanic",
            "authority",
            augustus_core::PowerChange::SetMilli(77_777),
            start,
            Some(&["FRA"]),
            None,
        )
        .unwrap();
    let revision_after_write = world.change_log().revision;
    let QueryResponse::GovernmentMechanics(own_after) = world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("expected FRA view");
    };
    assert_eq!(own_after.mechanics[0].powers[0].value_milli, Some(77_777));
    let QueryResponse::GovernmentMechanics(eng_after) = world.execute_query(
        &SeatSyncTarget::Country("ENG".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("expected ENG view");
    };
    assert_eq!(eng_after.mechanics[0].powers[0].value_milli, Some(20_000));
    assert!(
        !serde_json::to_string(&*eng_after)
            .unwrap()
            .contains("77777")
    );
    assert_eq!(world.change_log().revision, revision_after_write);
}

#[test]
fn government_mechanics_legal_actions_share_quotes_and_execute_through_protocol() {
    use augustus_core::{InteractionExpectation, MechanicBlock};
    let (mut world, simulation, start) = wp5_world();
    let session = session_read(&world, &simulation, Some("FRA"));
    let menu = session.legal("government_mechanics", &Map::new()).unwrap();
    let actions = menu["actions"].as_array().unwrap();
    assert_eq!(
        actions
            .iter()
            .map(|action| action["args"]["interaction_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "spend_authority",
            "alternate_focus",
            "free_focus",
            "unsupported_action",
            "big_spend",
            "frozen_spend",
            "dormant_action"
        ]
    );
    for action in actions {
        assert_eq!(action["kind"], "use_government_interaction");
        assert_eq!(action["can_submit"], action["available"]);
        assert!(action["args"]["mechanic_id"].is_string());
        assert!(action["args"]["interaction_id"].is_string());
    }
    let view: augustus_core::GovernmentMechanicsView =
        serde_json::from_value(session.query("government_mechanics", &Map::new()).unwrap())
            .unwrap();
    for action in actions {
        let mechanic = view
            .mechanics
            .iter()
            .find(|mechanic| mechanic.id == action["args"]["mechanic_id"].as_str().unwrap())
            .unwrap();
        let interaction = mechanic
            .interactions
            .iter()
            .find(|item| item.id == action["args"]["interaction_id"].as_str().unwrap())
            .unwrap();
        assert_eq!(
            action["quote"],
            interaction
                .quote
                .as_ref()
                .map_or(Value::Null, |quote| json!(quote))
        );
        assert_eq!(action["available"], interaction.available);
        assert_eq!(action["can_submit"], interaction.can_submit);
    }
    let spend = actions
        .iter()
        .find(|action| action["args"]["interaction_id"] == "spend_authority")
        .unwrap();
    assert_eq!(spend["available"], true);
    assert_eq!(spend["can_submit"], true);
    assert!(spend["error_code"].is_null());
    assert_eq!(spend["args"]["mechanic_id"], "wp5_mechanic");
    let expected: InteractionExpectation =
        serde_json::from_value(spend["args"]["expected"].clone()).unwrap();
    assert_eq!(expected.token, "shared_focus");
    assert_eq!(expected.serial, 0);
    let filtered = session
        .legal(
            "government_mechanics",
            &Map::from_iter([("mechanic_id".into(), json!("paid_mech"))]),
        )
        .unwrap();
    assert_eq!(
        filtered["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|action| action["args"]["interaction_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["big_spend", "frozen_spend"]
    );
    let unknown_filter = session
        .legal(
            "government_mechanics",
            &Map::from_iter([("mechanic_id".into(), json!("unrelated_mech"))]),
        )
        .unwrap();
    assert!(unknown_filter["actions"].as_array().unwrap().is_empty());
    let mut bad_filter = Map::new();
    bad_filter.insert("mechanic_id".into(), json!(""));
    assert_eq!(
        session
            .legal("government_mechanics", &bad_filter)
            .unwrap_err()
            .code,
        "legal.invalid_argument"
    );
    let mut extra_arg = Map::new();
    extra_arg.insert("tag".into(), json!("ENG"));
    assert_eq!(
        session
            .legal("government_mechanics", &extra_arg)
            .unwrap_err()
            .code,
        "legal.invalid_argument"
    );
    assert_eq!(
        session_read(&world, &simulation, None)
            .legal("government_mechanics", &Map::new())
            .unwrap_err()
            .code,
        "session.no_player"
    );

    // 可用项 kind/args 原样交 execute_command 成功；余额、冷却、serial 与事件 58 一致。
    let stability_before = world.country("FRA").unwrap().stability;
    let spend_kind = spend["kind"].as_str().unwrap();
    let spend_args = spend["args"].as_object().unwrap().clone();
    let reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            spend_kind,
            &spend_args,
        )
        .unwrap();
    assert_eq!(
        world
            .power_balance("FRA", "wp5_mechanic", "authority", start, Some(&["FRA"]))
            .unwrap()
            .value_milli,
        10_000
    );
    let state = world.country("FRA").unwrap().government_mechanics();
    assert_eq!(state.interaction_serial, 1);
    let ready = start.checked_add_months(60).unwrap();
    assert_eq!(state.cooldown("shared_focus"), Some(ready));
    assert_eq!(
        world.country("FRA").unwrap().stability,
        (stability_before + 1).min(3)
    );
    assert_eq!(reply.events.len(), 1);
    assert_eq!(
        reply.events[0].kind,
        EventKind::GovernmentInteractionUsed {
            country: "FRA".into(),
            mechanic_id: "wp5_mechanic".into(),
            interaction_id: "spend_authority".into(),
        }
    );

    let after = SessionRead {
        world: &world,
        simulation: &simulation,
        player: Some("FRA"),
        events: None,
        status: Value::Null,
        country_name: &country_label,
        province_name: &province_label,
    };
    let after_view: augustus_core::GovernmentMechanicsView =
        serde_json::from_value(after.query("government_mechanics", &Map::new()).unwrap()).unwrap();
    let after_wp5 = &after_view.mechanics[0];
    let after_authority = &after_wp5.powers[0];
    assert_eq!(after_authority.value_milli, Some(10_000));
    let after_spend = &after_wp5.interactions[0];
    assert!(!after_spend.available);
    assert_eq!(after_spend.block, Some(MechanicBlock::Cooldown));
    assert_eq!(after_spend.ready_on, Some(ready));
    assert_eq!(after_spend.group_ready_on, Some(ready));
    assert_eq!(after_spend.expected.as_ref().unwrap().serial, 1);
    assert_eq!(after_spend.expected.as_ref().unwrap().ready_on, Some(ready));
    let after_alternate = &after_wp5.interactions[1];
    assert_eq!(after_alternate.block, Some(MechanicBlock::Cooldown));
    assert_eq!(after_alternate.ready_on, Some(ready));
    assert_eq!(after_alternate.cooldown_token, "shared_focus");
    assert_eq!(after_alternate.cooldown_years, Some(2));
    let after_free = &after_wp5.interactions[2];
    assert!(after_free.available);
    assert!(after_free.can_submit);
    assert_eq!(after_free.expected.as_ref().unwrap().serial, 1);
    let after_menu = after.legal("government_mechanics", &Map::new()).unwrap();
    let legal_spend = after_menu["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["args"]["interaction_id"] == "spend_authority")
        .unwrap();
    assert_eq!(legal_spend["available"], false);
    assert_eq!(legal_spend["error_code"], "mechanic.cooldown");
    assert_eq!(legal_spend["quote"]["block"], "cooldown");

    // 过时 quote 报 mechanic.stale_quote 且不重复扣款/发事件。
    let revision = world.change_log().revision;
    let stale = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            spend_kind,
            &spend_args,
        )
        .err()
        .expect("stale quote");
    assert_eq!(stale.code, "mechanic.stale_quote");
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(
        world
            .power_balance("FRA", "wp5_mechanic", "authority", start, Some(&["FRA"]))
            .unwrap()
            .value_milli,
        10_000
    );

    // 冷却中与已过期日期边界：日期到达 ready_on 当日可再次使用（不同共享 token 动作）。
    let alternate_ready = world
        .quote_government_interaction(
            "FRA",
            "wp5_mechanic",
            "alternate_focus",
            ready,
            Some(&["FRA"]),
        )
        .unwrap();
    assert!(alternate_ready.available, "{alternate_ready:?}");
    assert_eq!(alternate_ready.ready_on, None);
    // 资源不足、冻结与休眠项拒绝：合法参数也不得绕过权威门。
    let big = after_menu["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["args"]["interaction_id"] == "big_spend")
        .unwrap();
    let insufficient = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            big["kind"].as_str().unwrap(),
            big["args"].as_object().unwrap(),
        )
        .err()
        .expect("insufficient power");
    assert_eq!(insufficient.code, "mechanic.insufficient_power");
    assert_eq!(big["error_code"], "mechanic.insufficient_power");
    let frozen = after_menu["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["args"]["interaction_id"] == "frozen_spend")
        .unwrap();
    let frozen_error = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            frozen["kind"].as_str().unwrap(),
            frozen["args"].as_object().unwrap(),
        )
        .err()
        .expect("frozen power");
    assert_eq!(frozen_error.code, "mechanic.frozen");
    assert_eq!(frozen["error_code"], "mechanic.frozen");
    let dormant = actions
        .iter()
        .find(|action| action["args"]["interaction_id"] == "dormant_action")
        .unwrap();
    assert_eq!(dormant["error_code"], "mechanic.inactive");
    assert!(dormant["args"].get("expected").is_none());

    // free_focus 零价零冷却成功，序号推进；存量与冷却保持。
    let free = after_menu["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["args"]["interaction_id"] == "free_focus")
        .unwrap();
    let free_reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            free["kind"].as_str().unwrap(),
            free["args"].as_object().unwrap(),
        )
        .unwrap();
    assert_eq!(free_reply.events.len(), 1);
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        2
    );
    assert_eq!(
        world
            .country("FRA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared_focus"),
        Some(ready)
    );
}

#[test]
fn use_government_interaction_decode_rejects_malformed_and_foreign_inputs() {
    use augustus_core::{Command as CoreCommand, InteractionExpectation};
    let (mut world, simulation, start) = wp5_world();
    let session = session_read(&world, &simulation, Some("FRA"));
    let menu = session.legal("government_mechanics", &Map::new()).unwrap();
    let actions = menu["actions"].as_array().unwrap();
    let spend = actions
        .iter()
        .find(|action| action["args"]["interaction_id"] == "spend_authority")
        .unwrap();
    let kind = spend["kind"].as_str().unwrap();
    let valid_args = spend["args"].as_object().unwrap().clone();
    let decoded =
        augustus_core::debug::protocol::command_args::decode(kind, &valid_args, "FRA").unwrap();
    let CoreCommand::UseGovernmentInteraction {
        country,
        mechanic_id,
        interaction_id,
        expected,
    } = decoded
    else {
        panic!("expected UseGovernmentInteraction");
    };
    assert_eq!(country, "FRA");
    assert_eq!(mechanic_id, "wp5_mechanic");
    assert_eq!(interaction_id, "spend_authority");
    assert_eq!(
        expected,
        serde_json::from_value::<InteractionExpectation>(spend["args"]["expected"].clone())
            .unwrap()
    );
    let revision = world.change_log().revision;
    let mut no_expected = valid_args.clone();
    no_expected.remove("expected");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &no_expected).0,
        "command.invalid_argument"
    );
    let mut missing_field = valid_args.clone();
    missing_field["expected"]
        .as_object_mut()
        .unwrap()
        .remove("ready_on");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &missing_field).0,
        "command.invalid_argument"
    );
    let mut missing_payment = valid_args.clone();
    missing_payment["expected"]
        .as_object_mut()
        .unwrap()
        .remove("payment");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &missing_payment).0,
        "command.invalid_argument"
    );
    let mut extra_expected = valid_args.clone();
    extra_expected["expected"]
        .as_object_mut()
        .unwrap()
        .insert("available".into(), json!(true));
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &extra_expected).0,
        "command.invalid_argument"
    );
    let mut claimed_top = valid_args.clone();
    claimed_top.insert("available".into(), json!(true));
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &claimed_top).0,
        "command.invalid_argument"
    );
    let mut claimed_cost = valid_args.clone();
    claimed_cost.insert("cost_milli".into(), json!(0));
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &claimed_cost).0,
        "command.invalid_argument"
    );
    let mut bad_serial = valid_args.clone();
    bad_serial["expected"]["serial"] = json!("0");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &bad_serial).0,
        "command.invalid_argument"
    );
    let mut bad_cooldown = valid_args.clone();
    bad_cooldown["expected"]["cooldown_years"] = json!(-1);
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &bad_cooldown).0,
        "command.invalid_argument"
    );
    let mut bad_ready = valid_args.clone();
    bad_ready["expected"]["ready_on"] = json!("not-a-date");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &bad_ready).0,
        "command.invalid_argument"
    );
    let mut bad_payment = valid_args.clone();
    bad_payment["expected"]["payment"] = json!("power");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &bad_payment).0,
        "command.invalid_argument"
    );
    let mut negative_cost = valid_args.clone();
    negative_cost["expected"]["payment"]["power"]["cost_milli"] = json!(-10);
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &negative_cost).0,
        "command.invalid_argument"
    );
    let mut bad_remainder = valid_args.clone();
    bad_remainder["expected"]["payment"]["power"]["remainder_micro"] = json!(1000);
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &bad_remainder).0,
        "command.invalid_argument"
    );
    let mut payment_extra = valid_args.clone();
    payment_extra["expected"]["payment"]["power"]
        .as_object_mut()
        .unwrap()
        .insert("available".into(), json!(true));
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &payment_extra).0,
        "command.invalid_argument"
    );
    let mut bad_mechanic_id = valid_args.clone();
    bad_mechanic_id["mechanic_id"] = json!("bad id");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &bad_mechanic_id).0,
        "command.invalid_argument"
    );
    let mut empty_interaction = valid_args.clone();
    empty_interaction["interaction_id"] = json!("");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &empty_interaction).0,
        "command.invalid_argument"
    );
    let mut slash_id = valid_args.clone();
    slash_id["mechanic_id"] = json!("../wp5_mechanic");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &slash_id).0,
        "command.invalid_argument"
    );
    let mut long_id = valid_args.clone();
    long_id["mechanic_id"] = json!("m".repeat(129));
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &long_id).0,
        "command.invalid_argument"
    );
    let mut foreign_country = valid_args.clone();
    foreign_country.insert("country".into(), json!("ENG"));
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &foreign_country).0,
        "mechanic.no_permission"
    );
    let mut same_country = valid_args.clone();
    same_country.insert("country".into(), json!("FRA"));
    assert!(
        augustus_core::debug::protocol::command_args::decode(kind, &same_country, "FRA").is_ok()
    );
    let mut extra_target = valid_args.clone();
    extra_target.insert("target".into(), json!("ENG"));
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &extra_target).0,
        "command.invalid_argument"
    );
    let mut unknown_mechanic = valid_args.clone();
    unknown_mechanic["mechanic_id"] = json!("ghost_mech");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &unknown_mechanic).0,
        "mechanic.unknown_mechanic"
    );
    let mut unknown_interaction = valid_args.clone();
    unknown_interaction["interaction_id"] = json!("ghost_action");
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &unknown_interaction).0,
        "mechanic.unknown_interaction"
    );
    let observer = SessionEvents::default()
        .execute(&mut world, &simulation, None, kind, &valid_args)
        .err()
        .expect("observer rejected");
    assert_eq!(observer.code, "session.no_player");
    let mut tampered = valid_args.clone();
    tampered["expected"]["payment"]["power"]["balance_milli"] = json!(999_000);
    assert_eq!(
        reject_protocol_command(&mut world, &simulation, kind, &tampered).0,
        "mechanic.stale_quote"
    );
    let non_playable = world
        .execute(
            CoreCommand::UseGovernmentInteraction {
                country: "ZZZ".into(),
                mechanic_id: "wp5_mechanic".into(),
                interaction_id: "spend_authority".into(),
                expected,
            },
            start,
        )
        .unwrap_err();
    assert_eq!(non_playable.error_code(), "mechanic.no_permission");
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(
        world
            .power_balance("FRA", "wp5_mechanic", "authority", start, Some(&["FRA"]))
            .unwrap()
            .value_milli,
        20_000
    );
}

struct McpClient {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    lines: std::sync::mpsc::Receiver<String>,
    next_id: u64,
}

impl McpClient {
    fn spawn() -> Self {
        use std::process::{Command as ProcessCommand, Stdio};
        let exe = env!("CARGO_BIN_EXE_augustus");
        let mut child = ProcessCommand::new(exe)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn augustus mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::io::BufRead;
            let reader = std::io::BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) if !line.trim().is_empty() => {
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
            next_id: 0,
        }
    }

    fn write_message(&mut self, message: Value) {
        use std::io::Write;
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.write_message(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.write_message(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "timed out waiting for {method}");
            let line = self
                .lines
                .recv_timeout(remaining)
                .unwrap_or_else(|_| panic!("timed out waiting for {method}"));
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|error| panic!("invalid MCP line {line}: {error}"));
            if message.get("id").and_then(Value::as_u64) == Some(id) {
                assert!(
                    message.get("error").is_none(),
                    "{method} failed: {}",
                    message["error"]
                );
                return message.get("result").cloned().unwrap_or(Value::Null);
            }
        }
    }

    fn call(&mut self, name: &str, arguments: Value) -> Value {
        let result = self.request("tools/call", json!({"name": name, "arguments": arguments}));
        result
            .get("structuredContent")
            .cloned()
            .unwrap_or_else(|| panic!("missing structuredContent for {name}: {result}"))
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn real_mcp_process_runs_government_mechanics_end_to_end_chain() {
    let directory = tempdir().unwrap();
    write_wp5_mod(&directory.path().join("mod"));
    let manifest = directory.path().join("overlays.json");
    fs::write(
        &manifest,
        serde_json::to_vec(&json!([{
            "id": "mod:wp5_mcp_fixture",
            "kind": "mod",
            "root": "mod",
            "replace_paths": []
        }]))
        .unwrap(),
    )
    .unwrap();
    let save_path = directory.path().join("wp5_chain.json");
    let mut client = McpClient::spawn();
    let initialized = client.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "wp5-test", "version": "1.0"}
        }),
    );
    assert!(initialized.get("protocolVersion").is_some());
    client.notify("notifications/initialized", json!({}));

    // 不新增 MCP 工具，描述包含新查询/合法动作/命令接线。
    let tools = client.request("tools/list", json!({}));
    let tools = tools["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 13);
    let description = |name: &str| -> String {
        tools.iter().find(|tool| tool["name"] == name).unwrap()["description"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(description("query_state").contains("government_mechanics"));
    assert!(description("legal_actions").contains("government_mechanics"));
    assert!(description("execute_command").contains("use_government_interaction"));
    let tool_names: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(!tool_names.iter().any(|name| name.contains("cash")));

    let start = client.call(
        "session_start",
        json!({
            "mode": "headless",
            "game_dir": ROOT,
            "country": "FRA",
            "overlays": manifest
        }),
    );
    assert_eq!(start["ok"], true, "{start}");
    assert_eq!(start["data"]["country"], "FRA");

    let initial = client.call(
        "query_state",
        json!({"kind": "government_mechanics", "args": {}}),
    );
    assert_eq!(initial["ok"], true, "{initial}");
    let initial_view = &initial["data"];
    assert_eq!(initial_view["country"], "FRA");
    assert_eq!(initial_view["can_submit"], true);
    assert_eq!(initial_view["mechanics"][0]["id"], "wp5_mechanic");
    assert_eq!(
        initial_view["mechanics"][0]["powers"][0]["value_milli"],
        20_000
    );
    let initial_json = initial_view.to_string();
    assert!(!initial_json.contains("unrelated_mech"));
    assert!(initial_json.contains("missing_mech"));
    assert_eq!(
        client.call(
            "query_state",
            json!({"kind": "government_mechanics", "args": {"tag": "ENG"}})
        )["code"],
        "query.invalid_argument"
    );

    let legal = client.call(
        "legal_actions",
        json!({"scope": "government_mechanics", "args": {}}),
    );
    assert_eq!(legal["ok"], true, "{legal}");
    let actions = legal["data"]["actions"].as_array().unwrap();
    let spend = actions
        .iter()
        .find(|action| action["args"]["interaction_id"] == "spend_authority")
        .unwrap()
        .clone();
    assert_eq!(spend["kind"], "use_government_interaction");
    assert_eq!(spend["available"], true);
    assert_eq!(spend["can_submit"], true);
    assert_eq!(spend["quote"]["cost_milli"], 10_000);
    assert!(spend["args"]["expected"].is_object());
    assert!(
        actions
            .iter()
            .any(|action| action["args"]["interaction_id"] == "big_spend"
                && action["available"] == false
                && action["error_code"] == "mechanic.insufficient_power")
    );

    let executed = client.call(
        "execute_command",
        json!({"kind": spend["kind"].clone(), "args": spend["args"].clone()}),
    );
    assert_eq!(executed["ok"], true, "{executed}");
    let delta = executed["events_delta"].as_array().unwrap();
    assert_eq!(delta.len(), 1, "{executed}");
    assert_eq!(delta[0]["kind"]["type"], "government_interaction_used");
    assert_eq!(delta[0]["kind"]["country"], "FRA");
    assert_eq!(delta[0]["kind"]["mechanic_id"], "wp5_mechanic");
    assert_eq!(delta[0]["kind"]["interaction_id"], "spend_authority");

    let polled = client.call(
        "poll_events",
        json!({
            "since_seq": 0,
            "since_ai_seq": 0,
            "country": "FRA",
            "types": ["government_interaction_used"]
        }),
    );
    assert_eq!(polled["ok"], true, "{polled}");
    let events = polled["events_delta"].as_array().unwrap();
    assert_eq!(events.len(), 1, "{polled}");
    assert_eq!(events[0]["kind"]["type"], "government_interaction_used");
    let other_type = client.call(
        "poll_events",
        json!({
            "since_seq": 0,
            "since_ai_seq": 0,
            "country": "FRA",
            "types": ["war_declared"]
        }),
    );
    assert!(other_type["events_delta"].as_array().unwrap().is_empty());

    let after = client.call(
        "query_state",
        json!({"kind": "government_mechanics", "args": {}}),
    );
    assert_eq!(after["ok"], true, "{after}");
    let after_view = &after["data"];
    assert_eq!(
        after_view["mechanics"][0]["powers"][0]["value_milli"],
        10_000
    );
    let after_spend = after_view["mechanics"][0]["interactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["id"] == "spend_authority")
        .unwrap();
    assert_eq!(after_spend["available"], false);
    assert_eq!(after_spend["block"], "cooldown");
    assert_eq!(after_spend["expected"]["serial"], 1);
    assert_eq!(
        after_spend["expected"]["payment"]["power"]["balance_milli"],
        10_000
    );
    let ready_on = after_spend["ready_on"].as_str().unwrap().to_owned();
    let after_free = after_view["mechanics"][0]["interactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["id"] == "free_focus")
        .unwrap();
    assert_eq!(after_free["available"], true);
    assert_eq!(after_free["can_submit"], true);
    assert_eq!(after_free["expected"]["serial"], 1);

    let saved = client.call("session_save", json!({"path": save_path}));
    assert_eq!(saved["ok"], true, "{saved}");
    let loaded = client.call("session_load", json!({"path": save_path}));
    assert_eq!(loaded["ok"], true, "{loaded}");
    let reloaded = client.call(
        "query_state",
        json!({"kind": "government_mechanics", "args": {}}),
    );
    assert_eq!(reloaded["ok"], true, "{reloaded}");
    assert_eq!(reloaded["data"], after["data"]);
    let reloaded_spend = reloaded["data"]["mechanics"][0]["interactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["id"] == "spend_authority")
        .unwrap();
    assert_eq!(reloaded_spend["ready_on"].as_str(), Some(ready_on.as_str()));
    assert_eq!(reloaded_spend["expected"]["serial"], 1);
    assert_eq!(
        reloaded["data"]["mechanics"][0]["powers"][0]["value_milli"],
        10_000
    );
}
