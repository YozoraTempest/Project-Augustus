// SPDX-License-Identifier: GPL-3.0-only

use std::{cell::Cell, fs, path::Path, time::Instant};

use augustus_cli::HeadlessRun;
use augustus_core::{
    Command, DirtyDomains, EventKind, EventSink, FaithBlock, FaithResourceKind,
    FaithResourceStatus, FaithResourcesView, FervorExpectation, FervorFocusChangeReason, GameDate,
    GovernmentProgressRules, GovernmentReformAction, GovernmentReformBlock, LedgerPolicy,
    ModifierKey, ModifierSource, Money, PoliticsRules, ProvinceKind, QueryRequest, QueryResponse,
    SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation, UnitKind, World,
    debug::{
        DebugContext,
        protocol::{SessionEvents, SessionRead},
    },
    query::QueryError,
    sync::{SeatFrame, SeatSyncTarget},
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

const FAITH_DEFINES: &str = r#"
NDefines.NCountry.MAX_FERVOR = 100.0
NDefines.NCountry.PIETY_PERCENTAGE_AT_NEW_RULER = 0.5
NDefines.NReligion = {
    STARTING_HARMONY = 50.0,
    YEARLY_HARMONY_INCREASE = 0.25,
    KARMA_RESTORE_ON_RULER_DEATH = 25,
}
"#;

const FAITH_RELIGIONS: &str = r#"
faith_group = {
    fervor_faith = { icon = 1 fervor = yes }
    piety_faith = { icon = 2 uses_piety = yes }
    plain_faith = { icon = 3 }
}
"#;

const FAITH_STATIC: &str = r#"
base_values = { monthly_fervor_increase = 1 }
peace = { monthly_fervor_increase = 1 }
prestige = { monthly_fervor_increase = 1 }
defender_of_faith = { monthly_fervor_increase = 1 }
positive_piety = { technology_cost = -0.1 }
"#;

const FAITH_FOCI: &str = r#"
fervor_trade = {
    cost = 3
    potential = { NOT = { has_country_flag = trade_closed } }
    trigger = {}
    effect = { global_trade_power = 0.1 trade_efficiency = 0.1 global_trade_goods_size_modifier = 0.05 }
}
fervor_stability = {
    cost = 3
    potential = { always = yes }
    trigger = {}
    effect = { development_cost = -0.1 global_unrest = -1 all_estate_loyalty_equilibrium = 0.1 }
}
fervor_war = {
    cost = 8
    trigger = {}
    effect = { land_morale = 0.1 naval_morale = 0.1 morale_damage = 0.05 }
}
fervor_closed = {
    cost = 3
    trigger = { has_country_flag = missing_gate }
    effect = { trade_efficiency = 0.1 }
}
fervor_bad_trigger = {
    cost = 3
    trigger = { unknown_moon_trigger = yes }
    effect = { trade_efficiency = 0.1 }
}
fervor_false_potential = {
    cost = 3
    potential = { always = no }
    trigger = {}
    effect = { trade_efficiency = 0.1 }
}
fervor_unknown_gate = {
    cost = 3
    trigger = { piety = 0 }
    effect = { trade_efficiency = 0.1 }
}
"#;

const FRA_FAITH_HISTORY_7: &str = "capital = 2\ntechnology_group = belt\nreligion = fervor_faith\nadd_prestige = 100\nadd_fervor = 7\n";
const FRA_FAITH_HISTORY_3: &str = "capital = 2\ntechnology_group = belt\nreligion = fervor_faith\nadd_prestige = 100\nadd_fervor = 3\n";
const ENG_FAITH_HISTORY_PIETY: &str =
    "capital = 5\ntechnology_group = belt\nreligion = piety_faith\nadd_piety = 0.5\n";

fn write_faith_mod(root: &Path, fra_history: &str, eng_history: &str, static_text: &str) {
    let write = |relative: &str, text: &str| {
        let file = root.join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write("common/defines/faith.lua", FAITH_DEFINES);
    write("common/religions/00_faith.txt", FAITH_RELIGIONS);
    write("common/static_modifiers/zz_faith.txt", static_text);
    write("common/fervor/00_foci.txt", FAITH_FOCI);
    write("history/countries/FRA - Fen.txt", fra_history);
    write("history/countries/ENG - Ember.txt", eng_history);
}

fn faith_opening_with(fra_history: &str, eng_history: &str, static_text: &str) -> OpeningWorld {
    let overlay = tempdir().unwrap();
    write_faith_mod(overlay.path(), fra_history, eng_history, static_text);
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:wp5_faith_fixture".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().to_owned()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap()
}

fn faith_opening() -> OpeningWorld {
    faith_opening_with(FRA_FAITH_HISTORY_7, ENG_FAITH_HISTORY_PIETY, FAITH_STATIC)
}

fn faith_start() -> (World, Simulation, GameDate) {
    let opening = faith_opening();
    let start = opening.start_date();
    let world = opening.into_world();
    (world, Simulation::new(start), start)
}

fn faith_view(session: &SessionRead<'_>) -> FaithResourcesView {
    serde_json::from_value(session.query("faith_resources", &Map::new()).unwrap()).unwrap()
}

#[test]
fn faith_resources_query_projects_authoritative_state_and_isolates_seats() {
    use augustus_core::FaithSupportGapCode;

    let (world, simulation, start) = faith_start();
    let session = session_read(&world, &simulation, Some("FRA"));
    let revision = world.change_log().revision;
    let before = serde_json::to_value(SavedGame::capture(&world, &simulation, "FRA")).unwrap();
    let view = faith_view(&session);
    let after = serde_json::to_value(SavedGame::capture(&world, &simulation, "FRA")).unwrap();
    assert_eq!(before, after, "read-only query must not mutate world state");
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(view.country, "FRA");
    assert_eq!(view.as_of, start);
    assert_eq!(view.religion.as_deref(), Some("fervor_faith"));
    assert_eq!(view.status, FaithResourceStatus::Active);
    assert_eq!(view.block, None);
    assert!(!view.read_only);
    assert!(view.can_submit);
    assert_eq!(view.revision, 0);

    let resource = view.resource.clone().expect("accessible resource");
    assert_eq!(
        resource,
        world
            .faith_resource("FRA", FaithResourceKind::Fervor)
            .unwrap()
    );
    assert_eq!(resource.kind, FaithResourceKind::Fervor);
    assert_eq!(resource.value_micro, 7_000_000);
    assert_eq!(resource.min_micro, 0);
    assert_eq!(resource.max_micro, 100_000_000);
    assert_eq!(resource.default_micro, 0);
    assert_eq!(resource.source, augustus_core::FaithBalanceSource::Stored);

    let monthly = view.monthly.clone().expect("monthly breakdown");
    assert_eq!(
        monthly,
        world
            .faith_monthly_breakdown("FRA", start, Some(&["FRA"]))
            .unwrap()
    );
    assert_eq!(monthly.declared_base_micro, 1_000_000);
    assert_eq!(monthly.condition_micro, 2_000_000);
    assert_eq!(monthly.external_micro, 0);
    assert_eq!(monthly.gross_income_micro, 3_000_000);
    assert_eq!(monthly.renewal_micro, 0);
    assert_eq!(monthly.projected_micro, 10_000_000);
    assert_eq!(monthly.net_change_micro, 3_000_000);
    assert!(monthly.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::DeferredSource && gap.id == "defender_of_faith"
    }));

    assert_eq!(
        view.focuses
            .iter()
            .map(|focus| focus.id.as_str())
            .collect::<Vec<_>>(),
        [
            "fervor_bad_trigger",
            "fervor_closed",
            "fervor_false_potential",
            "fervor_stability",
            "fervor_trade",
            "fervor_unknown_gate",
            "fervor_war",
        ]
    );
    let trade = view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_trade")
        .unwrap();
    let trade_quote = world
        .quote_fervor_focus("FRA", "fervor_trade", true, start, Some(&["FRA"]))
        .unwrap();
    assert!(!trade.active);
    assert_eq!(trade.cost_micro, Some(3_000_000));
    assert!(trade.can_enable);
    assert!(!trade.can_disable);
    assert_eq!(trade.block, None);
    assert_eq!(trade.expected, trade_quote.expected);
    let stability = view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_stability")
        .unwrap();
    assert!(stability.can_enable);
    assert_eq!(stability.cost_micro, Some(3_000_000));
    let closed = view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_closed")
        .unwrap();
    assert!(!closed.can_enable);
    assert!(!closed.can_disable);
    assert_eq!(closed.block, Some(FaithBlock::ConditionFailed));
    assert_eq!(
        world
            .quote_fervor_focus("FRA", "fervor_closed", true, start, Some(&["FRA"]))
            .unwrap()
            .block,
        Some(FaithBlock::ConditionFailed)
    );
    assert!(closed.expected.is_some());
    let false_potential = view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_false_potential")
        .unwrap();
    assert_eq!(false_potential.block, Some(FaithBlock::ConditionFailed));
    assert!(false_potential.expected.is_some());
    let war = view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_war")
        .unwrap();
    assert_eq!(war.block, Some(FaithBlock::UnsupportedEffect));
    assert_eq!(war.cost_micro, Some(8_000_000));
    assert_eq!(war.expected, None);
    assert!(war.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::UnsupportedEffect
            && gap.key.as_deref() == Some("morale_damage")
    }));
    let bad_trigger = view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_bad_trigger")
        .unwrap();
    assert_eq!(bad_trigger.block, Some(FaithBlock::UnsupportedRule));
    assert_eq!(bad_trigger.expected, None);
    let unknown_gate = view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_unknown_gate")
        .unwrap();
    assert_eq!(unknown_gate.block, Some(FaithBlock::UnknownCondition));
    assert!(unknown_gate.expected.is_some());
    assert!(view.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::DeferredSource && gap.id == "defender_of_faith"
    }));
    assert!(view.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::UnsupportedEffect && gap.id == "fervor_war"
    }));

    // 与核心 Query 分支同源；受限账本不改变本国私有行读取。
    let request = QueryRequest::FaithResources;
    let payload = serde_json::to_vec(&request).unwrap();
    assert_eq!(
        serde_json::from_slice::<QueryRequest>(&payload).unwrap(),
        request
    );
    let response = world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &request,
    );
    let QueryResponse::FaithResources(core_view) = response else {
        panic!("expected faith resources view");
    };
    assert_eq!(*core_view, view);
    let QueryResponse::FaithResources(limited_view) = world.execute_query(
        &SeatSyncTarget::Country("FRA".into()),
        &[],
        LedgerPolicy::Limited,
        start,
        &request,
    ) else {
        panic!("expected limited faith resources view");
    };
    assert_eq!(*limited_view, view);

    // 观察焦点只读：保留可读数值与操作性，但去掉 expected 且不可提交。
    let QueryResponse::FaithResources(observer_view) = world.execute_query(
        &SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        &[],
        LedgerPolicy::Standard,
        start,
        &request,
    ) else {
        panic!("expected observer faith view");
    };
    assert!(observer_view.read_only);
    assert!(!observer_view.can_submit);
    assert_eq!(observer_view.status, FaithResourceStatus::Active);
    assert_eq!(observer_view.resource, view.resource);
    assert_eq!(observer_view.monthly, view.monthly);
    assert_eq!(observer_view.focuses.len(), view.focuses.len());
    for (own_focus, observed_focus) in view.focuses.iter().zip(&observer_view.focuses) {
        assert_eq!(own_focus.id, observed_focus.id);
        assert_eq!(own_focus.active, observed_focus.active);
        assert_eq!(own_focus.cost_micro, observed_focus.cost_micro);
        assert_eq!(own_focus.can_enable, observed_focus.can_enable);
        assert_eq!(own_focus.can_disable, observed_focus.can_disable);
        assert_eq!(own_focus.block, observed_focus.block);
        assert_eq!(observed_focus.expected, None);
    }
    let QueryResponse::FaithResources(observer_eng) = world.execute_query(
        &SeatSyncTarget::Observer {
            focus: Some("ENG".into()),
        },
        &[],
        LedgerPolicy::Standard,
        start,
        &request,
    ) else {
        panic!("expected observer ENG view");
    };
    assert_eq!(observer_eng.country, "ENG");
    assert!(observer_eng.read_only);
    assert_eq!(observer_eng.religion.as_deref(), Some("piety_faith"));
    assert_eq!(
        observer_eng.resource.as_ref().unwrap().kind,
        FaithResourceKind::Piety
    );
    assert_eq!(observer_eng.resource.as_ref().unwrap().value_micro, 500_000);
    assert!(observer_eng.focuses.is_empty());
    assert!(
        !serde_json::to_string(&*observer_eng)
            .unwrap()
            .contains("7000000")
    );
    assert_eq!(
        world.execute_query(
            &SeatSyncTarget::Observer { focus: None },
            &[],
            LedgerPolicy::Standard,
            start,
            &request,
        ),
        QueryResponse::Error(QueryError::NoCountry)
    );
    let QueryResponse::FaithResources(eng_view) = world.execute_query(
        &SeatSyncTarget::Country("ENG".into()),
        &[],
        LedgerPolicy::Standard,
        start,
        &request,
    ) else {
        panic!("expected ENG view");
    };
    assert_eq!(eng_view.country, "ENG");
    assert!(!eng_view.read_only);
    assert_eq!(eng_view.resource.as_ref().unwrap().value_micro, 500_000);
    assert!(eng_view.focuses.is_empty());
    assert!(
        !serde_json::to_string(&eng_view)
            .unwrap()
            .contains("7000000")
    );
    assert_eq!(
        world.execute_query(
            &SeatSyncTarget::Country("ZZZ".into()),
            &[],
            LedgerPolicy::Standard,
            start,
            &request,
        ),
        QueryResponse::Error(QueryError::NoCountry)
    );

    // 额外字段、他国 tag 与本机无玩家席位一律拒绝。
    for args in [
        Map::from_iter([("tag".to_owned(), json!("ENG"))]),
        Map::from_iter([("country".to_owned(), json!("ENG"))]),
        Map::from_iter([("focus_id".to_owned(), json!("fervor_trade"))]),
        Map::from_iter([("tag".to_owned(), json!(1))]),
    ] {
        assert_eq!(
            session.query("faith_resources", &args).unwrap_err().code,
            "query.invalid_argument"
        );
    }
    assert_eq!(
        session_read(&world, &simulation, None)
            .query("faith_resources", &Map::new())
            .unwrap_err()
            .code,
        "session.no_player"
    );

    // country 报告仅在本国附带轻量摘要，不含报价或明细。
    let own_country = session.query("country", &Map::new()).unwrap();
    let summary = &own_country["faith_resources"];
    assert_eq!(summary["country"], "FRA");
    assert_eq!(summary["religion"], "fervor_faith");
    assert_eq!(summary["kind"], "fervor");
    assert_eq!(summary["value_micro"], 7_000_000);
    assert_eq!(summary["focus_count"], 0);
    let summary_text = summary.to_string();
    assert!(!summary_text.contains("focuses"));
    assert!(!summary_text.contains("monthly"));
    assert!(!summary_text.contains("fervor_trade"));
    let mut foreign_args = Map::new();
    foreign_args.insert("tag".into(), json!("ENG"));
    let foreign_country = session.query("country", &foreign_args).unwrap();
    assert!(foreign_country.get("faith_resources").is_none());
    let observer_foreign = session_read(&world, &simulation, None)
        .query("country", &foreign_args)
        .unwrap();
    assert!(observer_foreign.get("faith_resources").is_none());
    let eng_country = session_read(&world, &simulation, Some("ENG"))
        .query("country", &Map::new())
        .unwrap();
    assert_eq!(eng_country["faith_resources"]["kind"], "piety");
    assert_eq!(eng_country["faith_resources"]["value_micro"], 500_000);
    assert!(eng_country["faith_resources"].get("focuses").is_none());

    // 无宗教/未装配世界状态缺失返回空项与原因，不伪造 0。
    let base_opening = opening();
    let base_start = base_opening.start_date();
    let base_world = base_opening.into_world();
    let base_simulation = Simulation::new(base_start);
    let base_session = session_read(&base_world, &base_simulation, Some("FRA"));
    let missing = faith_view(&base_session);
    assert_eq!(missing.country, "FRA");
    assert_eq!(missing.religion, None);
    assert_eq!(missing.status, FaithResourceStatus::Inactive);
    assert_eq!(missing.block, Some(FaithBlock::Inactive));
    assert_eq!(missing.resource, None);
    assert_eq!(missing.monthly, None);
    assert!(missing.focuses.is_empty());
    assert_eq!(missing.revision, 0);
    let base_country = base_session.query("country", &Map::new()).unwrap();
    assert_eq!(base_country["faith_resources"]["kind"], Value::Null);
    assert_eq!(base_country["faith_resources"]["value_micro"], Value::Null);
    assert_eq!(base_country["faith_resources"]["focus_count"], 0);
}

fn legal_focus_action(menu: &Value, focus_id: &str, active: bool) -> Value {
    menu["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["args"]["focus_id"] == focus_id && action["args"]["active"] == active)
        .unwrap_or_else(|| panic!("missing legal action {focus_id} active={active}"))
        .clone()
}

fn protocol_error_code(
    world: &mut World,
    simulation: &Simulation,
    player: Option<&str>,
    kind: &str,
    args: &Map<String, Value>,
) -> String {
    SessionEvents::default()
        .execute(world, simulation, player, kind, args)
        .err()
        .unwrap_or_else(|| panic!("expected {kind} to be rejected"))
        .code
        .to_owned()
}

#[test]
fn faith_legal_actions_share_quotes_and_execute_through_protocol() {
    let (mut world, mut simulation, start) = faith_start();
    let session = session_read(&world, &simulation, Some("FRA"));
    let menu = session.legal("faith_resources", &Map::new()).unwrap();
    assert_eq!(menu["scope"], "faith_resources");
    let actions = menu["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 14);
    let focus_ids = [
        "fervor_bad_trigger",
        "fervor_closed",
        "fervor_false_potential",
        "fervor_stability",
        "fervor_trade",
        "fervor_unknown_gate",
        "fervor_war",
    ];
    for (index, action) in actions.iter().enumerate() {
        let focus_id = focus_ids[index / 2];
        let active = index % 2 == 0;
        assert_eq!(action["kind"], "set_fervor_focus");
        assert_eq!(action["args"]["focus_id"], focus_id);
        assert_eq!(action["args"]["active"], active);
        let quote = world.quote_fervor_focus("FRA", focus_id, active, start, Some(&["FRA"]));
        match quote {
            Ok(quote) => {
                assert_eq!(action["quote"], json!(quote));
                assert_eq!(action["available"], quote.available);
                assert_eq!(action["args"]["expected"], json!(quote.expected));
                if let Some(block) = quote.block {
                    assert_eq!(action["error_code"], block.error_code());
                } else {
                    assert!(action["error_code"].is_null());
                }
            }
            Err(error) => {
                assert!(action["quote"].is_null());
                assert_eq!(action["available"], false);
                assert!(action["args"].get("expected").is_none());
                assert_eq!(action["error_code"], error.error_code());
            }
        }
    }
    let disabled_unknown_gate = legal_focus_action(&menu, "fervor_unknown_gate", true);
    assert_eq!(disabled_unknown_gate["available"], false);
    assert_eq!(
        disabled_unknown_gate["error_code"],
        "faith.unknown_condition"
    );
    let disabled_war = legal_focus_action(&menu, "fervor_war", true);
    assert_eq!(disabled_war["available"], false);
    assert_eq!(disabled_war["error_code"], "faith.unsupported_effect");
    assert!(disabled_war["quote"].is_null());
    assert!(disabled_war["args"].get("expected").is_none());
    let disabled_bad_trigger = legal_focus_action(&menu, "fervor_bad_trigger", true);
    assert_eq!(disabled_bad_trigger["error_code"], "faith.unsupported_rule");
    assert!(disabled_bad_trigger["args"].get("expected").is_none());
    let disabled_closed = legal_focus_action(&menu, "fervor_closed", true);
    assert_eq!(disabled_closed["error_code"], "faith.condition_failed");
    assert!(disabled_closed["args"]["expected"].is_object());
    let disabled_false = legal_focus_action(&menu, "fervor_false_potential", true);
    assert_eq!(disabled_false["error_code"], "faith.condition_failed");

    // 未知/不兼容焦点过滤保持稳定规则错误码。
    let unknown = session
        .legal(
            "faith_resources",
            &Map::from_iter([("focus_id".to_owned(), json!("ghost_focus"))]),
        )
        .unwrap();
    let unknown_actions = unknown["actions"].as_array().unwrap();
    assert_eq!(unknown_actions.len(), 1);
    assert_eq!(unknown_actions[0]["kind"], "set_fervor_focus");
    assert_eq!(unknown_actions[0]["available"], false);
    assert_eq!(unknown_actions[0]["error_code"], "faith.unknown_focus");
    assert_eq!(unknown_actions[0]["args"]["focus_id"], "ghost_focus");
    assert!(unknown_actions[0]["args"].get("expected").is_none());
    assert!(unknown_actions[0]["quote"].is_null());
    let filtered = session
        .legal(
            "faith_resources",
            &Map::from_iter([("focus_id".to_owned(), json!("fervor_war"))]),
        )
        .unwrap();
    assert_eq!(filtered["actions"].as_array().unwrap().len(), 2);
    let filtered_enable = legal_focus_action(&filtered, "fervor_war", true);
    assert_eq!(filtered_enable["available"], false);
    assert_eq!(filtered_enable["error_code"], "faith.unsupported_effect");
    assert!(filtered_enable["quote"].is_null());
    let filtered_disable = legal_focus_action(&filtered, "fervor_war", false);
    assert_eq!(filtered_disable["available"], false);
    assert_eq!(filtered_disable["error_code"], "faith.already_set");
    for bad_args in [
        Map::from_iter([("tag".to_owned(), json!("ENG"))]),
        Map::from_iter([("country".to_owned(), json!("ENG"))]),
        Map::from_iter([("focus_id".to_owned(), json!(5))]),
        Map::from_iter([("focus_id".to_owned(), json!(" fervor_trade "))]),
        Map::from_iter([("focus_ids".to_owned(), json!(["fervor_trade"]))]),
    ] {
        assert_eq!(
            session
                .legal("faith_resources", &bad_args)
                .unwrap_err()
                .code,
            "legal.invalid_argument"
        );
    }
    assert_eq!(
        session_read(&world, &simulation, None)
            .legal("faith_resources", &Map::new())
            .unwrap_err()
            .code,
        "session.no_player"
    );
    // 他国席位只读取本国报价，不泄露 FRA 私有余额。
    let eng_menu = session_read(&world, &simulation, Some("ENG"))
        .legal("faith_resources", &Map::new())
        .unwrap();
    assert!(eng_menu["actions"].as_array().unwrap().is_empty());
    assert!(!eng_menu.to_string().contains("7000000"));
    let eng_unknown = session_read(&world, &simulation, Some("ENG"))
        .legal(
            "faith_resources",
            &Map::from_iter([("focus_id".to_owned(), json!("fervor_trade"))]),
        )
        .unwrap();
    assert_eq!(eng_unknown["actions"][0]["error_code"], "faith.inactive");
    assert!(!eng_unknown.to_string().contains("7000000"));

    // 可用项原样交 execute_command：扣费、焦点集合、修订号与私有事件一致。
    let trade_enable = legal_focus_action(&menu, "fervor_trade", true);
    assert_eq!(trade_enable["available"], true);
    assert!(trade_enable["error_code"].is_null());
    let trade_args = trade_enable["args"].as_object().unwrap().clone();
    let reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            &trade_args,
        )
        .unwrap();
    assert_eq!(reply.events.len(), 1);
    assert_eq!(
        reply.events[0].kind,
        EventKind::FervorFocusChanged {
            country: "FRA".into(),
            focus_id: "fervor_trade".into(),
            active: true,
            reason: FervorFocusChangeReason::Manual,
        }
    );
    let state = world.faith_resources("FRA").unwrap();
    assert_eq!(state.revision(), 1);
    assert_eq!(
        state.active_foci().iter().cloned().collect::<Vec<_>>(),
        ["fervor_trade"]
    );
    assert_eq!(
        world
            .faith_resource("FRA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        4_000_000
    );
    let domains = world.change_log().domains;
    assert!(domains.contains(DirtyDomains::FAITH));
    assert!(domains.contains(DirtyDomains::SCRIPT));
    assert!(domains.contains(DirtyDomains::MODIFIERS));
    assert!(domains.contains(DirtyDomains::TRADE));

    let after_session = session_read(&world, &simulation, Some("FRA"));
    let view = faith_view(&after_session);
    assert_eq!(view.revision, 1);
    assert_eq!(view.resource.as_ref().unwrap().value_micro, 4_000_000);
    let monthly = view.monthly.as_ref().unwrap();
    assert_eq!(monthly.current_micro, 4_000_000);
    assert_eq!(monthly.available_micro, 7_000_000);
    assert_eq!(monthly.renewal_micro, 3_000_000);
    assert_eq!(monthly.renewal_paid_micro, 3_000_000);
    assert_eq!(monthly.projected_micro, 4_000_000);
    assert_eq!(monthly.net_change_micro, 0);
    assert!(!monthly.insufficient);
    assert_eq!(
        monthly.projected_foci.iter().cloned().collect::<Vec<_>>(),
        ["fervor_trade"]
    );
    let after_trade = view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_trade")
        .unwrap();
    assert!(after_trade.active);
    assert!(!after_trade.can_enable);
    assert!(after_trade.can_disable);
    assert_eq!(after_trade.block, None);
    let disable_quote = world
        .quote_fervor_focus("FRA", "fervor_trade", false, start, Some(&["FRA"]))
        .unwrap();
    assert_eq!(after_trade.expected, disable_quote.expected);

    let after_menu = after_session.legal("faith_resources", &Map::new()).unwrap();
    assert_eq!(after_menu["actions"].as_array().unwrap().len(), 14);
    let already = legal_focus_action(&after_menu, "fervor_trade", true);
    assert_eq!(already["available"], false);
    assert_eq!(already["error_code"], "faith.already_set");
    assert!(already["args"]["expected"].is_object());
    assert_eq!(
        protocol_error_code(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            already["args"].as_object().unwrap(),
        ),
        "faith.already_set"
    );
    assert_eq!(world.faith_resources("FRA").unwrap().revision(), 1);
    assert_eq!(
        protocol_error_code(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            &trade_args,
        ),
        "faith.stale_quote"
    );
    assert_eq!(world.faith_resources("FRA").unwrap().revision(), 1);
    assert_eq!(
        world
            .faith_resource("FRA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        4_000_000
    );

    // 启用第二个焦点后余额不足覆盖续费：预测全停，月结按 ID 顺序发两条事件。
    let stability_enable = legal_focus_action(&after_menu, "fervor_stability", true);
    assert_eq!(stability_enable["available"], true);
    let stability_reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            stability_enable["args"].as_object().unwrap(),
        )
        .unwrap();
    assert_eq!(stability_reply.events.len(), 1);
    assert_eq!(world.faith_resources("FRA").unwrap().revision(), 2);
    assert_eq!(
        world
            .faith_resource("FRA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        1_000_000
    );
    assert_eq!(
        world
            .faith_resources("FRA")
            .unwrap()
            .active_foci()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        ["fervor_stability", "fervor_trade"]
    );
    let two_session = session_read(&world, &simulation, Some("FRA"));
    let two_view = faith_view(&two_session);
    let two_monthly = two_view.monthly.as_ref().unwrap();
    assert_eq!(two_monthly.current_micro, 1_000_000);
    assert_eq!(two_monthly.gross_income_micro, 3_000_000);
    assert_eq!(two_monthly.available_micro, 4_000_000);
    assert_eq!(two_monthly.renewal_micro, 6_000_000);
    assert_eq!(two_monthly.renewal_paid_micro, 0);
    assert_eq!(two_monthly.projected_micro, 4_000_000);
    assert_eq!(two_monthly.net_change_micro, 3_000_000);
    assert!(two_monthly.insufficient);
    assert!(two_monthly.projected_foci.is_empty());
    assert_eq!(
        two_monthly
            .stopped_foci
            .iter()
            .map(|stop| (stop.focus_id.as_str(), stop.reason))
            .collect::<Vec<_>>(),
        [
            ("fervor_stability", FervorFocusChangeReason::Insufficient),
            ("fervor_trade", FervorFocusChangeReason::Insufficient),
        ]
    );

    let mut sink = EventSink::new(16);
    let advanced =
        simulation.advance_days_with_events(&mut world, 20, Some("FRA"), Some(&mut sink));
    assert_eq!(advanced.days, 20);
    assert_eq!(
        simulation.clock().date(),
        GameDate::new(1444, 12, 1).unwrap()
    );
    let faith_events: Vec<_> = sink
        .drain()
        .filter(|event| matches!(event.kind, EventKind::FervorFocusChanged { .. }))
        .collect();
    assert_eq!(faith_events.len(), 2);
    assert_eq!(
        faith_events[0].kind,
        EventKind::FervorFocusChanged {
            country: "FRA".into(),
            focus_id: "fervor_stability".into(),
            active: false,
            reason: FervorFocusChangeReason::Insufficient,
        }
    );
    assert_eq!(
        faith_events[1].kind,
        EventKind::FervorFocusChanged {
            country: "FRA".into(),
            focus_id: "fervor_trade".into(),
            active: false,
            reason: FervorFocusChangeReason::Insufficient,
        }
    );
    let settled_session = session_read(&world, &simulation, Some("FRA"));
    let settled = faith_view(&settled_session);
    assert_eq!(settled.revision, 3);
    let settled_value = settled.resource.as_ref().unwrap().value_micro;
    assert!(
        (3_900_000..4_000_000).contains(&settled_value),
        "{settled_value}"
    );
    assert!(
        world
            .faith_resources("FRA")
            .unwrap()
            .active_foci()
            .is_empty()
    );
    let settled_monthly = settled.monthly.as_ref().unwrap();
    assert_eq!(settled_monthly.current_micro, settled_value);
    assert_eq!(settled_monthly.renewal_micro, 0);
    assert!(settled_monthly.projected_micro > settled_value);
    assert_eq!(
        settled_monthly.projected_micro - settled_value,
        settled_monthly.net_change_micro
    );
    assert!(!settled_monthly.insufficient);

    // 取消不退款；重复取消与无活跃项凭新报价取消都返回 already_set。
    let (mut world, simulation, start) = faith_start();
    let session = session_read(&world, &simulation, Some("FRA"));
    let menu = session.legal("faith_resources", &Map::new()).unwrap();
    let enable = legal_focus_action(&menu, "fervor_trade", true);
    SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            enable["args"].as_object().unwrap(),
        )
        .unwrap();
    let after_enable = session_read(&world, &simulation, Some("FRA"));
    let cancel = legal_focus_action(
        &after_enable.legal("faith_resources", &Map::new()).unwrap(),
        "fervor_trade",
        false,
    );
    assert_eq!(cancel["available"], true);
    let cancel_args = cancel["args"].as_object().unwrap().clone();
    let cancel_reply = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            &cancel_args,
        )
        .unwrap();
    assert_eq!(cancel_reply.events.len(), 1);
    assert_eq!(
        cancel_reply.events[0].kind,
        EventKind::FervorFocusChanged {
            country: "FRA".into(),
            focus_id: "fervor_trade".into(),
            active: false,
            reason: FervorFocusChangeReason::Manual,
        }
    );
    assert_eq!(world.faith_resources("FRA").unwrap().revision(), 2);
    assert!(
        world
            .faith_resources("FRA")
            .unwrap()
            .active_foci()
            .is_empty()
    );
    assert_eq!(
        world
            .faith_resource("FRA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        4_000_000
    );
    assert_eq!(
        protocol_error_code(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            &cancel_args,
        ),
        "faith.stale_quote"
    );
    let inactive_cancel_quote = world
        .quote_fervor_focus("FRA", "fervor_trade", false, start, Some(&["FRA"]))
        .unwrap();
    assert_eq!(inactive_cancel_quote.block, Some(FaithBlock::AlreadySet));
    let inactive_cancel_args = json!({
        "focus_id": "fervor_trade",
        "active": false,
        "expected": inactive_cancel_quote.expected.unwrap(),
    });
    assert_eq!(
        protocol_error_code(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            inactive_cancel_args.as_object().unwrap(),
        ),
        "faith.already_set"
    );
    assert_eq!(world.faith_resources("FRA").unwrap().revision(), 2);
    assert_eq!(
        world
            .faith_resource("FRA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        4_000_000
    );
}

#[test]
fn faith_focus_quotes_block_insufficient_and_paid_to_zero_stays_active() {
    // 余额不足：查询与 legal 同源阻断且不产生状态变化。
    let insufficient_opening = faith_opening_with(
        "capital = 2\ntechnology_group = belt\nreligion = fervor_faith\nadd_prestige = 100\nadd_fervor = 2\n",
        ENG_FAITH_HISTORY_PIETY,
        FAITH_STATIC,
    );
    let start = insufficient_opening.start_date();
    let mut world = insufficient_opening.into_world();
    let simulation = Simulation::new(start);
    let session = session_read(&world, &simulation, Some("FRA"));
    let view = faith_view(&session);
    assert_eq!(view.status, FaithResourceStatus::Active);
    assert_eq!(view.resource.as_ref().unwrap().value_micro, 2_000_000);
    let trade = view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_trade")
        .unwrap();
    assert!(!trade.can_enable);
    assert_eq!(trade.block, Some(FaithBlock::Insufficient));
    assert!(trade.expected.is_some());
    let menu = session.legal("faith_resources", &Map::new()).unwrap();
    let enable = legal_focus_action(&menu, "fervor_trade", true);
    assert_eq!(enable["available"], false);
    assert_eq!(enable["error_code"], "faith.insufficient");
    assert!(enable["args"]["expected"].is_object());
    let revision = world.change_log().revision;
    assert_eq!(
        protocol_error_code(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            enable["args"].as_object().unwrap(),
        ),
        "faith.insufficient"
    );
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(world.faith_resources("FRA").unwrap().revision(), 0);
    assert!(
        world
            .faith_resources("FRA")
            .unwrap()
            .active_foci()
            .is_empty()
    );
    assert_eq!(
        world
            .faith_resource("FRA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        2_000_000
    );
    // 未知条件焦点在提交时保守阻断且无副作用。
    let unknown_gate = legal_focus_action(&menu, "fervor_unknown_gate", true);
    assert_eq!(unknown_gate["error_code"], "faith.unknown_condition");
    assert_eq!(
        protocol_error_code(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            unknown_gate["args"].as_object().unwrap(),
        ),
        "faith.unknown_condition"
    );
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(world.faith_resources("FRA").unwrap().revision(), 0);

    // 恰好付清到零：焦点仍合法 active，取消可行且不退款。
    let zero_opening =
        faith_opening_with(FRA_FAITH_HISTORY_3, ENG_FAITH_HISTORY_PIETY, FAITH_STATIC);
    let zero_start = zero_opening.start_date();
    let mut zero_world = zero_opening.into_world();
    let zero_simulation = Simulation::new(zero_start);
    let zero_session = session_read(&zero_world, &zero_simulation, Some("FRA"));
    let zero_menu = zero_session.legal("faith_resources", &Map::new()).unwrap();
    let zero_enable = legal_focus_action(&zero_menu, "fervor_trade", true);
    assert_eq!(zero_enable["available"], true);
    SessionEvents::default()
        .execute(
            &mut zero_world,
            &zero_simulation,
            Some("FRA"),
            "set_fervor_focus",
            zero_enable["args"].as_object().unwrap(),
        )
        .unwrap();
    let after_zero = session_read(&zero_world, &zero_simulation, Some("FRA"));
    let zero_view = faith_view(&after_zero);
    assert_eq!(zero_view.revision, 1);
    let zero_resource = zero_view.resource.as_ref().unwrap();
    assert_eq!(zero_resource.value_micro, 0);
    let zero_trade = zero_view
        .focuses
        .iter()
        .find(|focus| focus.id == "fervor_trade")
        .unwrap();
    assert!(zero_trade.active);
    assert!(!zero_trade.can_enable);
    assert!(zero_trade.can_disable);
    assert_eq!(zero_trade.block, None);
    let zero_monthly = zero_view.monthly.as_ref().unwrap();
    assert_eq!(zero_monthly.current_micro, 0);
    assert_eq!(zero_monthly.available_micro, 3_000_000);
    assert_eq!(zero_monthly.renewal_micro, 3_000_000);
    assert_eq!(zero_monthly.renewal_paid_micro, 3_000_000);
    assert_eq!(zero_monthly.projected_micro, 0);
    assert!(!zero_monthly.insufficient);
    assert_eq!(
        zero_monthly
            .projected_foci
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        ["fervor_trade"]
    );
    let zero_cancel = legal_focus_action(
        &after_zero.legal("faith_resources", &Map::new()).unwrap(),
        "fervor_trade",
        false,
    );
    assert_eq!(zero_cancel["available"], true);
    SessionEvents::default()
        .execute(
            &mut zero_world,
            &zero_simulation,
            Some("FRA"),
            "set_fervor_focus",
            zero_cancel["args"].as_object().unwrap(),
        )
        .unwrap();
    assert_eq!(zero_world.faith_resources("FRA").unwrap().revision(), 2);
    assert!(
        zero_world
            .faith_resources("FRA")
            .unwrap()
            .active_foci()
            .is_empty()
    );
    assert_eq!(
        zero_world
            .faith_resource("FRA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        0
    );
}

#[test]
fn set_fervor_focus_decode_rejects_malformed_and_foreign_inputs() {
    use augustus_core::debug::protocol::command_args::decode;

    let (mut world, simulation, _start) = faith_start();
    let session = session_read(&world, &simulation, Some("FRA"));
    let menu = session.legal("faith_resources", &Map::new()).unwrap();
    let enable = legal_focus_action(&menu, "fervor_trade", true);
    let valid_args = enable["args"].as_object().unwrap().clone();
    let decoded = decode("set_fervor_focus", &valid_args, "FRA").unwrap();
    let Command::SetFervorFocus {
        country,
        focus_id,
        active,
        expected,
    } = decoded
    else {
        panic!("expected SetFervorFocus");
    };
    assert_eq!(country, "FRA");
    assert_eq!(focus_id, "fervor_trade");
    assert!(active);
    assert_eq!(
        expected,
        serde_json::from_value::<FervorExpectation>(enable["args"]["expected"].clone()).unwrap()
    );
    let mut same_country = valid_args.clone();
    same_country.insert("country".into(), json!("FRA"));
    let same_decoded = decode("set_fervor_focus", &same_country, "FRA").unwrap();
    assert_eq!(same_decoded.actor_country(), "FRA");
    let engine_decoded = decode("set_fervor_focus", &valid_args, "ENG").unwrap();
    assert_eq!(engine_decoded.actor_country(), "ENG");
    assert_eq!(
        protocol_error_code(
            &mut world,
            &simulation,
            Some("ENG"),
            "set_fervor_focus",
            &valid_args,
        ),
        "faith.inactive"
    );
    assert_eq!(
        protocol_error_code(
            &mut world,
            &simulation,
            None,
            "set_fervor_focus",
            &valid_args,
        ),
        "session.no_player"
    );

    let mut missing_expected = valid_args.clone();
    missing_expected.remove("expected");
    let mut missing_focus = valid_args.clone();
    missing_focus.remove("focus_id");
    let mut missing_active = valid_args.clone();
    missing_active.remove("active");
    let mut bad_focus_type = valid_args.clone();
    bad_focus_type.insert("focus_id".into(), json!(7));
    let mut empty_focus = valid_args.clone();
    empty_focus.insert("focus_id".into(), json!(" "));
    let mut padded_focus = valid_args.clone();
    padded_focus.insert("focus_id".into(), json!(" fervor_trade"));
    let mut bad_active_number = valid_args.clone();
    bad_active_number.insert("active".into(), json!(1));
    let mut bad_active_string = valid_args.clone();
    bad_active_string.insert("active".into(), json!("true"));
    let mut expected_null = valid_args.clone();
    expected_null.insert("expected".into(), Value::Null);
    let mut expected_string = valid_args.clone();
    expected_string.insert("expected".into(), json!("valid"));
    let mut expected_array = valid_args.clone();
    expected_array.insert("expected".into(), json!([1]));
    let mut extra_expected = valid_args.clone();
    extra_expected["expected"]
        .as_object_mut()
        .unwrap()
        .insert("available".into(), json!(true));
    let mut expected_bad_focus = valid_args.clone();
    expected_bad_focus["expected"]["focus_id"] = json!(5);
    let mut expected_empty_focus = valid_args.clone();
    expected_empty_focus["expected"]["focus_id"] = json!("");
    let mut expected_bad_active = valid_args.clone();
    expected_bad_active["expected"]["active"] = json!(1);
    let mut expected_bad_religion = valid_args.clone();
    expected_bad_religion["expected"]["religion"] = json!(true);
    let mut expected_bad_revision_type = valid_args.clone();
    expected_bad_revision_type["expected"]["revision"] = json!("0");
    let mut expected_negative_revision = valid_args.clone();
    expected_negative_revision["expected"]["revision"] = json!(-1);
    let mut expected_bad_balance_type = valid_args.clone();
    expected_bad_balance_type["expected"]["balance_micro"] = json!("7000000");
    let mut expected_float_balance = valid_args.clone();
    expected_float_balance["expected"]["balance_micro"] = json!(7_000_000.0);
    let mut expected_bool_cost = valid_args.clone();
    expected_bool_cost["expected"]["cost_micro"] = json!(true);
    let mut expected_bad_previously = valid_args.clone();
    expected_bad_previously["expected"]["previously_active"] = json!(1);
    let mut extra_target = valid_args.clone();
    extra_target.insert("target".into(), json!("ENG"));
    let mut extra_level = valid_args.clone();
    extra_level.insert("level".into(), json!(2));
    let mut extra_cost = valid_args.clone();
    extra_cost.insert("cost_micro".into(), json!(0));
    let mut extra_tag = valid_args.clone();
    extra_tag.insert("tag".into(), json!("ENG"));
    let mut foreign_country = valid_args.clone();
    foreign_country.insert("country".into(), json!("ENG"));
    let mut bad_country_type = valid_args.clone();
    bad_country_type.insert("country".into(), json!(5));
    for (label, args, code) in [
        (
            "missing expected",
            missing_expected,
            "command.invalid_argument",
        ),
        (
            "missing focus_id",
            missing_focus,
            "command.invalid_argument",
        ),
        ("missing active", missing_active, "command.invalid_argument"),
        ("focus type", bad_focus_type, "command.invalid_argument"),
        ("empty focus", empty_focus, "command.invalid_argument"),
        ("padded focus", padded_focus, "command.invalid_argument"),
        (
            "active number",
            bad_active_number,
            "command.invalid_argument",
        ),
        (
            "active string",
            bad_active_string,
            "command.invalid_argument",
        ),
        ("expected null", expected_null, "command.invalid_argument"),
        (
            "expected string",
            expected_string,
            "command.invalid_argument",
        ),
        ("expected array", expected_array, "command.invalid_argument"),
        ("expected extra", extra_expected, "command.invalid_argument"),
        (
            "expected focus",
            expected_bad_focus,
            "command.invalid_argument",
        ),
        (
            "expected empty focus",
            expected_empty_focus,
            "command.invalid_argument",
        ),
        (
            "expected active",
            expected_bad_active,
            "command.invalid_argument",
        ),
        (
            "expected religion",
            expected_bad_religion,
            "command.invalid_argument",
        ),
        (
            "expected revision type",
            expected_bad_revision_type,
            "command.invalid_argument",
        ),
        (
            "expected revision negative",
            expected_negative_revision,
            "command.invalid_argument",
        ),
        (
            "expected balance type",
            expected_bad_balance_type,
            "command.invalid_argument",
        ),
        (
            "expected balance float",
            expected_float_balance,
            "command.invalid_argument",
        ),
        (
            "expected cost bool",
            expected_bool_cost,
            "command.invalid_argument",
        ),
        (
            "expected previously",
            expected_bad_previously,
            "command.invalid_argument",
        ),
        ("extra target", extra_target, "command.invalid_argument"),
        ("extra level", extra_level, "command.invalid_argument"),
        ("extra cost", extra_cost, "command.invalid_argument"),
        ("extra tag", extra_tag, "command.invalid_argument"),
        ("foreign country", foreign_country, "faith.invalid_scope"),
        (
            "bad country type",
            bad_country_type,
            "command.invalid_argument",
        ),
    ] {
        assert_eq!(
            protocol_error_code(
                &mut world,
                &simulation,
                Some("FRA"),
                "set_fervor_focus",
                &args,
            ),
            code,
            "{label}"
        );
    }
    for field in [
        "focus_id",
        "active",
        "religion",
        "revision",
        "balance_micro",
        "cost_micro",
        "previously_active",
    ] {
        let mut missing_field = valid_args.clone();
        missing_field["expected"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert_eq!(
            protocol_error_code(
                &mut world,
                &simulation,
                Some("FRA"),
                "set_fervor_focus",
                &missing_field,
            ),
            "command.invalid_argument",
            "missing expected.{field}"
        );
    }
    assert_eq!(
        decode("set_fervor_focus", &valid_args, "FRA")
            .unwrap()
            .actor_country(),
        "FRA"
    );

    // 结构合法但字段不一致/伪造/未知焦点在报价与命令层保持稳定 faith.* 错误码。
    let mut mismatched_focus = valid_args.clone();
    mismatched_focus["expected"]["focus_id"] = json!("fervor_stability");
    let mut mismatched_active = valid_args.clone();
    mismatched_active["expected"]["active"] = json!(false);
    let mut tampered_revision = valid_args.clone();
    tampered_revision["expected"]["revision"] = json!(1);
    let mut tampered_religion = valid_args.clone();
    tampered_religion["expected"]["religion"] = json!("catholic");
    let mut tampered_balance = valid_args.clone();
    tampered_balance["expected"]["balance_micro"] = json!(1);
    let mut tampered_cost = valid_args.clone();
    tampered_cost["expected"]["cost_micro"] = json!(0);
    let mut tampered_previously = valid_args.clone();
    tampered_previously["expected"]["previously_active"] = json!(true);
    let mut unknown_focus = valid_args.clone();
    unknown_focus.insert("focus_id".into(), json!("ghost_focus"));
    unknown_focus["expected"]["focus_id"] = json!("ghost_focus");
    for (label, args, expected) in [
        ("mismatched focus", mismatched_focus, "faith.invalid_value"),
        (
            "mismatched active",
            mismatched_active,
            "faith.invalid_value",
        ),
        ("tampered revision", tampered_revision, "faith.stale_quote"),
        ("tampered religion", tampered_religion, "faith.stale_quote"),
        ("tampered balance", tampered_balance, "faith.stale_quote"),
        ("tampered cost", tampered_cost, "faith.stale_quote"),
        (
            "tampered previously",
            tampered_previously,
            "faith.stale_quote",
        ),
        ("unknown focus", unknown_focus, "faith.unknown_focus"),
    ] {
        assert!(
            decode("set_fervor_focus", &args, "FRA").is_ok(),
            "{label} should decode structurally"
        );
        assert_eq!(
            protocol_error_code(
                &mut world,
                &simulation,
                Some("FRA"),
                "set_fervor_focus",
                &args,
            ),
            expected,
            "{label}"
        );
    }
    assert_eq!(world.faith_resources("FRA").unwrap().revision(), 0);
    assert!(
        world
            .faith_resources("FRA")
            .unwrap()
            .active_foci()
            .is_empty()
    );
    assert_eq!(
        world
            .faith_resource("FRA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        7_000_000
    );
}

#[test]
fn faith_private_sources_are_reprojected_and_seat_projection_stays_own_only() {
    let (mut world, simulation, _start) = faith_start();
    let own_before = session_read(&world, &simulation, Some("FRA"))
        .query(
            "modifiers",
            &Map::from_iter([("key".to_owned(), json!("global_trade_power"))]),
        )
        .unwrap();
    assert_eq!(own_before["restricted"], false);
    assert!(!own_before.to_string().contains("fervor_focus"));
    let foreign_before = session_read(&world, &simulation, Some("ENG"))
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("global_trade_power")),
                ("tag".to_owned(), json!("FRA")),
            ]),
        )
        .unwrap();
    assert_eq!(foreign_before["restricted"], true);
    assert!(!foreign_before.to_string().contains("fervor_focus"));
    let own_piety = session_read(&world, &simulation, Some("ENG"))
        .query(
            "modifiers",
            &Map::from_iter([("key".to_owned(), json!("technology_cost"))]),
        )
        .unwrap();
    assert_eq!(own_piety["restricted"], false);
    assert!(
        own_piety.to_string().contains("faith_resource"),
        "{own_piety}"
    );
    assert_eq!(own_piety["permille_total"], -50);

    // 本国启用焦点后：本国明细包含私有来源，外国重新投影与启用前完全相同。
    let session = session_read(&world, &simulation, Some("FRA"));
    let menu = session.legal("faith_resources", &Map::new()).unwrap();
    let enable = legal_focus_action(&menu, "fervor_trade", true);
    SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("FRA"),
            "set_fervor_focus",
            enable["args"].as_object().unwrap(),
        )
        .unwrap();
    let own_after = session_read(&world, &simulation, Some("FRA"))
        .query(
            "modifiers",
            &Map::from_iter([("key".to_owned(), json!("global_trade_power"))]),
        )
        .unwrap();
    assert_eq!(own_after["restricted"], false);
    assert_eq!(own_after["permille_total"], 100);
    let own_text = own_after.to_string();
    assert!(own_text.contains("fervor_focus"));
    assert!(own_text.contains("fervor_trade"));
    let foreign_after = session_read(&world, &simulation, Some("ENG"))
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("global_trade_power")),
                ("tag".to_owned(), json!("FRA")),
            ]),
        )
        .unwrap();
    assert_eq!(foreign_after["restricted"], true);
    assert_eq!(foreign_after, foreign_before);
    assert!(!foreign_after.to_string().contains("fervor_focus"));
    assert!(!foreign_after.to_string().contains("faith_resource"));
    assert_eq!(foreign_after["permille_total"], 0);
    let observer_after = session_read(&world, &simulation, None)
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("global_trade_power")),
                ("tag".to_owned(), json!("FRA")),
            ]),
        )
        .unwrap();
    assert_eq!(observer_after["restricted"], true);
    assert_eq!(observer_after, foreign_before);
    let foreign_piety = session_read(&world, &simulation, Some("FRA"))
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("technology_cost")),
                ("tag".to_owned(), json!("ENG")),
            ]),
        )
        .unwrap();
    assert_eq!(foreign_piety["restricted"], true);
    assert!(!foreign_piety.to_string().contains("faith_resource"));
    assert_eq!(foreign_piety["permille_total"], 0);

    // 省份明细按省份归属授权：本国所属省完整，非本国省剔除私有来源。
    let province_own = session_read(&world, &simulation, Some("FRA"))
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("global_trade_power")),
                ("province_id".to_owned(), json!(1)),
            ]),
        )
        .unwrap();
    assert_eq!(province_own["restricted"], false);
    assert!(province_own.to_string().contains("fervor_focus"));
    let province_foreign = session_read(&world, &simulation, Some("ENG"))
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("global_trade_power")),
                ("province_id".to_owned(), json!(1)),
            ]),
        )
        .unwrap();
    assert_eq!(province_foreign["restricted"], true);
    assert!(!province_foreign.to_string().contains("fervor_focus"));
    assert_eq!(province_foreign["permille_total"], 0);
    let foreign_province_own = session_read(&world, &simulation, Some("FRA"))
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("technology_cost")),
                ("province_id".to_owned(), json!(4)),
            ]),
        )
        .unwrap();
    assert_eq!(foreign_province_own["restricted"], true);
    assert!(!foreign_province_own.to_string().contains("faith_resource"));
    let piety_province_own = session_read(&world, &simulation, Some("ENG"))
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("technology_cost")),
                ("province_id".to_owned(), json!(4)),
            ]),
        )
        .unwrap();
    assert_eq!(piety_province_own["restricted"], false);
    assert!(piety_province_own.to_string().contains("faith_resource"));
    let observer_province = session_read(&world, &simulation, None)
        .query(
            "modifiers",
            &Map::from_iter([
                ("key".to_owned(), json!("global_trade_power")),
                ("province_id".to_owned(), json!(1)),
            ]),
        )
        .unwrap();
    assert_eq!(observer_province["restricted"], true);
    assert!(!observer_province.to_string().contains("fervor_focus"));

    // 席位投影与增量：本国行仅进入本国 own 行；他国基线与增量不含私有字段。
    let opening = faith_opening();
    let source_start = opening.start_date();
    let mut source = opening.into_world();
    let humans = ["FRA", "ENG"];
    let no_events: [augustus_core::SimulationEvent; 0] = [];
    let frame = SeatFrame {
        date: source_start,
        humans: &humans,
        events: &no_events,
    };
    let fra_sight = source.visibility_for(Some("FRA"));
    let eng_sight = source.visibility_for(Some("ENG"));
    let observer_sight = source.visibility_for(None);
    let (fra_base, mut fra_snapshot) = source.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &fra_sight,
        SeatFrame {
            date: frame.date,
            humans: frame.humans,
            events: frame.events,
        },
    );
    let (eng_base, mut eng_snapshot) = source.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &eng_sight,
        SeatFrame {
            date: frame.date,
            humans: frame.humans,
            events: frame.events,
        },
    );
    let (observer_base, _observer_snapshot) = source.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &observer_sight,
        SeatFrame {
            date: frame.date,
            humans: frame.humans,
            events: frame.events,
        },
    );
    assert!(
        fra_base
            .initial
            .own
            .as_ref()
            .unwrap()
            .faith_resources
            .is_some()
    );
    assert!(
        eng_base
            .initial
            .own
            .as_ref()
            .unwrap()
            .faith_resources
            .is_some()
    );
    assert!(observer_base.initial.own.is_none());
    assert!(
        !serde_json::to_string(&observer_base)
            .unwrap()
            .contains("fervor_trade")
    );
    for baseline in [&fra_base, &eng_base] {
        let countries = serde_json::to_value(&baseline.initial.countries).unwrap();
        for (tag, fields) in countries.as_object().unwrap() {
            assert!(fields.get("faith_resources").is_none(), "{tag}");
            assert!(fields.get("balance").is_none(), "{tag}");
            assert!(fields.get("active_foci").is_none(), "{tag}");
        }
    }
    let eng_baseline_text = serde_json::to_string(&eng_base).unwrap();
    assert!(!eng_baseline_text.contains("fervor_trade"));
    assert!(!eng_baseline_text.contains("7000000"));
    assert!(!eng_baseline_text.contains("4000000"));

    // 在源世界启用 FRA 焦点；ENG 席位增量与基线一致地不携带 FRA 私有行。
    let source_simulation = Simulation::new(source_start);
    let source_session = session_read(&source, &source_simulation, Some("FRA"));
    let source_menu = source_session
        .legal("faith_resources", &Map::new())
        .unwrap();
    let source_enable = legal_focus_action(&source_menu, "fervor_trade", true);
    SessionEvents::default()
        .execute(
            &mut source,
            &source_simulation,
            Some("FRA"),
            "set_fervor_focus",
            source_enable["args"].as_object().unwrap(),
        )
        .unwrap();
    let source_log = source.change_log().clone();
    let eng_delta = source.extract_seat_delta(
        &mut eng_snapshot,
        SeatFrame {
            date: frame.date,
            humans: frame.humans,
            events: frame.events,
        },
        &source_log,
        None,
    );
    assert!(eng_delta.own.is_none());
    let eng_delta_text = serde_json::to_string(&eng_delta).unwrap();
    assert!(!eng_delta_text.contains("fervor_trade"));
    assert!(!eng_delta_text.contains("4000000"));
    assert!(!eng_delta_text.contains("faith_resources"));
    let fra_delta = source.extract_seat_delta(
        &mut fra_snapshot,
        SeatFrame {
            date: frame.date,
            humans: frame.humans,
            events: frame.events,
        },
        &source_log,
        None,
    );
    let fra_own_delta = fra_delta
        .own
        .as_ref()
        .unwrap()
        .faith_resources
        .as_ref()
        .expect("own faith delta");
    assert_eq!(fra_own_delta.revision(), 1);
    assert!(fra_own_delta.active_foci().contains("fervor_trade"));
    assert_eq!(fra_own_delta.balance().unwrap().micro(), 4_000_000);

    // 镜像验证：ENG 席位基线清除 FRA 私有行；切到 FRA 席位后 own 行正确，再切回清除。
    let mirror_opening = faith_opening();
    let mut mirror = mirror_opening.state().clone();
    mirror
        .apply_authoritative_baseline(mirror_opening.state(), &eng_base)
        .unwrap();
    assert!(mirror.country("FRA").unwrap().faith_resources().is_empty());
    assert_eq!(
        mirror
            .country("ENG")
            .unwrap()
            .faith_resources()
            .balance()
            .unwrap()
            .micro(),
        500_000
    );
    mirror
        .apply_authoritative_patch(mirror_opening.state(), &eng_delta)
        .unwrap();
    assert!(mirror.country("FRA").unwrap().faith_resources().is_empty());
    mirror
        .apply_authoritative_baseline(mirror_opening.state(), &fra_base)
        .unwrap();
    assert!(
        mirror
            .country("FRA")
            .unwrap()
            .faith_resources()
            .active_foci()
            .is_empty()
    );
    assert!(mirror.country("ENG").unwrap().faith_resources().is_empty());
    mirror
        .apply_authoritative_patch(mirror_opening.state(), &fra_delta)
        .unwrap();
    assert_eq!(
        mirror
            .country("FRA")
            .unwrap()
            .faith_resources()
            .active_foci()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        ["fervor_trade"]
    );
    assert!(mirror.country("ENG").unwrap().faith_resources().is_empty());
    let mirror_session = session_read(&mirror, &source_simulation, Some("FRA"));
    let mirror_view = faith_view(&mirror_session);
    assert_eq!(mirror_view.resource.unwrap().value_micro, 4_000_000);
    assert_eq!(mirror_view.revision, 1);
    mirror
        .apply_authoritative_baseline(mirror_opening.state(), &eng_base)
        .unwrap();
    assert!(mirror.country("FRA").unwrap().faith_resources().is_empty());
}

#[test]
fn faith_bad_static_configuration_blocks_monthly_without_fabricating_zero() {
    let bad_static = r#"
base_values = { monthly_fervor_increase = 1 monthly_fervor_increase = 2 }
positive_piety = { technology_cost = -0.1 }
"#;
    let opening = faith_opening_with(FRA_FAITH_HISTORY_7, ENG_FAITH_HISTORY_PIETY, bad_static);
    let start = opening.start_date();
    let world = opening.into_world();
    let simulation = Simulation::new(start);
    let session = session_read(&world, &simulation, Some("FRA"));
    let view = faith_view(&session);
    assert_eq!(view.religion.as_deref(), Some("fervor_faith"));
    assert_eq!(view.status, FaithResourceStatus::Blocked);
    assert_eq!(view.block, Some(FaithBlock::UnsupportedRule));
    assert_eq!(view.resource.as_ref().unwrap().value_micro, 7_000_000);
    assert_eq!(view.monthly, None);
    assert!(
        !serde_json::to_string(&view)
            .unwrap()
            .contains("gross_income_micro")
    );
    // 轻摘要仍只给出可读余额，不把缺失的月结伪装成 0。
    let summary = &session.query("country", &Map::new()).unwrap()["faith_resources"];
    assert_eq!(summary["kind"], "fervor");
    assert_eq!(summary["value_micro"], 7_000_000);
    let menu = session.legal("faith_resources", &Map::new()).unwrap();
    assert_eq!(menu["actions"].as_array().unwrap().len(), 14);
}

#[test]
fn real_mcp_process_runs_faith_resources_end_to_end_chain() {
    let directory = tempdir().unwrap();
    write_faith_mod(
        &directory.path().join("mod"),
        FRA_FAITH_HISTORY_7,
        ENG_FAITH_HISTORY_PIETY,
        FAITH_STATIC,
    );
    let manifest = directory.path().join("overlays.json");
    fs::write(
        &manifest,
        serde_json::to_vec(&json!([{
            "id": "mod:wp5_faith_mcp_fixture",
            "kind": "mod",
            "root": "mod",
            "replace_paths": []
        }]))
        .unwrap(),
    )
    .unwrap();
    let save_path = directory.path().join("faith_chain.json");
    let mut client = McpClient::spawn();
    let initialized = client.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "wp5-faith-test", "version": "1.0"}
        }),
    );
    assert!(initialized.get("protocolVersion").is_some());
    client.notify("notifications/initialized", json!({}));

    // 不新增 MCP 工具：仍是 13 个，且三处描述包含新查询/合法动作/命令接线。
    let tools = client.request("tools/list", json!({}));
    let tools = tools["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 13);
    let description = |name: &str| -> String {
        tools.iter().find(|tool| tool["name"] == name).unwrap()["description"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(description("query_state").contains("faith_resources"));
    assert!(description("legal_actions").contains("faith_resources"));
    assert!(description("execute_command").contains("set_fervor_focus"));
    assert!(description("query_state").contains("restricted"));
    let tool_names: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(!tool_names.iter().any(|name| name.contains("cash")));
    assert!(!tool_names.iter().any(|name| name.contains("faith")));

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
        json!({"kind": "faith_resources", "args": {}}),
    );
    assert_eq!(initial["ok"], true, "{initial}");
    let initial_view = &initial["data"];
    assert_eq!(initial_view["country"], "FRA");
    assert_eq!(initial_view["religion"], "fervor_faith");
    assert_eq!(initial_view["status"], "active");
    assert_eq!(initial_view["read_only"], false);
    assert_eq!(initial_view["can_submit"], true);
    assert_eq!(initial_view["revision"], 0);
    assert_eq!(initial_view["resource"]["kind"], "fervor");
    assert_eq!(initial_view["resource"]["value_micro"], 7_000_000);
    assert_eq!(initial_view["resource"]["min_micro"], 0);
    assert_eq!(initial_view["resource"]["max_micro"], 100_000_000);
    assert_eq!(initial_view["resource"]["default_micro"], 0);
    assert_eq!(initial_view["resource"]["source"], "stored");
    assert_eq!(initial_view["monthly"]["declared_base_micro"], 1_000_000);
    assert_eq!(initial_view["monthly"]["gross_income_micro"], 3_000_000);
    assert_eq!(initial_view["monthly"]["projected_micro"], 10_000_000);
    assert!(
        initial_view["monthly"]["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap["code"] == "deferred_source" && gap["id"] == "defender_of_faith")
    );
    assert_eq!(initial_view["focuses"].as_array().unwrap().len(), 7);
    let initial_trade = initial_view["focuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|focus| focus["id"] == "fervor_trade")
        .unwrap();
    assert_eq!(initial_trade["active"], false);
    assert_eq!(initial_trade["cost_micro"], 3_000_000);
    assert_eq!(initial_trade["can_enable"], true);
    assert_eq!(initial_trade["can_disable"], false);
    assert!(initial_trade["block"].is_null());
    assert_eq!(initial_trade["expected"]["balance_micro"], 7_000_000);
    assert_eq!(initial_trade["expected"]["revision"], 0);
    let initial_war = initial_view["focuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|focus| focus["id"] == "fervor_war")
        .unwrap();
    assert_eq!(initial_war["block"], "unsupported_effect");
    assert!(initial_war["expected"].is_null());
    assert_eq!(
        client.call(
            "query_state",
            json!({"kind": "faith_resources", "args": {"tag": "ENG"}})
        )["code"],
        "query.invalid_argument"
    );
    assert_eq!(
        client.call(
            "query_state",
            json!({"kind": "faith_resources", "args": {"focus_id": "fervor_trade"}})
        )["code"],
        "query.invalid_argument"
    );

    // 本国 country 报告附轻量摘要，外国报告不含摘要。
    let own_country = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(own_country["ok"], true, "{own_country}");
    assert_eq!(
        own_country["data"]["faith_resources"],
        json!({
            "country": "FRA",
            "religion": "fervor_faith",
            "kind": "fervor",
            "value_micro": 7_000_000,
            "focus_count": 0,
        })
    );
    let foreign_country = client.call(
        "query_state",
        json!({"kind": "country", "args": {"tag": "ENG"}}),
    );
    assert_eq!(foreign_country["ok"], true, "{foreign_country}");
    assert!(foreign_country["data"].get("faith_resources").is_none());

    let legal = client.call(
        "legal_actions",
        json!({"scope": "faith_resources", "args": {}}),
    );
    assert_eq!(legal["ok"], true, "{legal}");
    let actions = legal["data"]["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 14);
    let enable = actions
        .iter()
        .find(|action| {
            action["args"]["focus_id"] == "fervor_trade" && action["args"]["active"] == true
        })
        .unwrap()
        .clone();
    assert_eq!(enable["kind"], "set_fervor_focus");
    assert_eq!(enable["available"], true);
    assert_eq!(enable["error_code"], Value::Null);
    assert_eq!(enable["args"]["expected"]["focus_id"], "fervor_trade");
    assert_eq!(enable["args"]["expected"]["active"], true);
    assert_eq!(enable["args"]["expected"]["religion"], "fervor_faith");
    assert_eq!(enable["args"]["expected"]["balance_micro"], 7_000_000);
    assert_eq!(enable["args"]["expected"]["cost_micro"], 3_000_000);
    assert_eq!(enable["args"]["expected"]["previously_active"], false);
    assert!(actions.iter().any(|action| {
        action["args"]["focus_id"] == "fervor_war"
            && action["args"]["active"] == true
            && action["available"] == false
            && action["error_code"] == "faith.unsupported_effect"
    }));
    let unknown_legal = client.call(
        "legal_actions",
        json!({"scope": "faith_resources", "args": {"focus_id": "ghost_focus"}}),
    );
    assert_eq!(unknown_legal["ok"], true, "{unknown_legal}");
    assert_eq!(
        unknown_legal["data"]["actions"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        unknown_legal["data"]["actions"][0]["error_code"],
        "faith.unknown_focus"
    );
    assert!(
        unknown_legal["data"]["actions"][0]["args"]
            .get("expected")
            .is_none()
    );

    // 可用项原样提交：余额、焦点、修订号与私有事件 59 同时可见。
    let executed = client.call(
        "execute_command",
        json!({"kind": enable["kind"], "args": enable["args"]}),
    );
    assert_eq!(executed["ok"], true, "{executed}");
    let delta = executed["events_delta"].as_array().unwrap();
    assert_eq!(delta.len(), 1, "{executed}");
    assert_eq!(delta[0]["kind"]["type"], "fervor_focus_changed");
    assert_eq!(delta[0]["kind"]["country"], "FRA");
    assert_eq!(delta[0]["kind"]["focus_id"], "fervor_trade");
    assert_eq!(delta[0]["kind"]["active"], true);
    assert_eq!(delta[0]["kind"]["reason"], "manual");
    let polled = client.call(
        "poll_events",
        json!({
            "since_seq": 0,
            "since_ai_seq": 0,
            "country": "FRA",
            "types": ["fervor_focus_changed"]
        }),
    );
    assert_eq!(polled["ok"], true, "{polled}");
    assert!(
        polled["events_delta"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["kind"]["type"] == "fervor_focus_changed"
                && event["kind"]["focus_id"] == "fervor_trade"
                && event["kind"]["active"] == true)
    );
    let wrong_type = client.call(
        "poll_events",
        json!({
            "since_seq": 0,
            "since_ai_seq": 0,
            "country": "FRA",
            "types": ["war_declared"]
        }),
    );
    assert!(wrong_type["events_delta"].as_array().unwrap().is_empty());
    let foreign_poll = client.call(
        "poll_events",
        json!({
            "since_seq": 0,
            "since_ai_seq": 0,
            "country": "ENG",
            "types": ["fervor_focus_changed"]
        }),
    );
    assert!(foreign_poll["events_delta"].as_array().unwrap().is_empty());

    let after = client.call(
        "query_state",
        json!({"kind": "faith_resources", "args": {}}),
    );
    assert_eq!(after["ok"], true, "{after}");
    let after_view = &after["data"];
    assert_eq!(after_view["revision"], 1);
    assert_eq!(after_view["resource"]["value_micro"], 4_000_000);
    assert_eq!(after_view["monthly"]["renewal_micro"], 3_000_000);
    assert_eq!(after_view["monthly"]["renewal_paid_micro"], 3_000_000);
    assert_eq!(after_view["monthly"]["projected_micro"], 4_000_000);
    let after_trade = after_view["focuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|focus| focus["id"] == "fervor_trade")
        .unwrap();
    assert_eq!(after_trade["active"], true);
    assert_eq!(after_trade["can_enable"], false);
    assert_eq!(after_trade["can_disable"], true);
    assert_eq!(after_trade["expected"]["previously_active"], true);
    assert_eq!(after_trade["expected"]["active"], false);
    let own_modifiers = client.call(
        "query_state",
        json!({"kind": "modifiers", "args": {"key": "global_trade_power"}}),
    );
    assert_eq!(own_modifiers["ok"], true, "{own_modifiers}");
    assert_eq!(own_modifiers["data"]["restricted"], false);
    assert!(own_modifiers["data"].to_string().contains("fervor_focus"));
    let restricted_modifiers = client.call(
        "query_state",
        json!({"kind": "modifiers", "args": {"key": "global_trade_power", "tag": "ENG"}}),
    );
    assert_eq!(restricted_modifiers["ok"], true, "{restricted_modifiers}");
    assert_eq!(restricted_modifiers["data"]["restricted"], true);
    assert!(
        !restricted_modifiers["data"]
            .to_string()
            .contains("fervor_focus")
    );

    // 原包重放被拒绝；新查询给出 already_set 禁用项与可用取消项。
    let replay = client.call(
        "execute_command",
        json!({"kind": enable["kind"], "args": enable["args"]}),
    );
    assert_eq!(replay["ok"], false, "{replay}");
    assert_eq!(replay["code"], "faith.stale_quote");
    let after_legal = client.call(
        "legal_actions",
        json!({"scope": "faith_resources", "args": {}}),
    );
    assert_eq!(after_legal["ok"], true, "{after_legal}");
    let after_actions = after_legal["data"]["actions"].as_array().unwrap();
    let already = after_actions
        .iter()
        .find(|action| {
            action["args"]["focus_id"] == "fervor_trade" && action["args"]["active"] == true
        })
        .unwrap();
    assert_eq!(already["available"], false);
    assert_eq!(already["error_code"], "faith.already_set");
    let cancel = after_actions
        .iter()
        .find(|action| {
            action["args"]["focus_id"] == "fervor_trade" && action["args"]["active"] == false
        })
        .unwrap()
        .clone();
    assert_eq!(cancel["available"], true);
    assert_eq!(cancel["args"]["expected"]["active"], false);
    assert_eq!(cancel["args"]["expected"]["previously_active"], true);
    let already_execution = client.call(
        "execute_command",
        json!({"kind": already["kind"], "args": already["args"]}),
    );
    assert_eq!(already_execution["ok"], false, "{already_execution}");
    assert_eq!(already_execution["code"], "faith.already_set");

    let cancelled = client.call(
        "execute_command",
        json!({"kind": cancel["kind"], "args": cancel["args"]}),
    );
    assert_eq!(cancelled["ok"], true, "{cancelled}");
    let cancel_events = cancelled["events_delta"].as_array().unwrap();
    assert_eq!(cancel_events.len(), 1, "{cancelled}");
    assert_eq!(cancel_events[0]["kind"]["type"], "fervor_focus_changed");
    assert_eq!(cancel_events[0]["kind"]["active"], false);
    assert_eq!(cancel_events[0]["kind"]["reason"], "manual");
    let after_cancel = client.call(
        "query_state",
        json!({"kind": "faith_resources", "args": {}}),
    );
    assert_eq!(after_cancel["ok"], true, "{after_cancel}");
    assert_eq!(after_cancel["data"]["revision"], 2);
    assert_eq!(after_cancel["data"]["resource"]["value_micro"], 4_000_000);
    let after_cancel_trade = after_cancel["data"]["focuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|focus| focus["id"] == "fervor_trade")
        .unwrap();
    assert_eq!(after_cancel_trade["active"], false);
    assert_eq!(after_cancel_trade["can_enable"], true);
    let replay_cancel = client.call(
        "execute_command",
        json!({"kind": cancel["kind"], "args": cancel["args"]}),
    );
    assert_eq!(replay_cancel["ok"], false, "{replay_cancel}");
    assert_eq!(replay_cancel["code"], "faith.stale_quote");

    // 无活跃焦点时凭新 expected 取消被 already_set 拒绝。
    let filtered = client.call(
        "legal_actions",
        json!({"scope": "faith_resources", "args": {"focus_id": "fervor_trade"}}),
    );
    let fresh_enable = filtered["data"]["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["args"]["active"] == true)
        .unwrap();
    let mut fake_cancel = fresh_enable["args"].clone();
    fake_cancel["active"] = json!(false);
    fake_cancel["expected"]["active"] = json!(false);
    let fake_cancel_result = client.call(
        "execute_command",
        json!({"kind": "set_fervor_focus", "args": fake_cancel}),
    );
    assert_eq!(fake_cancel_result["ok"], false, "{fake_cancel_result}");
    assert_eq!(fake_cancel_result["code"], "faith.already_set");

    // 存读档后查询一致。
    let saved = client.call("session_save", json!({"path": save_path}));
    assert_eq!(saved["ok"], true, "{saved}");
    let loaded = client.call("session_load", json!({"path": save_path}));
    assert_eq!(loaded["ok"], true, "{loaded}");
    let reloaded = client.call(
        "query_state",
        json!({"kind": "faith_resources", "args": {}}),
    );
    assert_eq!(reloaded["ok"], true, "{reloaded}");
    assert_eq!(reloaded["data"], after_cancel["data"]);
    assert_eq!(reloaded["data"]["revision"], 2);
    assert_eq!(reloaded["data"]["resource"]["value_micro"], 4_000_000);
    let reloaded_country = client.call("query_state", json!({"kind": "country", "args": {}}));
    assert_eq!(reloaded_country["ok"], true, "{reloaded_country}");
    assert_eq!(
        reloaded_country["data"]["faith_resources"]["focus_count"],
        0
    );
    assert_eq!(
        reloaded_country["data"]["faith_resources"]["value_micro"],
        4_000_000
    );
}
